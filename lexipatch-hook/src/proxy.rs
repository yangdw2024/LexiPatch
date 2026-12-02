#![cfg(windows)]

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::OnceLock;
use windows_sys::Win32::Foundation::{HMODULE, MAX_PATH};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetProcAddress, LoadLibraryW,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

static SELF_MODULE: AtomicIsize = AtomicIsize::new(0);
static REAL_DLL: OnceLock<isize> = OnceLock::new();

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

unsafe fn resolve_real_proc(name: &[u8]) -> Option<*const c_void> {
    let real = load_real_system_dll();
    if real.is_null() {
        return None;
    }
    GetProcAddress(real, name.as_ptr()).map(|f| f as *const c_void)
}

// ============================================================================
// MSIMG32.dll proxy exports (used by VESTA.exe and wxWidgets/MFC apps)
// ============================================================================

#[no_mangle]
pub unsafe extern "system" fn AlphaBlend(
    hdc_dest: *mut c_void,
    x_dest: i32,
    y_dest: i32,
    w_dest: i32,
    h_dest: i32,
    hdc_src: *mut c_void,
    x_src: i32,
    y_src: i32,
    w_src: i32,
    h_src: i32,
    blend_fn: u32,
) -> i32 {
    type FnType = unsafe extern "system" fn(
        *mut c_void, i32, i32, i32, i32, *mut c_void, i32, i32, i32, i32, u32,
    ) -> i32;
    if let Some(p) = resolve_real_proc(b"AlphaBlend\0") {
        let f: FnType = std::mem::transmute(p);
        return f(hdc_dest, x_dest, y_dest, w_dest, h_dest, hdc_src, x_src, y_src, w_src, h_src, blend_fn);
    }
    0
}

#[no_mangle]
pub unsafe extern "system" fn GradientFill(
    hdc: *mut c_void,
    p_vertex: *mut c_void,
    n_vertex: u32,
    p_mesh: *mut c_void,
    n_mesh: u32,
    ul_mode: u32,
) -> i32 {
    type FnType = unsafe extern "system" fn(*mut c_void, *mut c_void, u32, *mut c_void, u32, u32) -> i32;
    if let Some(p) = resolve_real_proc(b"GradientFill\0") {
        let f: FnType = std::mem::transmute(p);
        return f(hdc, p_vertex, n_vertex, p_mesh, n_mesh, ul_mode);
    }
    0
}

#[no_mangle]
pub unsafe extern "system" fn TransparentBlt(
    hdc_dest: *mut c_void,
    x_dest: i32,
    y_dest: i32,
    w_dest: i32,
    h_dest: i32,
    hdc_src: *mut c_void,
    x_src: i32,
    y_src: i32,
    w_src: i32,
    h_src: i32,
    cr_transparent: u32,
) -> i32 {
    type FnType = unsafe extern "system" fn(
        *mut c_void, i32, i32, i32, i32, *mut c_void, i32, i32, i32, i32, u32,
    ) -> i32;
    if let Some(p) = resolve_real_proc(b"TransparentBlt\0") {
        let f: FnType = std::mem::transmute(p);
        return f(hdc_dest, x_dest, y_dest, w_dest, h_dest, hdc_src, x_src, y_src, w_src, h_src, cr_transparent);
    }
    0
}

#[no_mangle]
pub unsafe extern "system" fn vSetDdrawflag() {
    type FnType = unsafe extern "system" fn();
    if let Some(p) = resolve_real_proc(b"vSetDdrawflag\0") {
        let f: FnType = std::mem::transmute(p);
        f();
    }
}

// ============================================================================
// WINMM.dll proxy exports (used by vmd.exe and multimedia/FLTK/SDL apps)
// ============================================================================

#[no_mangle]
pub unsafe extern "system" fn joyGetPosEx(u_joy_id: u32, pji: *mut c_void) -> u32 {
    type FnType = unsafe extern "system" fn(u32, *mut c_void) -> u32;
    if let Some(p) = resolve_real_proc(b"joyGetPosEx\0") {
        let f: FnType = std::mem::transmute(p);
        return f(u_joy_id, pji);
    }
    165 // JOYERR_PARMS
}

#[no_mangle]
pub unsafe extern "system" fn joyGetDevCapsA(u_joy_id: usize, pjc: *mut c_void, cbjc: u32) -> u32 {
    type FnType = unsafe extern "system" fn(usize, *mut c_void, u32) -> u32;
    if let Some(p) = resolve_real_proc(b"joyGetDevCapsA\0") {
        let f: FnType = std::mem::transmute(p);
        return f(u_joy_id, pjc, cbjc);
    }
    165
}

