//! The part of libudev that `gilrs` uses. Programs that link to libudev don't start on computers
//! that don't have it. This loads it when it is needed, and `udev_new` returns null if it isn't
//! there.

#![cfg(target_os = "linux")]
#![allow(non_camel_case_types)]
#![allow(clippy::missing_safety_doc)] // These are as libudev describes them.

use libloading::Library;
use std::ffi::{c_char, c_int};
use std::sync::OnceLock;

macro_rules! types {
    ($($name:ident)*) => {
        $(
            #[repr(C)]
            pub struct $name {
                _private: [u8; 0],
            }
        )*
    };
}

types!(udev udev_device udev_enumerate udev_list_entry udev_monitor);

macro_rules! functions {
    ($($name:ident($($argument:ident: $type:ty),*) $(-> $result:ty)?;)*) => {
        struct Functions {
            udev_new: unsafe extern "C" fn() -> *mut udev,
            $($name: unsafe extern "C" fn($($type),*) $(-> $result)?,)*
            // They are a part of this.
            _library: Library,
        }

        impl Functions {
            fn load() -> Result<Self, libloading::Error> {
                // SAFETY: the types are those in libudev's header.
                unsafe {
                    let library = Library::new("libudev.so.1")?;
                    Ok(Self {
                        udev_new: *library.get(b"udev_new")?,
                        $($name: *library.get(stringify!($name).as_bytes())?,)*
                        _library: library,
                    })
                }
            }
        }

        $(
            pub unsafe fn $name($($argument: $type),*) $(-> $result)? {
                let functions = functions().expect("nothing works without `udev_new`");
                // SAFETY: whoever calls this follows libudev's rules.
                unsafe { (functions.$name)($($argument),*) }
            }
        )*
    };
}

fn functions() -> Option<&'static Functions> {
    static FUNCTIONS: OnceLock<Option<Functions>> = OnceLock::new();
    FUNCTIONS.get_or_init(|| Functions::load().ok()).as_ref()
}

pub unsafe fn udev_new() -> *mut udev {
    match functions() {
        // SAFETY: this is libudev's own.
        Some(functions) => unsafe { (functions.udev_new)() },
        None => std::ptr::null_mut(),
    }
}

functions! {
    udev_ref(udev: *mut udev) -> *mut udev;
    udev_unref(udev: *mut udev) -> *mut udev;
    udev_list_entry_get_next(list_entry: *mut udev_list_entry) -> *mut udev_list_entry;
    udev_list_entry_get_name(list_entry: *mut udev_list_entry) -> *const c_char;
    udev_list_entry_get_value(list_entry: *mut udev_list_entry) -> *const c_char;
    udev_device_ref(udev_device: *mut udev_device) -> *mut udev_device;
    udev_device_unref(udev_device: *mut udev_device) -> *mut udev_device;
    udev_device_new_from_syspath(udev: *mut udev, syspath: *const c_char) -> *mut udev_device;
    udev_device_get_syspath(udev_device: *mut udev_device) -> *const c_char;
    udev_device_get_devnode(udev_device: *mut udev_device) -> *const c_char;
    udev_device_get_properties_list_entry(udev_device: *mut udev_device) -> *mut udev_list_entry;
    udev_device_get_property_value(udev_device: *mut udev_device, key: *const c_char) -> *const c_char;
    udev_device_get_action(udev_device: *mut udev_device) -> *const c_char;
    udev_monitor_unref(udev_monitor: *mut udev_monitor) -> *mut udev_monitor;
    udev_monitor_new_from_netlink(udev: *mut udev, name: *const c_char) -> *mut udev_monitor;
    udev_monitor_enable_receiving(udev_monitor: *mut udev_monitor) -> c_int;
    udev_monitor_get_fd(udev_monitor: *mut udev_monitor) -> c_int;
    udev_monitor_receive_device(udev_monitor: *mut udev_monitor) -> *mut udev_device;
    udev_monitor_filter_add_match_subsystem_devtype(udev_monitor: *mut udev_monitor, subsystem: *const c_char, devtype: *const c_char) -> c_int;
    udev_enumerate_unref(udev_enumerate: *mut udev_enumerate) -> *mut udev_enumerate;
    udev_enumerate_new(udev: *mut udev) -> *mut udev_enumerate;
    udev_enumerate_add_match_subsystem(udev_enumerate: *mut udev_enumerate, subsystem: *const c_char) -> c_int;
    udev_enumerate_add_match_property(udev_enumerate: *mut udev_enumerate, property: *const c_char, value: *const c_char) -> c_int;
    udev_enumerate_scan_devices(udev_enumerate: *mut udev_enumerate) -> c_int;
    udev_enumerate_get_list_entry(udev_enumerate: *mut udev_enumerate) -> *mut udev_list_entry;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_are_listed_where_libudev_is() {
        // SAFETY: everything gets what the calls before it returned, and strings with an end.
        unsafe {
            let udev = udev_new();
            if udev.is_null() {
                eprintln!("This computer has no libudev");
                return;
            }
            let devices = udev_enumerate_new(udev);
            assert!(udev_enumerate_add_match_subsystem(devices, c"mem".as_ptr()) >= 0);
            assert!(udev_enumerate_scan_devices(devices) >= 0);
            let first = udev_enumerate_get_list_entry(devices);
            if !first.is_null() {
                assert!(!udev_list_entry_get_name(first).is_null());
            }
            udev_enumerate_unref(devices);
            udev_unref(udev);
        }
    }
}
