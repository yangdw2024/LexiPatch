#![cfg(windows)]

use std::ffi::CStr;
use windows_sys::Win32::Foundation::{HMODULE, MAX_PATH};
use windows_sys::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
use windows_sys::Win32::System::Memory::{VirtualProtect, PAGE_READWRITE};
use windows_sys::Win32::System::ProcessStatus::K32EnumProcessModules;
use windows_sys::Win32::System::Threading::GetCurrentProcess;

#[repr(C)]
struct ImageDosHeader {
    e_magic: u16,
    _pad: [u8; 58],
    e_lfanew: i32,
}

#[repr(C)]
struct ImageImportDescriptor {
    original_first_thunk: u32,
    time_date_stamp: u32,
    forwarder_chain: u32,
    name: u32,
    first_thunk: u32,
}

pub struct HookEntry {
    pub dll_name: &'static str,
    pub func_name: &'static str,
    pub replacement: usize,
    pub original_slot: *mut usize,
}

#[cfg(target_pointer_width = "64")]
const EXPECTED_OPT_MAGIC: u16 = 0x020B; // PE32+
#[cfg(target_pointer_width = "64")]
const IMPORT_DIR_OFFSET: usize = 120; // OptionalHeader64 DataDirectory[1]
#[cfg(target_pointer_width = "64")]
type ThunkWord = u64;
#[cfg(target_pointer_width = "64")]
const ORDINAL_FLAG: u64 = 1u64 << 63;

#[cfg(target_pointer_width = "32")]
const EXPECTED_OPT_MAGIC: u16 = 0x010B; // PE32
#[cfg(target_pointer_width = "32")]
const IMPORT_DIR_OFFSET: usize = 104; // OptionalHeader32 DataDirectory[1]
#[cfg(target_pointer_width = "32")]
type ThunkWord = u32;
#[cfg(target_pointer_width = "32")]
const ORDINAL_FLAG: u32 = 1u32 << 31;

/// Patches matching IAT entries in a single loaded PE module matching the current pointer width.
/// Safety: caller must ensure `module` is a valid loaded PE image handle.
pub unsafe fn patch_module_iat(module: HMODULE, hooks: &[HookEntry]) -> usize {
    if module.is_null() {
        return 0;
    }
    let base = module as usize;
    let dos = &*(base as *const ImageDosHeader);
    if dos.e_magic != 0x5A4D || dos.e_lfanew <= 0 {
        return 0;
    }
    let nt_base = base + dos.e_lfanew as usize;
    let nt_sig = *(nt_base as *const u32);
    if nt_sig != 0x0000_4550 {
        return 0;
    }
    let opt_base = nt_base + 24;
    let opt_magic = *(opt_base as *const u16);
    if opt_magic != EXPECTED_OPT_MAGIC {
        return 0;
    }
    let import_rva = *((opt_base + IMPORT_DIR_OFFSET) as *const u32);
    let import_size = *((opt_base + IMPORT_DIR_OFFSET + 4) as *const u32);
    if import_rva == 0 || import_size == 0 {
        return 0;
    }

    let mut patched = 0usize;
    let mut desc_ptr = (base + import_rva as usize) as *const ImageImportDescriptor;

    loop {
        let desc = &*desc_ptr;
        if desc.name == 0 || desc.first_thunk == 0 {
            break;
        }
        let dll_cstr = CStr::from_ptr((base + desc.name as usize) as *const i8);
        if let Ok(dll_str) = dll_cstr.to_str() {
            let mut ilt_ptr = (base
                + if desc.original_first_thunk != 0 {
                    desc.original_first_thunk
                } else {
                    desc.first_thunk
                } as usize) as *const ThunkWord;
            let mut iat_ptr = (base + desc.first_thunk as usize) as *mut usize;

            while *ilt_ptr != 0 && *iat_ptr != 0 {
                let thunk = *ilt_ptr;
                // Skip ordinal imports (high bit set)
                if (thunk & ORDINAL_FLAG) == 0 {
                    let name_ptr = (base + (thunk as usize) + 2) as *const i8;
                    if let Ok(fn_name) = CStr::from_ptr(name_ptr).to_str() {
                        for h in hooks {
                            if dll_str.eq_ignore_ascii_case(h.dll_name) && fn_name == h.func_name {
                                let current = *iat_ptr;
                                if current != h.replacement {
                                    let mut old_prot: u32 = 0;
                                    if VirtualProtect(
                                        iat_ptr as *const _,
                                        std::mem::size_of::<usize>(),
                                        PAGE_READWRITE,
                                        &mut old_prot,
                                    ) != 0
                                    {
                                        if *h.original_slot == 0 {
                                            *h.original_slot = current;
                                        }
                                        *iat_ptr = h.replacement;
                                        let mut dummy: u32 = 0;
                                        VirtualProtect(
                                            iat_ptr as *const _,
                                            std::mem::size_of::<usize>(),
                                            old_prot,
                                            &mut dummy,
                                        );
                                        patched += 1;
                                    }
                                }
                            }
                        }
                    }
                }
                ilt_ptr = ilt_ptr.add(1);
                iat_ptr = iat_ptr.add(1);
            }
        }
        desc_ptr = desc_ptr.add(1);
    }
    patched
}

/// Patches the main executable IAT immediately (loader-lock safe).
pub unsafe fn patch_main_executable(hooks: &[HookEntry]) -> usize {
    let main_mod = GetModuleHandleW(std::ptr::null());
    patch_module_iat(main_mod, hooks)
}

/// Patches all loaded modules residing in the same directory tree as the main executable
/// (e.g. tk85t.dll, wxmsw*.dll), skipping system DLLs and our own proxy DLL.
pub unsafe fn patch_app_directory_modules(self_module: HMODULE, hooks: &[HookEntry]) -> usize {
    let main_mod = GetModuleHandleW(std::ptr::null());
    let Some(app_dir) = module_dir_lower(main_mod) else {
        return 0;
    };
    let mut modules = vec![std::ptr::null_mut(); 512];
    let mut needed: u32 = 0;
    let ok = K32EnumProcessModules(
        GetCurrentProcess(),
        modules.as_mut_ptr(),
        (modules.len() * std::mem::size_of::<HMODULE>()) as u32,
        &mut needed,
    );
    if ok == 0 {
        return 0;
    }
    let count = ((needed as usize) / std::mem::size_of::<HMODULE>()).min(modules.len());
    let mut total = 0usize;
    for &m in &modules[..count] {
        if m.is_null() || m == self_module {
            continue;
        }
        if let Some(dir) = module_dir_lower(m) {
            if dir.starts_with(&app_dir) {
                total += patch_module_iat(m, hooks);
            }
        }
    }
    total
}

unsafe fn module_dir_lower(module: HMODULE) -> Option<String> {
    let mut buf = [0u16; MAX_PATH as usize];
    let len = GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32) as usize;
    if len == 0 || len >= buf.len() {
        return None;
    }
    let path = String::from_utf16_lossy(&buf[..len]);
    let idx = path.rfind('\\')?;
    Some(path[..=idx].to_ascii_lowercase())
}
