#![cfg(windows)]

use crate::dict::global_engine;
use crate::iat::{patch_app_directory_modules, patch_main_executable, HookEntry};
use crate::proxy::get_self_module;
use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use windows_sys::Win32::Foundation::{BOOL, HINSTANCE, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Globalization::{MultiByteToWideChar, WideCharToMultiByte};
use windows_sys::Win32::Graphics::Gdi::{HDC, HFONT};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::UI::WindowsAndMessaging::{HMENU, MENUITEMINFOW};

thread_local! {
    static IN_HOOK: Cell<bool> = const { Cell::new(false) };
}

static PATCHED_SUB_DLLS: AtomicBool = AtomicBool::new(false);

pub(crate) struct HookGuard;
impl HookGuard {
    pub(crate) fn enter() -> Option<Self> {
        IN_HOOK.with(|flag| {
            if flag.get() {
                None
            } else {
                flag.set(true);
                Some(Self)
            }
        })
    }
}
impl Drop for HookGuard {
    fn drop(&mut self) {
        IN_HOOK.with(|flag| flag.set(false));
    }
}

// Original function pointer storage (written once during IAT hook setup)
static mut ORIG_CREATE_WINDOW_EX_W: usize = 0;
static mut ORIG_CREATE_WINDOW_EX_A: usize = 0;
static mut ORIG_SET_WINDOW_TEXT_W: usize = 0;
static mut ORIG_SET_WINDOW_TEXT_A: usize = 0;
static mut ORIG_SET_DLG_ITEM_TEXT_A: usize = 0;
static mut ORIG_APPEND_MENU_W: usize = 0;
static mut ORIG_APPEND_MENU_A: usize = 0;
static mut ORIG_INSERT_MENU_W: usize = 0;
static mut ORIG_INSERT_MENU_A: usize = 0;
static mut ORIG_MODIFY_MENU_W: usize = 0;
static mut ORIG_MODIFY_MENU_A: usize = 0;
static mut ORIG_INSERT_MENU_ITEM_W: usize = 0;
static mut ORIG_SET_MENU_ITEM_INFO_W: usize = 0;
static mut ORIG_DRAW_TEXT_W: usize = 0;
static mut ORIG_DRAW_TEXT_A: usize = 0;
static mut ORIG_MESSAGE_BOX_W: usize = 0;
static mut ORIG_MESSAGE_BOX_A: usize = 0;
static mut ORIG_SEND_MESSAGE_W: usize = 0;
static mut ORIG_SEND_MESSAGE_A: usize = 0;
static mut ORIG_LOAD_STRING_A: usize = 0;
static mut ORIG_TEXT_OUT_W: usize = 0;
static mut ORIG_TEXT_OUT_A: usize = 0;
static mut ORIG_EXT_TEXT_OUT_W: usize = 0;
static mut ORIG_GET_TEXT_EXTENT_POINT_32_W: usize = 0;
static mut ORIG_GET_TEXT_EXTENT_POINT_32_A: usize = 0;
static mut ORIG_GET_TEXT_EXTENT_EX_POINT_W: usize = 0;
static mut ORIG_CREATE_FONT_A: usize = 0;
static mut ORIG_DRAW_THEME_TEXT_EX: usize = 0;

static FALLBACK_CREATE_WINDOW_EX_W: AtomicUsize = AtomicUsize::new(0);
static FALLBACK_SET_WINDOW_TEXT_W: AtomicUsize = AtomicUsize::new(0);
static FALLBACK_SET_DLG_ITEM_TEXT_W: AtomicUsize = AtomicUsize::new(0);
static FALLBACK_APPEND_MENU_W: AtomicUsize = AtomicUsize::new(0);
static FALLBACK_INSERT_MENU_W: AtomicUsize = AtomicUsize::new(0);
static FALLBACK_MODIFY_MENU_W: AtomicUsize = AtomicUsize::new(0);
static FALLBACK_DRAW_TEXT_W: AtomicUsize = AtomicUsize::new(0);
static FALLBACK_MESSAGE_BOX_W: AtomicUsize = AtomicUsize::new(0);
static FALLBACK_SEND_MESSAGE_W: AtomicUsize = AtomicUsize::new(0);
static FALLBACK_TEXT_OUT_W: AtomicUsize = AtomicUsize::new(0);
static FALLBACK_GET_TEXT_EXTENT_POINT_32_W: AtomicUsize = AtomicUsize::new(0);

unsafe fn build_hook_table() -> Vec<HookEntry> {
    #[allow(unused_mut)]
    let mut table = vec![
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "CreateWindowExW",
            replacement: hook_create_window_ex_w as *const () as usize,
            original_slot: &raw mut ORIG_CREATE_WINDOW_EX_W,
        },
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "CreateWindowExA",
            replacement: hook_create_window_ex_a as *const () as usize,
            original_slot: &raw mut ORIG_CREATE_WINDOW_EX_A,
        },
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "SetWindowTextW",
            replacement: hook_set_window_text_w as *const () as usize,
            original_slot: &raw mut ORIG_SET_WINDOW_TEXT_W,
        },
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "SetWindowTextA",
            replacement: hook_set_window_text_a as *const () as usize,
            original_slot: &raw mut ORIG_SET_WINDOW_TEXT_A,
        },
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "SetDlgItemTextA",
            replacement: hook_set_dlg_item_text_a as *const () as usize,
            original_slot: &raw mut ORIG_SET_DLG_ITEM_TEXT_A,
        },
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "AppendMenuW",
            replacement: hook_append_menu_w as *const () as usize,
            original_slot: &raw mut ORIG_APPEND_MENU_W,
        },
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "AppendMenuA",
            replacement: hook_append_menu_a as *const () as usize,
            original_slot: &raw mut ORIG_APPEND_MENU_A,
        },
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "InsertMenuW",
            replacement: hook_insert_menu_w as *const () as usize,
            original_slot: &raw mut ORIG_INSERT_MENU_W,
        },
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "InsertMenuA",
            replacement: hook_insert_menu_a as *const () as usize,
            original_slot: &raw mut ORIG_INSERT_MENU_A,
        },
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "ModifyMenuW",
            replacement: hook_modify_menu_w as *const () as usize,
            original_slot: &raw mut ORIG_MODIFY_MENU_W,
        },
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "ModifyMenuA",
            replacement: hook_modify_menu_a as *const () as usize,
            original_slot: &raw mut ORIG_MODIFY_MENU_A,
        },
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "InsertMenuItemW",
            replacement: hook_insert_menu_item_w as *const () as usize,
            original_slot: &raw mut ORIG_INSERT_MENU_ITEM_W,
        },
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "SetMenuItemInfoW",
            replacement: hook_set_menu_item_info_w as *const () as usize,
            original_slot: &raw mut ORIG_SET_MENU_ITEM_INFO_W,
        },
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "DrawTextW",
            replacement: hook_draw_text_w as *const () as usize,
            original_slot: &raw mut ORIG_DRAW_TEXT_W,
        },
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "DrawTextA",
            replacement: hook_draw_text_a as *const () as usize,
            original_slot: &raw mut ORIG_DRAW_TEXT_A,
        },
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "MessageBoxW",
            replacement: hook_message_box_w as *const () as usize,
            original_slot: &raw mut ORIG_MESSAGE_BOX_W,
        },
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "MessageBoxA",
            replacement: hook_message_box_a as *const () as usize,
            original_slot: &raw mut ORIG_MESSAGE_BOX_A,
        },
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "SendMessageW",
            replacement: hook_send_message_w as *const () as usize,
            original_slot: &raw mut ORIG_SEND_MESSAGE_W,
        },
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "SendMessageA",
            replacement: hook_send_message_a as *const () as usize,
            original_slot: &raw mut ORIG_SEND_MESSAGE_A,
        },
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "LoadStringA",
            replacement: hook_load_string_a as *const () as usize,
            original_slot: &raw mut ORIG_LOAD_STRING_A,
        },
        HookEntry {
            dll_name: "GDI32.dll",
            func_name: "TextOutW",
            replacement: hook_text_out_w as *const () as usize,
            original_slot: &raw mut ORIG_TEXT_OUT_W,
        },
        HookEntry {
            dll_name: "GDI32.dll",
            func_name: "TextOutA",
            replacement: hook_text_out_a as *const () as usize,
            original_slot: &raw mut ORIG_TEXT_OUT_A,
        },
        HookEntry {
            dll_name: "GDI32.dll",
            func_name: "ExtTextOutW",
            replacement: hook_ext_text_out_w as *const () as usize,
            original_slot: &raw mut ORIG_EXT_TEXT_OUT_W,
        },
        HookEntry {
            dll_name: "GDI32.dll",
            func_name: "GetTextExtentPoint32W",
            replacement: hook_get_text_extent_point_32_w as *const () as usize,
            original_slot: &raw mut ORIG_GET_TEXT_EXTENT_POINT_32_W,
        },
        HookEntry {
            dll_name: "GDI32.dll",
            func_name: "GetTextExtentPoint32A",
            replacement: hook_get_text_extent_point_32_a as *const () as usize,
            original_slot: &raw mut ORIG_GET_TEXT_EXTENT_POINT_32_A,
        },
        HookEntry {
            dll_name: "GDI32.dll",
            func_name: "GetTextExtentExPointW",
            replacement: hook_get_text_extent_ex_point_w as *const () as usize,
            original_slot: &raw mut ORIG_GET_TEXT_EXTENT_EX_POINT_W,
        },
        HookEntry {
            dll_name: "GDI32.dll",
            func_name: "CreateFontA",
            replacement: hook_create_font_a as *const () as usize,
            original_slot: &raw mut ORIG_CREATE_FONT_A,
        },
        HookEntry {
            dll_name: "UxTheme.dll",
            func_name: "DrawThemeTextEx",
            replacement: hook_draw_theme_text_ex as *const () as usize,
            original_slot: &raw mut ORIG_DRAW_THEME_TEXT_EX,
        },
    ];
    #[cfg(target_arch = "x86_64")]
    crate::qt::append_hooks(&mut table);
    table
}