#[no_mangle]
pub unsafe extern "system" fn joyGetDevCapsW(u_joy_id: usize, pjc: *mut c_void, cbjc: u32) -> u32 {
    type FnType = unsafe extern "system" fn(usize, *mut c_void, u32) -> u32;
    if let Some(p) = resolve_real_proc(b"joyGetDevCapsW\0") {
        let f: FnType = std::mem::transmute(p);
        return f(u_joy_id, pjc, cbjc);
    }
    165
}

#[no_mangle]
pub unsafe extern "system" fn joyGetNumDevs() -> u32 {
    type FnType = unsafe extern "system" fn() -> u32;
    if let Some(p) = resolve_real_proc(b"joyGetNumDevs\0") {
        let f: FnType = std::mem::transmute(p);
        return f();
    }
    0
}

#[no_mangle]
pub unsafe extern "system" fn timeGetTime() -> u32 {
    type FnType = unsafe extern "system" fn() -> u32;
    if let Some(p) = resolve_real_proc(b"timeGetTime\0") {
        let f: FnType = std::mem::transmute(p);
        return f();
    }
    0
}

#[no_mangle]
pub unsafe extern "system" fn timeBeginPeriod(u_period: u32) -> u32 {
    type FnType = unsafe extern "system" fn(u32) -> u32;
    if let Some(p) = resolve_real_proc(b"timeBeginPeriod\0") {
        let f: FnType = std::mem::transmute(p);
        return f(u_period);
    }
    0
}

#[no_mangle]
pub unsafe extern "system" fn timeEndPeriod(u_period: u32) -> u32 {
    type FnType = unsafe extern "system" fn(u32) -> u32;
    if let Some(p) = resolve_real_proc(b"timeEndPeriod\0") {
        let f: FnType = std::mem::transmute(p);
        return f(u_period);
    }
    0
}

#[no_mangle]
pub unsafe extern "system" fn timeGetDevCaps(ptc: *mut c_void, cbtc: u32) -> u32 {
    type FnType = unsafe extern "system" fn(*mut c_void, u32) -> u32;
    if let Some(p) = resolve_real_proc(b"timeGetDevCaps\0") {
        let f: FnType = std::mem::transmute(p);
        return f(ptc, cbtc);
    }
    0
}

#[no_mangle]
pub unsafe extern "system" fn PlaySoundA(psz_sound: *const u8, hmod: HMODULE, fdw_sound: u32) -> i32 {
    type FnType = unsafe extern "system" fn(*const u8, HMODULE, u32) -> i32;
    if let Some(p) = resolve_real_proc(b"PlaySoundA\0") {
        let f: FnType = std::mem::transmute(p);
        return f(psz_sound, hmod, fdw_sound);
    }
    0
}

#[no_mangle]
pub unsafe extern "system" fn PlaySoundW(psz_sound: *const u16, hmod: HMODULE, fdw_sound: u32) -> i32 {
    type FnType = unsafe extern "system" fn(*const u16, HMODULE, u32) -> i32;
    if let Some(p) = resolve_real_proc(b"PlaySoundW\0") {
        let f: FnType = std::mem::transmute(p);
        return f(psz_sound, hmod, fdw_sound);
    }
    0
}

// ============================================================================
// VERSION.dll proxy exports (widely imported by general Windows apps)
// ============================================================================

#[no_mangle]
pub unsafe extern "system" fn GetFileVersionInfoSizeA(lptstr_filename: *const u8, lpdw_handle: *mut u32) -> u32 {
    type FnType = unsafe extern "system" fn(*const u8, *mut u32) -> u32;
    if let Some(p) = resolve_real_proc(b"GetFileVersionInfoSizeA\0") {
        let f: FnType = std::mem::transmute(p);
        return f(lptstr_filename, lpdw_handle);
    }
    0
}

#[no_mangle]
pub unsafe extern "system" fn GetFileVersionInfoSizeW(lptstr_filename: *const u16, lpdw_handle: *mut u32) -> u32 {
    type FnType = unsafe extern "system" fn(*const u16, *mut u32) -> u32;
    if let Some(p) = resolve_real_proc(b"GetFileVersionInfoSizeW\0") {
        let f: FnType = std::mem::transmute(p);
        return f(lptstr_filename, lpdw_handle);
    }
    0
}

