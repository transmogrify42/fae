//! Which window someone uses.

use crate::desktop::recordings::Front;
use std::path::Path;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
};
use windows::core::PWSTR;

pub struct InFront;

impl InFront {
    /// Empty if there is none.
    pub fn now(&mut self) -> Front {
        let mut title = [0; 512];
        let mut process = 0;
        let mut file = [0; 1024];
        let mut length = file.len() as u32;
        // SAFETY: all buffers are as long as Windows is told, and the handle is closed once.
        let (title_length, is_named) = unsafe {
            let window = GetForegroundWindow();
            let title_length = GetWindowTextW(window, &mut title);
            GetWindowThreadProcessId(window, Some(&mut process));
            let program = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process);
            let is_named = program.is_ok_and(|program| {
                let name = PWSTR(file.as_mut_ptr());
                let named =
                    QueryFullProcessImageNameW(program, PROCESS_NAME_WIN32, name, &mut length);
                let _ = CloseHandle(program);
                named.is_ok()
            });
            (title_length, is_named)
        };
        let file = String::from_utf16_lossy(&file[..length as usize]);
        let app = Path::new(&file).file_stem().filter(|_| is_named);
        let title = title.get(..title_length.max(0) as usize);
        Front {
            app: app.unwrap_or_default().to_string_lossy().into_owned(),
            title: String::from_utf16_lossy(title.unwrap_or_default()),
            kind: String::new(),
        }
    }

    /// Nobody has needed this yet.
    pub fn area(&self) -> Option<[i32; 4]> {
        None
    }

    /// Nor this.
    pub fn icon(&self) -> Option<Vec<u8>> {
        None
    }
}