pub unsafe fn install_initial_hooks() {
    let hooks = build_hook_table();
    let _ = patch_main_executable(&hooks);
    // Also patch static sibling DLLs (e.g. QtGui4.dll, scutil_gui_*.dll) immediately so
    // modular C++/Qt apps whose main exe does not import CreateWindowExW still get hooked.
    let _ = patch_app_directory_modules(get_self_module(), &hooks);
}

unsafe fn ensure_sub_dll_hooks() {
    if !PATCHED_SUB_DLLS.swap(true, Ordering::SeqCst) {
        let hooks = build_hook_table();
        let _ = patch_app_directory_modules(get_self_module(), &hooks);
    }
}

pub(crate) unsafe fn read_wide_z(ptr: *const u16) -> Option<String> {
    if (ptr as usize) < 0x10000 {
        return None;
    }
    let mut len = 0usize;
    while len < 8192 && *ptr.add(len) != 0 {
        len += 1;
    }
    if len == 0 {
        return None;
    }
    let slice = std::slice::from_raw_parts(ptr, len);
    Some(String::from_utf16_lossy(slice))
}

unsafe fn read_wide_n(ptr: *const u16, n: i32) -> Option<String> {
    if (ptr as usize) < 0x10000 || n == 0 {
        return None;
    }
    if n < 0 {
        return read_wide_z(ptr);
    }
    let len = (n as usize).min(8192);
    let slice = std::slice::from_raw_parts(ptr, len);
    Some(String::from_utf16_lossy(slice))
}

fn translate_to_wide_z(s: &str) -> Option<Vec<u16>> {
    let engine = global_engine()?;
    let tr = engine.translate(s)?;
    let mut buf: Vec<u16> = tr.encode_utf16().collect();
    buf.push(0);
    Some(buf)
}

fn translate_to_wide(s: &str) -> Option<Vec<u16>> {
    let engine = global_engine()?;
    let tr = engine.translate(s)?;
    Some(tr.encode_utf16().collect())
}

const USER32_W: [u16; 11] = [
    b'U' as u16, b'S' as u16, b'E' as u16, b'R' as u16, b'3' as u16, b'2' as u16,
    b'.' as u16, b'd' as u16, b'l' as u16, b'l' as u16, 0,
];
const GDI32_W: [u16; 10] = [
    b'G' as u16, b'D' as u16, b'I' as u16, b'3' as u16, b'2' as u16,
    b'.' as u16, b'd' as u16, b'l' as u16, b'l' as u16, 0,
];

