//! Memory in which the CPU makes a picture, and from which it is copied to where it is shown,
//! without another copy in between.

use crate::plain::Show;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

#[derive(Default)]
pub struct Upload {
    /// The one with the picture is the last.
    buffers: Vec<Buffer>,
    size: (u32, u32),
}

struct Buffer {
    memory: wgpu::Buffer,
    /// What `make` last put there.
    versions: Vec<u64>,
    /// Nothing reads it any more, so that it can be written.
    is_free: Arc<AtomicBool>,
}

/// Bytes from one row to the next, which copying to a texture needs to be a multiple of this.
fn stride(width: u32) -> u32 {
    (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
}

impl Upload {
    /// Lets `make` put a picture there. It gets the bytes from one row to the next, what it has noted
    /// about the picture that is still there, and a function that takes some rows. Returns whether there is one.
    pub fn write(
        &mut self,
        device: &wgpu::Device,
        size: (u32, u32),
        make: impl FnOnce(usize, &mut Vec<u64>, &mut Show) -> Option<()>,
    ) -> bool {
        if self.size != size {
            (self.buffers, self.size) = (Vec::new(), size);
        }
        if let Some(last) = self.buffers.last() {
            let is_free = Arc::clone(&last.is_free);
            let free = move |result: Result<(), _>| is_free.store(result.is_ok(), Relaxed);
            last.memory.map_async(wgpu::MapMode::Write, .., free);
        }
        // This only looks, and doesn't wait.
        let _ = device.poll(wgpu::PollType::Poll);
        let free = |buffer: &Buffer| buffer.is_free.load(Relaxed);
        let mut buffer = match self.buffers.iter().position(free) {
            Some(index) => self.buffers.remove(index),
            None => Buffer {
                memory: device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size: u64::from(stride(size.0) * size.1),
                    usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: true,
                }),
                versions: Vec::new(),
                is_free: Arc::default(),
            },
        };
        let versions = &mut buffer.versions;
        let made = buffer
            .memory
            .get_mapped_range_mut(..)
            .ok()
            .and_then(|mut to| {
                let mut rows = Vec::new();
                make(
                    stride(size.0) as usize,
                    versions,
                    &mut |from, bytes, fill| {
                        rows.resize(bytes, 0);
                        fill(&mut rows)?;
                        to.slice(from..from + bytes).copy_from_slice(&rows);
                        Some(())
                    },
                )
            });
        buffer.memory.unmap();
        buffer.is_free.store(false, Relaxed);
        self.buffers.push(buffer);
        made.is_some()
    }

    /// Copies the picture into this texture, which must be as large.
    pub fn copy(&self, encoder: &mut wgpu::CommandEncoder, to: &wgpu::Texture) {
        let Some(from) = self.buffers.last() else {
            return;
        };
        let from = wgpu::TexelCopyBufferInfo {
            buffer: &from.memory,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride(self.size.0)),
                rows_per_image: None,
            },
        };
        encoder.copy_buffer_to_texture(from, to.as_image_copy(), to.size());
    }
}
