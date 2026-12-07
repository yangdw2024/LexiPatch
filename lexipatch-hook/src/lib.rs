#![allow(clippy::missing_safety_doc, clippy::too_many_arguments, non_snake_case)]

pub mod dict;
#[cfg(windows)]
pub mod hooks;
#[cfg(windows)]
pub mod iat;
#[cfg(windows)]
pub mod proxy;
#[cfg(all(windows, target_arch = "x86_64"))]
pub mod qt;

#[cfg(windows)]
use std::ffi::c_void;
#[cfg(windows)]
use std::path::PathBuf;
#[cfg(windows)]
use windows_sys::Win32::Foundation::{BOOL, HMODULE, MAX_PATH, TRUE};
#[cfg(windows)]
use windows_sys::Win32::System::LibraryLoader::{DisableThreadLibraryCalls, GetModuleFileNameW};

#[cfg(windows)]
const DLL_PROCESS_ATTACH: u32 = 1;
#[cfg(windows)]
const DLL_PROCESS_DETACH: u32 = 0;

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn DllMain(
    h_module: HMODULE,
    ul_reason_for_call: u32,
    _lp_reserved: *mut c_void,
) -> BOOL {
    match ul_reason_for_call {
        DLL_PROCESS_ATTACH => {
            DisableThreadLibraryCalls(h_module);
            proxy::set_self_module(h_module);
            if let Some(dir) = self_directory(h_module) {
                dict::init_global_engine(&dir);
            }
            hooks::install_initial_hooks();
        }
        DLL_PROCESS_DETACH => {
            dict::flush_global_captures();
        }
        _ => {}
    }
    TRUE
}

#[cfg(windows)]
unsafe fn self_directory(h_module: HMODULE) -> Option<PathBuf> {
    let mut buf = [0u16; MAX_PATH as usize];
    let len = GetModuleFileNameW(h_module, buf.as_mut_ptr(), buf.len() as u32) as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    let path = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
    path.parent().map(|p| p.to_path_buf())
}