unsafe fn resolve_w_fallback(
    iat_orig: usize,
    cache: &AtomicUsize,
    dll_w: &[u16],
    func: &[u8],
) -> usize {
    if iat_orig != 0 {
        return iat_orig;
    }
    let cached = cache.load(Ordering::Relaxed);
    if cached != 0 {
        return cached;
    }
    let hmod = GetModuleHandleW(dll_w.as_ptr());
    if hmod.is_null() {
        return 0;
    }
    if let Some(p) = GetProcAddress(hmod, func.as_ptr()) {
        let addr = p as usize;
        cache.store(addr, Ordering::Relaxed);
        return addr;
    }
    0
}

unsafe fn decode_ansi_bytes(slice: &[u8]) -> Option<String> {
    if slice.is_empty() || slice.len() > 8192 {
        return None;
    }
    if let Ok(s) = std::str::from_utf8(slice) {
        return Some(s.to_string());
    }
    let needed = MultiByteToWideChar(0, 0, slice.as_ptr(), slice.len() as i32, std::ptr::null_mut(), 0);
    if needed <= 0 || needed > 8192 {
        return None;
    }
    let mut wbuf = vec![0u16; needed as usize];
    let written = MultiByteToWideChar(0, 0, slice.as_ptr(), slice.len() as i32, wbuf.as_mut_ptr(), needed);
    if written <= 0 {
        return None;
    }
    Some(String::from_utf16_lossy(&wbuf[..written as usize]))
}

unsafe fn encode_cp_acp_lossless(utf8: &str) -> Option<Vec<u8>> {
    let wide: Vec<u16> = utf8.encode_utf16().collect();
    if wide.is_empty() {
        return None;
    }
    let mut used_default: i32 = 0;
    let needed = WideCharToMultiByte(
        0,
        0,
        wide.as_ptr(),
        wide.len() as i32,
        std::ptr::null_mut(),
        0,
        std::ptr::null(),
        &mut used_default,
    );
    if needed <= 0 || used_default != 0 {
        return None;
    }
    let mut out = vec![0u8; needed as usize + 1];
    let written = WideCharToMultiByte(
        0,
        0,
        wide.as_ptr(),
        wide.len() as i32,
        out.as_mut_ptr(),
        needed,
        std::ptr::null(),
        &mut used_default,
    );
    if written <= 0 || used_default != 0 {
        return None;
    }
    out.truncate(written as usize);
    out.push(0);
    Some(out)
}

pub(crate) unsafe fn read_ansi_z(ptr: *const u8) -> Option<String> {
    if (ptr as usize) < 0x10000 {
        return None;
    }
    let slice = std::ffi::CStr::from_ptr(ptr as *const i8).to_bytes();
    decode_ansi_bytes(slice)
}

unsafe fn read_ansi_n(ptr: *const u8, n: i32) -> Option<String> {
    if (ptr as usize) < 0x10000 || n <= 0 {
        return None;
    }
    let len = (n as usize).min(8192);
    let slice = std::slice::from_raw_parts(ptr, len);
    decode_ansi_bytes(slice)
}

// ============================================================================
// USER32.dll hooks
// ============================================================================

unsafe extern "system" fn hook_create_window_ex_w(
    dw_ex_style: u32,
    lp_class_name: *const u16,
    lp_window_name: *const u16,
    dw_style: u32,
    x: i32,
    y: i32,
    n_width: i32,
    n_height: i32,
    hwnd_parent: HWND,
    h_menu: HMENU,
    h_instance: HINSTANCE,
    lp_param: *const c_void,
) -> HWND {
    type FnType = unsafe extern "system" fn(
        u32, *const u16, *const u16, u32, i32, i32, i32, i32, HWND, HMENU, HINSTANCE, *const c_void,
    ) -> HWND;
    let orig: FnType = std::mem::transmute(ORIG_CREATE_WINDOW_EX_W);
    if let Some(_g) = HookGuard::enter() {
        ensure_sub_dll_hooks();
        if let Some(text) = read_wide_z(lp_window_name) {
            if let Some(buf) = translate_to_wide_z(&text) {
                return orig(
                    dw_ex_style, lp_class_name, buf.as_ptr(), dw_style, x, y, n_width, n_height,
                    hwnd_parent, h_menu, h_instance, lp_param,
                );
            }
        }
    }
    orig(
        dw_ex_style, lp_class_name, lp_window_name, dw_style, x, y, n_width, n_height,
        hwnd_parent, h_menu, h_instance, lp_param,
    )
}

unsafe extern "system" fn hook_create_window_ex_a(
    dw_ex_style: u32,
    lp_class_name: *const u8,
    lp_window_name: *const u8,
    dw_style: u32,
    x: i32,
    y: i32,
    n_width: i32,
    n_height: i32,
    hwnd_parent: HWND,
    h_menu: HMENU,
    h_instance: HINSTANCE,
    lp_param: *const c_void,
) -> HWND {
    type FnType = unsafe extern "system" fn(
        u32, *const u8, *const u8, u32, i32, i32, i32, i32, HWND, HMENU, HINSTANCE, *const c_void,
    ) -> HWND;
    let orig: FnType = std::mem::transmute(ORIG_CREATE_WINDOW_EX_A);
    if let Some(_g) = HookGuard::enter() {
        ensure_sub_dll_hooks();
        let w_fn = resolve_w_fallback(
            ORIG_CREATE_WINDOW_EX_W,
            &FALLBACK_CREATE_WINDOW_EX_W,
            &USER32_W,
            b"CreateWindowExW\0",
        );
        if w_fn != 0 {
            if let Some(text) = read_ansi_z(lp_window_name) {
                if let Some(title_buf) = translate_to_wide_z(&text) {
                    let class_buf = if (lp_class_name as usize) < 0x10000 {
                        None
                    } else {
                        read_ansi_z(lp_class_name)
                            .map(|s| s.encode_utf16().chain([0]).collect::<Vec<u16>>())
                    };
                    let class_ptr = class_buf
                        .as_ref()
                        .map_or(lp_class_name as *const u16, |b| b.as_ptr());
                    type FnW = unsafe extern "system" fn(
                        u32, *const u16, *const u16, u32, i32, i32, i32, i32, HWND, HMENU, HINSTANCE, *const c_void,
                    ) -> HWND;
                    let orig_w: FnW = std::mem::transmute(w_fn);
                    return orig_w(
                        dw_ex_style, class_ptr, title_buf.as_ptr(), dw_style, x, y, n_width,
                        n_height, hwnd_parent, h_menu, h_instance, lp_param,
                    );
                }
            }
        }
    }
    orig(
        dw_ex_style, lp_class_name, lp_window_name, dw_style, x, y, n_width, n_height,
        hwnd_parent, h_menu, h_instance, lp_param,
    )
}

