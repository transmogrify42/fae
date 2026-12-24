//! The picture as Windows gives it to programs for sharing the screen. It says what is new, so this
//! takes little work.

use super::super::attached::Canvas;
use super::screen::Area;
use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO, DXGI_OUTDUPL_MOVE_RECT,
    IDXGIAdapter1, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
};
use windows::core::Interface;

pub struct Duplication(Vec<One>);

/// One monitor.
struct One {
    /// Where it is in the picture of all.
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    context: ID3D11DeviceContext,
    pictures: IDXGIOutputDuplication,
    /// A copy that the CPU can read.
    copy: ID3D11Texture2D,
    /// Nothing has been copied yet.
    is_first: bool,
}

impl Duplication {
    /// Fails if this can't show all monitors.
    pub fn new(area: Area) -> Result<Self, String> {
        let problem = |reason: windows::core::Error| reason.message();
        let mut all = Vec::new();
        // SAFETY: these are plain calls, and what they return counts its users itself.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(problem)?;
            for adapter in (0..).map_while(|number| factory.EnumAdapters1(number).ok()) {
                let outputs = (0..).map_while(|number| adapter.EnumOutputs(number).ok());
                let mut device = None;
                for output in outputs {
                    let about = output.GetDesc().map_err(problem)?;
                    if !about.AttachedToDesktop.as_bool() {
                        continue;
                    }
                    let usual = [DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED];
                    if !usual.contains(&about.Rotation) {
                        return Err("a monitor is turned".into());
                    }
                    if device.is_none() {
                        device = Some(open(&adapter).map_err(problem)?);
                    }
                    let (device, context) = device.as_ref().expect("it was just opened");
                    let output: IDXGIOutput1 = output.cast().map_err(problem)?;
                    let place = about.DesktopCoordinates;
                    all.push(One::new(device, context, &output, place, area).map_err(problem)?);
                }
            }
        }
        if all.is_empty() {
            return Err("there are no monitors that do this".into());
        }
        Ok(Self(all))
    }

    /// Returns whether anything is new.
    pub fn look(&mut self, canvas: &mut Canvas) -> windows::core::Result<bool> {
        let mut is_new = false;
        for one in &mut self.0 {
            is_new |= one.look(canvas)?;
        }
        Ok(is_new)
    }
}

unsafe fn open(
    adapter: &IDXGIAdapter1,
) -> windows::core::Result<(ID3D11Device, ID3D11DeviceContext)> {
    let (mut device, mut context) = (None, None);
    // SAFETY: both have room for what this makes.
    unsafe {
        D3D11CreateDevice(
            adapter,
            D3D_DRIVER_TYPE_UNKNOWN,
            HMODULE::default(),
            Default::default(),
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )?;
    }
    let made = device.zip(context);
    Ok(made.expect("it says that it made both"))
}

impl One {
    unsafe fn new(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        output: &IDXGIOutput1,
        place: RECT,
        area: Area,
    ) -> windows::core::Result<Self> {
        let (width, height) = (
            (place.right - place.left) as u32,
            (place.bottom - place.top) as u32,
        );
        let about = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..D3D11_TEXTURE2D_DESC::default()
        };
        let mut copy = None;
        // SAFETY: the description is complete.
        let pictures = unsafe {
            device.CreateTexture2D(&about, None, Some(&mut copy))?;
            output.DuplicateOutput(device)?
        };
        Ok(Self {
            x: place.left - area.x,
            y: place.top - area.y,
            width,
            height,
            context: context.clone(),
            pictures,
            copy: copy.expect("it says that it made one"),
            is_first: true,
        })
    }

    fn look(&mut self, canvas: &mut Canvas) -> windows::core::Result<bool> {
        let mut about = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut picture: Option<IDXGIResource> = None;
        // SAFETY: both have room for the answer.
        let next = unsafe { self.pictures.AcquireNextFrame(0, &mut about, &mut picture) };
        match next {
            Ok(()) => {}
            Err(reason) if reason.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(false),
            Err(reason) => return Err(reason),
        }
        // Otherwise only the mouse has moved.
        let rows = if self.is_first {
            Ok((0, self.height))
        } else if about.LastPresentTime != 0 {
            self.changed_rows(&about)
        } else {
            Ok((0, 0))
        };
        let is_new = rows.and_then(|rows| match picture {
            Some(picture) if rows.0 < rows.1 => self.copy(&picture, rows, canvas),
            _ => Ok(false),
        });
        // SAFETY: nothing uses the picture any more.
        unsafe { self.pictures.ReleaseFrame() }?;
        self.is_first &= is_new.is_err();
        is_new
    }

    /// The first row with something new, and the one after the last.
    fn changed_rows(&self, about: &DXGI_OUTDUPL_FRAME_INFO) -> windows::core::Result<(u32, u32)> {
        let size = about.TotalMetadataBufferSize;
        let mut dirty = vec![RECT::default(); size as usize / size_of::<RECT>()];
        let mut moved = vec![
            DXGI_OUTDUPL_MOVE_RECT::default();
            size as usize / size_of::<DXGI_OUTDUPL_MOVE_RECT>()
        ];
        let (mut dirty_size, mut moved_size) = (0, 0);
        if size > 0 {
            // SAFETY: the sizes are those of the lists, in bytes.
            unsafe {
                let room = size_of_val(&moved[..]) as u32;
                self.pictures
                    .GetFrameMoveRects(room, moved.as_mut_ptr(), &mut moved_size)?;
                let room = size_of_val(&dirty[..]) as u32;
                self.pictures
                    .GetFrameDirtyRects(room, dirty.as_mut_ptr(), &mut dirty_size)?;
            }
        }
        dirty.truncate(dirty_size as usize / size_of::<RECT>());
        moved.truncate(moved_size as usize / size_of::<DXGI_OUTDUPL_MOVE_RECT>());
        let places = dirty
            .iter()
            .chain(moved.iter().map(|one| &one.DestinationRect));
        let (top, bottom) = places.fold((self.height, 0), |(top, bottom), place| {
            let row = |row: i32| u32::try_from(row).unwrap_or(0).min(self.height);
            (top.min(row(place.top)), bottom.max(row(place.bottom)))
        });
        Ok((top, bottom))
    }

    fn copy(
        &self,
        picture: &IDXGIResource,
        (top, bottom): (u32, u32),
        canvas: &mut Canvas,
    ) -> windows::core::Result<bool> {
        let picture: ID3D11Texture2D = picture.cast()?;
        let part = D3D11_BOX {
            left: 0,
            top,
            front: 0,
            right: self.width,
            bottom,
            back: 1,
        };
        let mut memory = D3D11_MAPPED_SUBRESOURCE::default();
        let mut is_new = false;
        // SAFETY: the part is inside both, and the memory stays until `Unmap`.
        unsafe {
            self.context
                .CopySubresourceRegion(&self.copy, 0, 0, top, 0, &picture, 0, Some(&part));
            self.context
                .Map(&self.copy, 0, D3D11_MAP_READ, 0, Some(&mut memory))?;
            for y in top..bottom {
                let start = memory
                    .pData
                    .cast::<u8>()
                    .add(y as usize * memory.RowPitch as usize);
                let row = std::slice::from_raw_parts(start, self.width as usize * 4);
                is_new |= canvas.put(self.x, self.y + y as i32, row);
            }
            self.context.Unmap(&self.copy, 0);
        }
        Ok(is_new)
    }
}