#[no_mangle]
pub unsafe extern "system" fn GetFileVersionInfoA(lptstr_filename: *const u8, dw_handle: u32, dw_len: u32, lp_data: *mut c_void) -> i32 {
    type FnType = unsafe extern "system" fn(*const u8, u32, u32, *mut c_void) -> i32;
    if let Some(p) = resolve_real_proc(b"GetFileVersionInfoA\0") {
        let f: FnType = std::mem::transmute(p);
        return f(lptstr_filename, dw_handle, dw_len, lp_data);
    }
    0
}

#[no_mangle]
pub unsafe extern "system" fn GetFileVersionInfoW(lptstr_filename: *const u16, dw_handle: u32, dw_len: u32, lp_data: *mut c_void) -> i32 {
    type FnType = unsafe extern "system" fn(*const u16, u32, u32, *mut c_void) -> i32;
    if let Some(p) = resolve_real_proc(b"GetFileVersionInfoW\0") {
        let f: FnType = std::mem::transmute(p);
        return f(lptstr_filename, dw_handle, dw_len, lp_data);
    }
    0
}

#[no_mangle]
pub unsafe extern "system" fn GetFileVersionInfoSizeExA(dw_flags: u32, lpwstr_filename: *const u8, lpdw_handle: *mut u32) -> u32 {
    type FnType = unsafe extern "system" fn(u32, *const u8, *mut u32) -> u32;
    if let Some(p) = resolve_real_proc(b"GetFileVersionInfoSizeExA\0") {
        let f: FnType = std::mem::transmute(p);
        return f(dw_flags, lpwstr_filename, lpdw_handle);
    }
    0
}

#[no_mangle]
pub unsafe extern "system" fn GetFileVersionInfoSizeExW(dw_flags: u32, lpwstr_filename: *const u16, lpdw_handle: *mut u32) -> u32 {
    type FnType = unsafe extern "system" fn(u32, *const u16, *mut u32) -> u32;
    if let Some(p) = resolve_real_proc(b"GetFileVersionInfoSizeExW\0") {
        let f: FnType = std::mem::transmute(p);
        return f(dw_flags, lpwstr_filename, lpdw_handle);
    }
    0
}

#[no_mangle]
pub unsafe extern "system" fn GetFileVersionInfoExA(dw_flags: u32, lpwstr_filename: *const u8, dw_handle: u32, dw_len: u32, lp_data: *mut c_void) -> i32 {
    type FnType = unsafe extern "system" fn(u32, *const u8, u32, u32, *mut c_void) -> i32;
    if let Some(p) = resolve_real_proc(b"GetFileVersionInfoExA\0") {
        let f: FnType = std::mem::transmute(p);
        return f(dw_flags, lpwstr_filename, dw_handle, dw_len, lp_data);
    }
    0
}

#[no_mangle]
pub unsafe extern "system" fn GetFileVersionInfoExW(dw_flags: u32, lpwstr_filename: *const u16, dw_handle: u32, dw_len: u32, lp_data: *mut c_void) -> i32 {
    type FnType = unsafe extern "system" fn(u32, *const u16, u32, u32, *mut c_void) -> i32;
    if let Some(p) = resolve_real_proc(b"GetFileVersionInfoExW\0") {
        let f: FnType = std::mem::transmute(p);
        return f(dw_flags, lpwstr_filename, dw_handle, dw_len, lp_data);
    }
    0
}

#[no_mangle]
pub unsafe extern "system" fn VerQueryValueA(p_block: *const c_void, lp_sub_block: *const u8, lplp_buffer: *mut *mut c_void, pu_len: *mut u32) -> i32 {
    type FnType = unsafe extern "system" fn(*const c_void, *const u8, *mut *mut c_void, *mut u32) -> i32;
    if let Some(p) = resolve_real_proc(b"VerQueryValueA\0") {
        let f: FnType = std::mem::transmute(p);
        return f(p_block, lp_sub_block, lplp_buffer, pu_len);
    }
    0
}

#[no_mangle]
pub unsafe extern "system" fn VerQueryValueW(p_block: *const c_void, lp_sub_block: *const u16, lplp_buffer: *mut *mut c_void, pu_len: *mut u32) -> i32 {
    type FnType = unsafe extern "system" fn(*const c_void, *const u16, *mut *mut c_void, *mut u32) -> i32;
    if let Some(p) = resolve_real_proc(b"VerQueryValueW\0") {
        let f: FnType = std::mem::transmute(p);
        return f(p_block, lp_sub_block, lplp_buffer, pu_len);
    }
    0
}