unsafe extern "system" fn hook_set_window_text_w(hwnd: HWND, lp_string: *const u16) -> BOOL {
    type FnType = unsafe extern "system" fn(HWND, *const u16) -> BOOL;
    let orig: FnType = std::mem::transmute(ORIG_SET_WINDOW_TEXT_W);
    if let Some(_g) = HookGuard::enter() {
        if let Some(text) = read_wide_z(lp_string) {
            if let Some(buf) = translate_to_wide_z(&text) {
                return orig(hwnd, buf.as_ptr());
            }
        }
    }
    orig(hwnd, lp_string)
}

unsafe extern "system" fn hook_set_window_text_a(hwnd: HWND, lp_string: *const u8) -> BOOL {
    type FnType = unsafe extern "system" fn(HWND, *const u8) -> BOOL;
    let orig: FnType = std::mem::transmute(ORIG_SET_WINDOW_TEXT_A);
    if let Some(_g) = HookGuard::enter() {
        let w_fn = resolve_w_fallback(
            ORIG_SET_WINDOW_TEXT_W,
            &FALLBACK_SET_WINDOW_TEXT_W,
            &USER32_W,
            b"SetWindowTextW\0",
        );
        if w_fn != 0 {
            if let Some(text) = read_ansi_z(lp_string) {
                if let Some(buf) = translate_to_wide_z(&text) {
                    type FnW = unsafe extern "system" fn(HWND, *const u16) -> BOOL;
                    let orig_w: FnW = std::mem::transmute(w_fn);
                    return orig_w(hwnd, buf.as_ptr());
                }
            }
        }
    }
    orig(hwnd, lp_string)
}

unsafe extern "system" fn hook_set_dlg_item_text_a(
    h_dlg: HWND,
    n_id_dlg_item: i32,
    lp_string: *const u8,
) -> BOOL {
    type FnType = unsafe extern "system" fn(HWND, i32, *const u8) -> BOOL;
    let orig: FnType = std::mem::transmute(ORIG_SET_DLG_ITEM_TEXT_A);
    if let Some(_g) = HookGuard::enter() {
        let w_fn = resolve_w_fallback(
            0,
            &FALLBACK_SET_DLG_ITEM_TEXT_W,
            &USER32_W,
            b"SetDlgItemTextW\0",
        );
        if w_fn != 0 {
            if let Some(text) = read_ansi_z(lp_string) {
                if let Some(buf) = translate_to_wide_z(&text) {
                    type FnW = unsafe extern "system" fn(HWND, i32, *const u16) -> BOOL;
                    let orig_w: FnW = std::mem::transmute(w_fn);
                    return orig_w(h_dlg, n_id_dlg_item, buf.as_ptr());
                }
            }
        }
    }
    orig(h_dlg, n_id_dlg_item, lp_string)
}

const MF_NON_STRING_MASK: u32 = 0x0004 | 0x0100 | 0x0800; // MF_BITMAP | MF_OWNERDRAW | MF_SEPARATOR

unsafe extern "system" fn hook_append_menu_w(
    h_menu: HMENU,
    u_flags: u32,
    u_id_new_item: usize,
    lp_new_item: *const u16,
) -> BOOL {
    type FnType = unsafe extern "system" fn(HMENU, u32, usize, *const u16) -> BOOL;
    let orig: FnType = std::mem::transmute(ORIG_APPEND_MENU_W);
    if let Some(_g) = HookGuard::enter() {
        if (u_flags & MF_NON_STRING_MASK) == 0 {
            if let Some(text) = read_wide_z(lp_new_item) {
                if let Some(buf) = translate_to_wide_z(&text) {
                    return orig(h_menu, u_flags, u_id_new_item, buf.as_ptr());
                }
            }
        }
    }
    orig(h_menu, u_flags, u_id_new_item, lp_new_item)
}

unsafe extern "system" fn hook_append_menu_a(
    h_menu: HMENU,
    u_flags: u32,
    u_id_new_item: usize,
    lp_new_item: *const u8,
) -> BOOL {
    type FnType = unsafe extern "system" fn(HMENU, u32, usize, *const u8) -> BOOL;
    let orig: FnType = std::mem::transmute(ORIG_APPEND_MENU_A);
    if let Some(_g) = HookGuard::enter() {
        if (u_flags & MF_NON_STRING_MASK) == 0 {
            let w_fn = resolve_w_fallback(
                ORIG_APPEND_MENU_W,
                &FALLBACK_APPEND_MENU_W,
                &USER32_W,
                b"AppendMenuW\0",
            );
            if w_fn != 0 {
                if let Some(text) = read_ansi_z(lp_new_item) {
                    if let Some(buf) = translate_to_wide_z(&text) {
                        type FnW = unsafe extern "system" fn(HMENU, u32, usize, *const u16) -> BOOL;
                        let orig_w: FnW = std::mem::transmute(w_fn);
                        return orig_w(h_menu, u_flags, u_id_new_item, buf.as_ptr());
                    }
                }
            }
        }
    }
    orig(h_menu, u_flags, u_id_new_item, lp_new_item)
}

unsafe extern "system" fn hook_insert_menu_w(
    h_menu: HMENU,
    u_position: u32,
    u_flags: u32,
    u_id_new_item: usize,
    lp_new_item: *const u16,
) -> BOOL {
    type FnType = unsafe extern "system" fn(HMENU, u32, u32, usize, *const u16) -> BOOL;
    let orig: FnType = std::mem::transmute(ORIG_INSERT_MENU_W);
    if let Some(_g) = HookGuard::enter() {
        if (u_flags & MF_NON_STRING_MASK) == 0 {
            if let Some(text) = read_wide_z(lp_new_item) {
                if let Some(buf) = translate_to_wide_z(&text) {
                    return orig(h_menu, u_position, u_flags, u_id_new_item, buf.as_ptr());
                }
            }
        }
    }
    orig(h_menu, u_position, u_flags, u_id_new_item, lp_new_item)
}

