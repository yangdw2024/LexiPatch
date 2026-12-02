#![cfg(windows)]

use std::sync::atomic::{AtomicIsize, AtomicUsize, Ordering};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{HMODULE, MAX_PATH};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetProcAddress, LoadLibraryW,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

include!(concat!(env!("OUT_DIR"), "/proxy_exports.rs"));

static SELF_MODULE: AtomicIsize = AtomicIsize::new(0);
static REAL_DLL: OnceLock<isize> = OnceLock::new();

#[no_mangle]
pub static LEXIPATCH_PROXY_SLOTS: [AtomicUsize; EXPORT_COUNT] =
    [const { AtomicUsize::new(0) }; EXPORT_COUNT];

pub fn set_self_module(h: HMODULE) {
    SELF_MODULE.store(h as isize, Ordering::SeqCst);
}

pub fn get_self_module() -> HMODULE {
    SELF_MODULE.load(Ordering::SeqCst) as HMODULE
}

fn load_real_system_dll() -> HMODULE {
    *REAL_DLL.get_or_init(|| unsafe {
        let mut sys_buf = [0u16; MAX_PATH as usize];
        let sys_len = GetSystemDirectoryW(sys_buf.as_mut_ptr(), sys_buf.len() as u32) as usize;
        if sys_len == 0 || sys_len >= sys_buf.len() {
            return 0;
        }
        let sys_dir = String::from_utf16_lossy(&sys_buf[..sys_len]);

        let mut mod_buf = [0u16; MAX_PATH as usize];
        let mod_len =
            GetModuleFileNameW(get_self_module(), mod_buf.as_mut_ptr(), mod_buf.len() as u32)
                as usize;
        if mod_len == 0 || mod_len >= mod_buf.len() {
            return 0;
        }
        let mod_path = String::from_utf16_lossy(&mod_buf[..mod_len]);
        let file_name = mod_path.rsplit('\\').next().unwrap_or("msimg32.dll");

        let mut full: Vec<u16> = format!("{}\\{}", sys_dir, file_name).encode_utf16().collect();
        full.push(0);
        LoadLibraryW(full.as_ptr()) as isize
    }) as HMODULE
}

#[no_mangle]
pub unsafe extern "C" fn lexipatch_resolve_export(idx: u32) -> usize {
    let i = idx as usize;
    if i >= EXPORT_COUNT {
        return 0;
    }
    let cached = LEXIPATCH_PROXY_SLOTS[i].load(Ordering::Acquire);
    if cached != 0 {
        return cached;
    }
    let real = load_real_system_dll();
    if real.is_null() {
        return 0;
    }
    if let Some(proc_addr) = GetProcAddress(real, EXPORT_NAMES[i].as_ptr()) {
        let addr = proc_addr as usize;
        LEXIPATCH_PROXY_SLOTS[i].store(addr, Ordering::Release);
        return addr;
    }
    0
}