unsafe extern "system" fn hook_insert_menu_a(
    h_menu: HMENU,
    u_position: u32,
    u_flags: u32,
    u_id_new_item: usize,
    lp_new_item: *const u8,
) -> BOOL {
    type FnType = unsafe extern "system" fn(HMENU, u32, u32, usize, *const u8) -> BOOL;
    let orig: FnType = std::mem::transmute(ORIG_INSERT_MENU_A);
    if let Some(_g) = HookGuard::enter() {
        if (u_flags & MF_NON_STRING_MASK) == 0 {
            let w_fn = resolve_w_fallback(
                ORIG_INSERT_MENU_W,
                &FALLBACK_INSERT_MENU_W,
                &USER32_W,
                b"InsertMenuW\0",
            );
            if w_fn != 0 {
                if let Some(text) = read_ansi_z(lp_new_item) {
                    if let Some(buf) = translate_to_wide_z(&text) {
                        type FnW =
                            unsafe extern "system" fn(HMENU, u32, u32, usize, *const u16) -> BOOL;
                        let orig_w: FnW = std::mem::transmute(w_fn);
                        return orig_w(h_menu, u_position, u_flags, u_id_new_item, buf.as_ptr());
                    }
                }
            }
        }
    }
    orig(h_menu, u_position, u_flags, u_id_new_item, lp_new_item)
}

unsafe extern "system" fn hook_modify_menu_w(
    h_menu: HMENU,
    u_position: u32,
    u_flags: u32,
    u_id_new_item: usize,
    lp_new_item: *const u16,
) -> BOOL {
    type FnType = unsafe extern "system" fn(HMENU, u32, u32, usize, *const u16) -> BOOL;
    let orig: FnType = std::mem::transmute(ORIG_MODIFY_MENU_W);
    if let Some(_g) = HookGuard::enter() {
        if (u_flags & MF_NON_STRING_MASK) == 0 {
            if let Some(text) = read_wide_z(lp_new_item) {
                if let Some(buf) = translate_to_wide_z(&text) {
                    return orig(h_menu, u_position, u_flags, u_id_new_item, buf.as_ptr());
                }
            }
        }
    }
    orig(h_menu, u_position, u_flags, u_id_new_item, lp_new_item)
}

unsafe extern "system" fn hook_modify_menu_a(
    h_menu: HMENU,
    u_position: u32,
    u_flags: u32,
    u_id_new_item: usize,
    lp_new_item: *const u8,
) -> BOOL {
    type FnType = unsafe extern "system" fn(HMENU, u32, u32, usize, *const u8) -> BOOL;
    let orig: FnType = std::mem::transmute(ORIG_MODIFY_MENU_A);
    if let Some(_g) = HookGuard::enter() {
        if (u_flags & MF_NON_STRING_MASK) == 0 {
            let w_fn = resolve_w_fallback(
                ORIG_MODIFY_MENU_W,
                &FALLBACK_MODIFY_MENU_W,
                &USER32_W,
                b"ModifyMenuW\0",
            );
            if w_fn != 0 {
                if let Some(text) = read_ansi_z(lp_new_item) {
                    if let Some(buf) = translate_to_wide_z(&text) {
                        type FnW =
                            unsafe extern "system" fn(HMENU, u32, u32, usize, *const u16) -> BOOL;
                        let orig_w: FnW = std::mem::transmute(w_fn);
                        return orig_w(h_menu, u_position, u_flags, u_id_new_item, buf.as_ptr());
                    }
                }
            }
        }
    }
    orig(h_menu, u_position, u_flags, u_id_new_item, lp_new_item)
}

const MIIM_STRING: u32 = 0x0000_0040;
const MIIM_TYPE: u32 = 0x0000_0010;

unsafe extern "system" fn hook_insert_menu_item_w(
    h_menu: HMENU,
    item: u32,
    f_by_position: BOOL,
    lpmi: *const MENUITEMINFOW,
) -> BOOL {
    type FnType = unsafe extern "system" fn(HMENU, u32, BOOL, *const MENUITEMINFOW) -> BOOL;
    let orig: FnType = std::mem::transmute(ORIG_INSERT_MENU_ITEM_W);
    if let Some(_g) = HookGuard::enter() {
        if !lpmi.is_null() {
            let mi = *lpmi;
            let has_str = (mi.fMask & MIIM_STRING) != 0
                || ((mi.fMask & MIIM_TYPE) != 0 && (mi.fType & MF_NON_STRING_MASK) == 0);
            if has_str {
                if let Some(text) = read_wide_z(mi.dwTypeData) {
                    if let Some(mut buf) = translate_to_wide_z(&text) {
                        let mut patched = mi;
                        patched.dwTypeData = buf.as_mut_ptr();
                        patched.cch = (buf.len() - 1) as u32;
                        return orig(h_menu, item, f_by_position, &patched);
                    }
                }
            }
        }
    }
    orig(h_menu, item, f_by_position, lpmi)
}

unsafe extern "system" fn hook_set_menu_item_info_w(
    h_menu: HMENU,
    item: u32,
    f_by_position: BOOL,
    lpmi: *const MENUITEMINFOW,
) -> BOOL {
    type FnType = unsafe extern "system" fn(HMENU, u32, BOOL, *const MENUITEMINFOW) -> BOOL;
    let orig: FnType = std::mem::transmute(ORIG_SET_MENU_ITEM_INFO_W);
    if let Some(_g) = HookGuard::enter() {
        if !lpmi.is_null() {
            let mi = *lpmi;
            let has_str = (mi.fMask & MIIM_STRING) != 0
                || ((mi.fMask & MIIM_TYPE) != 0 && (mi.fType & MF_NON_STRING_MASK) == 0);
            if has_str {
                if let Some(text) = read_wide_z(mi.dwTypeData) {
                    if let Some(mut buf) = translate_to_wide_z(&text) {
                        let mut patched = mi;
                        patched.dwTypeData = buf.as_mut_ptr();
                        patched.cch = (buf.len() - 1) as u32;
                        return orig(h_menu, item, f_by_position, &patched);
                    }
                }
            }
        }
    }
    orig(h_menu, item, f_by_position, lpmi)
}

unsafe extern "system" fn hook_draw_text_w(
    hdc: HDC,
    lpch_text: *const u16,
    cch_text: i32,
    lprc: *mut RECT,
    format: u32,
) -> i32 {
    type FnType = unsafe extern "system" fn(HDC, *const u16, i32, *mut RECT, u32) -> i32;
    let orig: FnType = std::mem::transmute(ORIG_DRAW_TEXT_W);
    if let Some(_g) = HookGuard::enter() {
        if let Some(text) = read_wide_n(lpch_text, cch_text) {
            if let Some(buf) = translate_to_wide(&text) {
                return orig(hdc, buf.as_ptr(), buf.len() as i32, lprc, format);
            }
        }
    }
    orig(hdc, lpch_text, cch_text, lprc, format)
}

unsafe extern "system" fn hook_draw_text_a(
    hdc: HDC,
    lpch_text: *const u8,
    cch_text: i32,
    lprc: *mut RECT,
    format: u32,
) -> i32 {
    type FnType = unsafe extern "system" fn(HDC, *const u8, i32, *mut RECT, u32) -> i32;
    let orig: FnType = std::mem::transmute(ORIG_DRAW_TEXT_A);
    if let Some(_g) = HookGuard::enter() {
        let w_fn = resolve_w_fallback(ORIG_DRAW_TEXT_W, &FALLBACK_DRAW_TEXT_W, &USER32_W, b"DrawTextW\0");
        if w_fn != 0 {
            let text_opt = if cch_text < 0 {
                read_ansi_z(lpch_text)
            } else {
                read_ansi_n(lpch_text, cch_text)
            };
            if let Some(text) = text_opt {
                if let Some(buf) = translate_to_wide(&text) {
                    type FnW = unsafe extern "system" fn(HDC, *const u16, i32, *mut RECT, u32) -> i32;
                    let orig_w: FnW = std::mem::transmute(w_fn);
                    return orig_w(hdc, buf.as_ptr(), buf.len() as i32, lprc, format);
                }
            }
        }
    }
    orig(hdc, lpch_text, cch_text, lprc, format)
}

unsafe extern "system" fn hook_message_box_w(
    hwnd: HWND,
    lp_text: *const u16,
    lp_caption: *const u16,
    u_type: u32,
) -> i32 {
    type FnType = unsafe extern "system" fn(HWND, *const u16, *const u16, u32) -> i32;
    let orig: FnType = std::mem::transmute(ORIG_MESSAGE_BOX_W);
    if let Some(_g) = HookGuard::enter() {
        let t_buf = read_wide_z(lp_text).and_then(|s| translate_to_wide_z(&s));
        let c_buf = read_wide_z(lp_caption).and_then(|s| translate_to_wide_z(&s));
        let t_ptr = t_buf.as_ref().map_or(lp_text, |b| b.as_ptr());
        let c_ptr = c_buf.as_ref().map_or(lp_caption, |b| b.as_ptr());
        return orig(hwnd, t_ptr, c_ptr, u_type);
    }
    orig(hwnd, lp_text, lp_caption, u_type)
}

unsafe extern "system" fn hook_message_box_a(
    hwnd: HWND,
    lp_text: *const u8,
    lp_caption: *const u8,
    u_type: u32,
) -> i32 {
    type FnType = unsafe extern "system" fn(HWND, *const u8, *const u8, u32) -> i32;
    let orig: FnType = std::mem::transmute(ORIG_MESSAGE_BOX_A);
    if let Some(_g) = HookGuard::enter() {
        let w_fn = resolve_w_fallback(
            ORIG_MESSAGE_BOX_W,
            &FALLBACK_MESSAGE_BOX_W,
            &USER32_W,
            b"MessageBoxW\0",
        );
        if w_fn != 0 {
            let t_str = read_ansi_z(lp_text);
            let c_str = read_ansi_z(lp_caption);
            let t_tr = t_str.as_deref().and_then(translate_to_wide_z);
            let c_tr = c_str.as_deref().and_then(translate_to_wide_z);
            if t_tr.is_some() || c_tr.is_some() {
                type FnW = unsafe extern "system" fn(HWND, *const u16, *const u16, u32) -> i32;
                let orig_w: FnW = std::mem::transmute(w_fn);
                let t_fallback: Option<Vec<u16>> =
                    t_str.map(|s| s.encode_utf16().chain([0]).collect());
                let c_fallback: Option<Vec<u16>> =
                    c_str.map(|s| s.encode_utf16().chain([0]).collect());
                let t_ptr = t_tr
                    .as_ref()
                    .or(t_fallback.as_ref())
                    .map_or(std::ptr::null(), |b| b.as_ptr());
                let c_ptr = c_tr
                    .as_ref()
                    .or(c_fallback.as_ref())
                    .map_or(std::ptr::null(), |b| b.as_ptr());
                return orig_w(hwnd, t_ptr, c_ptr, u_type);
            }
        }
    }
    orig(hwnd, lp_text, lp_caption, u_type)
}

#[repr(C)]
#[derive(Clone, Copy)]
struct TcItemW {
    mask: u32,
    dw_state: u32,
    dw_state_mask: u32,
    psz_text: *mut u16,
    cch_text_max: i32,
    i_image: i32,
    l_param: isize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct LvColumnW {
    mask: u32,
    fmt: i32,
    cx: i32,
    psz_text: *mut u16,
    cch_text_max: i32,
    i_sub_item: i32,
    i_image: i32,
    i_order: i32,
    cx_min: i32,
    cx_default: i32,
    cx_ideal: i32,
}

const WM_SETTEXT: u32 = 0x000C;
const SB_SETTEXTW: u32 = 0x040B;
const TCM_SETITEMW: u32 = 0x133D;
const TCM_INSERTITEMW: u32 = 0x133E;
const TCIF_TEXT: u32 = 0x0001;
const LVM_SETCOLUMNW: u32 = 0x1060;
const LVM_INSERTCOLUMNW: u32 = 0x1061;
const LVCF_TEXT: u32 = 0x0004;

unsafe extern "system" fn hook_send_message_w(
    hwnd: HWND,
    msg: u32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    type FnType = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
    let orig: FnType = std::mem::transmute(ORIG_SEND_MESSAGE_W);
    if let Some(_g) = HookGuard::enter() {
        match msg {
            WM_SETTEXT | SB_SETTEXTW => {
                if let Some(text) = read_wide_z(l_param as *const u16) {
                    if let Some(buf) = translate_to_wide_z(&text) {
                        return orig(hwnd, msg, w_param, buf.as_ptr() as LPARAM);
                    }
                }
            }
            TCM_INSERTITEMW | TCM_SETITEMW => {
                let ptr = l_param as *const TcItemW;
                if (ptr as usize) >= 0x10000 {
                    let mut item = *ptr;
                    if (item.mask & TCIF_TEXT) != 0 {
                        if let Some(text) = read_wide_z(item.psz_text) {
                            if let Some(mut buf) = translate_to_wide_z(&text) {
                                item.psz_text = buf.as_mut_ptr();
                                item.cch_text_max = buf.len() as i32;
                                return orig(hwnd, msg, w_param, &item as *const TcItemW as LPARAM);
                            }
                        }
                    }
                }
            }
            LVM_INSERTCOLUMNW | LVM_SETCOLUMNW => {
                let ptr = l_param as *const LvColumnW;
                if (ptr as usize) >= 0x10000 {
                    let mut col = *ptr;
                    if (col.mask & LVCF_TEXT) != 0 {
                        if let Some(text) = read_wide_z(col.psz_text) {
                            if let Some(mut buf) = translate_to_wide_z(&text) {
                                col.psz_text = buf.as_mut_ptr();
                                col.cch_text_max = buf.len() as i32;
                                return orig(hwnd, msg, w_param, &col as *const LvColumnW as LPARAM);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    orig(hwnd, msg, w_param, l_param)
}

const SB_SETTEXTA: u32 = 0x0401;

unsafe extern "system" fn hook_send_message_a(
    hwnd: HWND,
    msg: u32,
    w_param: WPARAM,
    l_param: LPARAM,
) -> LRESULT {
    type FnType = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
    let orig: FnType = std::mem::transmute(ORIG_SEND_MESSAGE_A);
    if let Some(_g) = HookGuard::enter() {
        let target_msg = match msg {
            WM_SETTEXT => Some(WM_SETTEXT),
            SB_SETTEXTA => Some(SB_SETTEXTW),
            _ => None,
        };
        if let Some(w_msg) = target_msg {
            let w_fn = resolve_w_fallback(
                ORIG_SEND_MESSAGE_W,
                &FALLBACK_SEND_MESSAGE_W,
                &USER32_W,
                b"SendMessageW\0",
            );
            if w_fn != 0 {
                if let Some(text) = read_ansi_z(l_param as *const u8) {
                    if let Some(buf) = translate_to_wide_z(&text) {
                        type FnW = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;
                        let orig_w: FnW = std::mem::transmute(w_fn);
                        return orig_w(hwnd, w_msg, w_param, buf.as_ptr() as LPARAM);
                    }
                }
            }
        }
    }
    orig(hwnd, msg, w_param, l_param)
}

unsafe extern "system" fn hook_load_string_a(
    h_instance: HINSTANCE,
    u_id: u32,
    lp_buffer: *mut u8,
    cch_buffer_max: i32,
) -> i32 {
    type FnType = unsafe extern "system" fn(HINSTANCE, u32, *mut u8, i32) -> i32;
    let orig: FnType = std::mem::transmute(ORIG_LOAD_STRING_A);
    let len = orig(h_instance, u_id, lp_buffer, cch_buffer_max);
    if len > 0 && !lp_buffer.is_null() && cch_buffer_max > 1 {
        if let Some(_g) = HookGuard::enter() {
            if let Some(text) = read_ansi_n(lp_buffer, len) {
                if let Some(tr) = global_engine().and_then(|e| e.translate(&text)) {
                    if let Some(bytes_z) = encode_cp_acp_lossless(&tr) {
                        if bytes_z.len() <= cch_buffer_max as usize {
                            std::ptr::copy_nonoverlapping(bytes_z.as_ptr(), lp_buffer, bytes_z.len());
                            return (bytes_z.len() - 1) as i32;
                        }
                    }
                }
            }
        }
    }
    len
}

// ============================================================================
// GDI32.dll & UxTheme.dll hooks (FLTK / Tk / wxWidgets custom rendering)
// ============================================================================

const ETO_GLYPH_INDEX: u32 = 0x0010;

unsafe extern "system" fn hook_text_out_w(
    hdc: HDC,
    x: i32,
    y: i32,
    lp_string: *const u16,
    c: i32,
) -> BOOL {
    type FnType = unsafe extern "system" fn(HDC, i32, i32, *const u16, i32) -> BOOL;
    let orig: FnType = std::mem::transmute(ORIG_TEXT_OUT_W);
    if let Some(_g) = HookGuard::enter() {
        if c > 0 {
            if let Some(text) = read_wide_n(lp_string, c) {
                if let Some(buf) = translate_to_wide(&text) {
                    return orig(hdc, x, y, buf.as_ptr(), buf.len() as i32);
                }
            }
        }
    }
    orig(hdc, x, y, lp_string, c)
}

unsafe extern "system" fn hook_text_out_a(
    hdc: HDC,
    x: i32,
    y: i32,
    lp_string: *const u8,
    c: i32,
) -> BOOL {
    type FnType = unsafe extern "system" fn(HDC, i32, i32, *const u8, i32) -> BOOL;
    let orig: FnType = std::mem::transmute(ORIG_TEXT_OUT_A);
    if let Some(_g) = HookGuard::enter() {
        let w_fn = resolve_w_fallback(ORIG_TEXT_OUT_W, &FALLBACK_TEXT_OUT_W, &GDI32_W, b"TextOutW\0");
        if c > 0 && w_fn != 0 {
            if let Some(text) = read_ansi_n(lp_string, c) {
                if let Some(buf) = translate_to_wide(&text) {
                    type FnW = unsafe extern "system" fn(HDC, i32, i32, *const u16, i32) -> BOOL;
                    let orig_w: FnW = std::mem::transmute(w_fn);
                    return orig_w(hdc, x, y, buf.as_ptr(), buf.len() as i32);
                }
            }
        }
    }
    orig(hdc, x, y, lp_string, c)
}

unsafe extern "system" fn hook_ext_text_out_w(
    hdc: HDC,
    x: i32,
    y: i32,
    options: u32,
    lprect: *const RECT,
    lp_string: *const u16,
    c: u32,
    lp_dx: *const i32,
) -> BOOL {
    type FnType = unsafe extern "system" fn(
        HDC, i32, i32, u32, *const RECT, *const u16, u32, *const i32,
    ) -> BOOL;
    let orig: FnType = std::mem::transmute(ORIG_EXT_TEXT_OUT_W);
    if let Some(_g) = HookGuard::enter() {
        if c > 0 && (options & ETO_GLYPH_INDEX) == 0 {
            if let Some(text) = read_wide_n(lp_string, c as i32) {
                if let Some(buf) = translate_to_wide(&text) {
                    // Drop lp_dx when string length changed to avoid out-of-bounds spacing reads
                    let dx_ptr = if buf.len() == c as usize { lp_dx } else { std::ptr::null() };
                    return orig(hdc, x, y, options, lprect, buf.as_ptr(), buf.len() as u32, dx_ptr);
                }
            }
        }
    }
    orig(hdc, x, y, options, lprect, lp_string, c, lp_dx)
}

unsafe extern "system" fn hook_get_text_extent_point_32_w(
    hdc: HDC,
    lp_string: *const u16,
    c: i32,
    psizl: *mut SIZE,
) -> BOOL {
    type FnType = unsafe extern "system" fn(HDC, *const u16, i32, *mut SIZE) -> BOOL;
    let orig: FnType = std::mem::transmute(ORIG_GET_TEXT_EXTENT_POINT_32_W);
    if let Some(_g) = HookGuard::enter() {
        if c > 0 {
            if let Some(text) = read_wide_n(lp_string, c) {
                if let Some(buf) = translate_to_wide(&text) {
                    return orig(hdc, buf.as_ptr(), buf.len() as i32, psizl);
                }
            }
        }
    }
    orig(hdc, lp_string, c, psizl)
}

unsafe extern "system" fn hook_get_text_extent_point_32_a(
    hdc: HDC,
    lp_string: *const u8,
    c: i32,
    psizl: *mut SIZE,
) -> BOOL {
    type FnType = unsafe extern "system" fn(HDC, *const u8, i32, *mut SIZE) -> BOOL;
    let orig: FnType = std::mem::transmute(ORIG_GET_TEXT_EXTENT_POINT_32_A);
    if let Some(_g) = HookGuard::enter() {
        let w_fn = resolve_w_fallback(
            ORIG_GET_TEXT_EXTENT_POINT_32_W,
            &FALLBACK_GET_TEXT_EXTENT_POINT_32_W,
            &GDI32_W,
            b"GetTextExtentPoint32W\0",
        );
        if c > 0 && w_fn != 0 {
            if let Some(text) = read_ansi_n(lp_string, c) {
                if let Some(buf) = translate_to_wide(&text) {
                    type FnW = unsafe extern "system" fn(HDC, *const u16, i32, *mut SIZE) -> BOOL;
                    let orig_w: FnW = std::mem::transmute(w_fn);
                    return orig_w(hdc, buf.as_ptr(), buf.len() as i32, psizl);
                }
            }
        }
    }
    orig(hdc, lp_string, c, psizl)
}

unsafe extern "system" fn hook_get_text_extent_ex_point_w(
    hdc: HDC,
    lpsz_string: *const u16,
    cch_string: i32,
    n_max_extent: i32,
    lpn_fit: *mut i32,
    lpn_dx: *mut i32,
    lp_size: *mut SIZE,
) -> BOOL {
    type FnType = unsafe extern "system" fn(
        HDC, *const u16, i32, i32, *mut i32, *mut i32, *mut SIZE,
    ) -> BOOL;
    let orig: FnType = std::mem::transmute(ORIG_GET_TEXT_EXTENT_EX_POINT_W);
    if let Some(_g) = HookGuard::enter() {
        // Only substitute when caller does not expect per-char dx buffer sized to original cch_string
        if cch_string > 0 && lpn_dx.is_null() {
            if let Some(text) = read_wide_n(lpsz_string, cch_string) {
                if let Some(buf) = translate_to_wide(&text) {
                    return orig(
                        hdc, buf.as_ptr(), buf.len() as i32, n_max_extent, lpn_fit, lpn_dx, lp_size,
                    );
                }
            }
        }
    }
    orig(hdc, lpsz_string, cch_string, n_max_extent, lpn_fit, lpn_dx, lp_size)
}

unsafe extern "system" fn hook_create_font_a(
    c_height: i32,
    c_width: i32,
    c_escapement: i32,
    c_orientation: i32,
    c_weight: i32,
    b_italic: u32,
    b_underline: u32,
    b_strike_out: u32,
    i_char_set: u32,
    i_out_precision: u32,
    i_clip_precision: u32,
    i_quality: u32,
    i_pitch_and_family: u32,
    psz_face_name: *const u8,
) -> HFONT {
    type FnType = unsafe extern "system" fn(
        i32, i32, i32, i32, i32, u32, u32, u32, u32, u32, u32, u32, u32, *const u8,
    ) -> HFONT;
    let orig: FnType = std::mem::transmute(ORIG_CREATE_FONT_A);
    // Switch ANSI_CHARSET (0) to DEFAULT_CHARSET (1) so Windows GDI font-linking renders CJK cleanly
    let charset = if i_char_set == 0 { 1 } else { i_char_set };
    orig(
        c_height, c_width, c_escapement, c_orientation, c_weight,
        b_italic, b_underline, b_strike_out, charset,
        i_out_precision, i_clip_precision, i_quality, i_pitch_and_family, psz_face_name,
    )
}

unsafe extern "system" fn hook_draw_theme_text_ex(
    h_theme: *mut c_void,
    hdc: HDC,
    i_part_id: i32,
    i_state_id: i32,
    psz_text: *const u16,
    cch_text: i32,
    dw_text_flags: u32,
    p_rect: *mut RECT,
    p_options: *const c_void,
) -> i32 {
    type FnType = unsafe extern "system" fn(
        *mut c_void, HDC, i32, i32, *const u16, i32, u32, *mut RECT, *const c_void,
    ) -> i32;
    let orig: FnType = std::mem::transmute(ORIG_DRAW_THEME_TEXT_EX);
    if let Some(_g) = HookGuard::enter() {
        if let Some(text) = read_wide_n(psz_text, cch_text) {
            if let Some(buf) = translate_to_wide(&text) {
                return orig(
                    h_theme, hdc, i_part_id, i_state_id, buf.as_ptr(), buf.len() as i32,
                    dw_text_flags, p_rect, p_options,
                );
            }
        }
    }
    orig(h_theme, hdc, i_part_id, i_state_id, psz_text, cch_text, dw_text_flags, p_rect, p_options)
}
