#![cfg(windows)]

use crate::dict::global_engine;
use crate::iat::{patch_app_directory_modules, patch_main_executable, HookEntry};
use crate::proxy::get_self_module;
use std::cell::Cell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use windows_sys::Win32::Foundation::{BOOL, HINSTANCE, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{HDC, HFONT};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::UI::WindowsAndMessaging::{HMENU, MENUITEMINFOW};

thread_local! {
    static IN_HOOK: Cell<bool> = const { Cell::new(false) };
}

static PATCHED_SUB_DLLS: AtomicBool = AtomicBool::new(false);

struct HookGuard;
impl HookGuard {
    fn enter() -> Option<Self> {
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
static mut ORIG_SET_WINDOW_TEXT_W: usize = 0;
static mut ORIG_SET_WINDOW_TEXT_A: usize = 0;
static mut ORIG_APPEND_MENU_W: usize = 0;
static mut ORIG_INSERT_MENU_W: usize = 0;
static mut ORIG_INSERT_MENU_A: usize = 0;
static mut ORIG_MODIFY_MENU_W: usize = 0;
static mut ORIG_INSERT_MENU_ITEM_W: usize = 0;
static mut ORIG_SET_MENU_ITEM_INFO_W: usize = 0;
static mut ORIG_DRAW_TEXT_W: usize = 0;
static mut ORIG_MESSAGE_BOX_W: usize = 0;
static mut ORIG_MESSAGE_BOX_A: usize = 0;
static mut ORIG_SEND_MESSAGE_W: usize = 0;
static mut ORIG_TEXT_OUT_W: usize = 0;
static mut ORIG_TEXT_OUT_A: usize = 0;
static mut ORIG_EXT_TEXT_OUT_W: usize = 0;
static mut ORIG_GET_TEXT_EXTENT_POINT_32_W: usize = 0;
static mut ORIG_GET_TEXT_EXTENT_POINT_32_A: usize = 0;
static mut ORIG_GET_TEXT_EXTENT_EX_POINT_W: usize = 0;
static mut ORIG_CREATE_FONT_A: usize = 0;
static mut ORIG_DRAW_THEME_TEXT_EX: usize = 0;
static mut ORIG_QT4_COREAPP_TRANSLATE: usize = 0;
static mut ORIG_QT4_COREAPP_TRANSLATE_N: usize = 0;
static mut ORIG_QT4_META_TR: usize = 0;
static mut ORIG_QT4_META_TR_N: usize = 0;
static mut ORIG_QT4_META_TR_UTF8: usize = 0;
static mut ORIG_QT4_META_TR_UTF8_N: usize = 0;
static mut ORIG_QT4_ABSBUTTON_SETTEXT: usize = 0;
static mut ORIG_QT4_LABEL_SETTEXT: usize = 0;
static mut ORIG_QT4_GROUPBOX_SETTITLE: usize = 0;
static mut ORIG_QT4_ACTION_SETTEXT: usize = 0;
static mut ORIG_QT4_MENU_SETTITLE: usize = 0;
static mut ORIG_QT4_ACTION_SETTOOLTIP: usize = 0;
static mut ORIG_QT4_WIDGET_SETTOOLTIP: usize = 0;
static mut ORIG_QT4_TAB_SETTEXT: usize = 0;
static mut ORIG_QT4_TAB_ADD: usize = 0;
static mut ORIG_QT4_TAB_INSERT: usize = 0;
static mut ORIG_QT4_PUSHBUTTON_CTOR: usize = 0;
static mut ORIG_QT4_CHECKBOX_CTOR: usize = 0;
static mut ORIG_QT4_RADIOBUTTON_CTOR: usize = 0;
static mut ORIG_QT4_GROUPBOX_CTOR: usize = 0;
static mut ORIG_QT4_ACTION_CTOR: usize = 0;
static mut ORIG_QT4_LABEL_CTOR: usize = 0;
static mut ORIG_QT4_MENUBAR_ADDMENU: usize = 0;
static mut ORIG_QT4_MENU_ADDMENU: usize = 0;
static mut ORIG_QT4_MENU_ADDACTION: usize = 0;
static mut ORIG_QT4_TOOLBAR_ADDACTION: usize = 0;

static QT4_FROM_UTF8_PTR: AtomicUsize = AtomicUsize::new(0);
static QT4_UTF16_PTR: AtomicUsize = AtomicUsize::new(0);
static QT4_DTOR_PTR: AtomicUsize = AtomicUsize::new(0);

unsafe fn build_hook_table() -> Vec<HookEntry> {
    vec![
        HookEntry {
            dll_name: "USER32.dll",
            func_name: "CreateWindowExW",
            replacement: hook_create_window_ex_w as *const () as usize,
            original_slot: &raw mut ORIG_CREATE_WINDOW_EX_W,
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
            func_name: "AppendMenuW",
            replacement: hook_append_menu_w as *const () as usize,
            original_slot: &raw mut ORIG_APPEND_MENU_W,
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
        HookEntry {
            dll_name: "QtCore4.dll",
            func_name: "?translate@QCoreApplication@@SA?AVQString@@PEBD00W4Encoding@1@@Z",
            replacement: hook_qt4_coreapp_translate as *const () as usize,
            original_slot: &raw mut ORIG_QT4_COREAPP_TRANSLATE,
        },
        HookEntry {
            dll_name: "QtCore4.dll",
            func_name: "?translate@QCoreApplication@@SA?AVQString@@PEBD00W4Encoding@1@H@Z",
            replacement: hook_qt4_coreapp_translate_n as *const () as usize,
            original_slot: &raw mut ORIG_QT4_COREAPP_TRANSLATE_N,
        },
        HookEntry {
            dll_name: "QtCore4.dll",
            func_name: "?tr@QMetaObject@@QEBA?AVQString@@PEBD0@Z",
            replacement: hook_qt4_meta_tr as *const () as usize,
            original_slot: &raw mut ORIG_QT4_META_TR,
        },
        HookEntry {
            dll_name: "QtCore4.dll",
            func_name: "?tr@QMetaObject@@QEBA?AVQString@@PEBD0H@Z",
            replacement: hook_qt4_meta_tr_n as *const () as usize,
            original_slot: &raw mut ORIG_QT4_META_TR_N,
        },
        HookEntry {
            dll_name: "QtCore4.dll",
            func_name: "?trUtf8@QMetaObject@@QEBA?AVQString@@PEBD0@Z",
            replacement: hook_qt4_meta_tr_utf8 as *const () as usize,
            original_slot: &raw mut ORIG_QT4_META_TR_UTF8,
        },
        HookEntry {
            dll_name: "QtCore4.dll",
            func_name: "?trUtf8@QMetaObject@@QEBA?AVQString@@PEBD0H@Z",
            replacement: hook_qt4_meta_tr_utf8_n as *const () as usize,
            original_slot: &raw mut ORIG_QT4_META_TR_UTF8_N,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "?setText@QAbstractButton@@QEAAXAEBVQString@@@Z",
            replacement: hook_qt4_absbutton_settext as *const () as usize,
            original_slot: &raw mut ORIG_QT4_ABSBUTTON_SETTEXT,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "?setText@QLabel@@QEAAXAEBVQString@@@Z",
            replacement: hook_qt4_label_settext as *const () as usize,
            original_slot: &raw mut ORIG_QT4_LABEL_SETTEXT,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "?setTitle@QGroupBox@@QEAAXAEBVQString@@@Z",
            replacement: hook_qt4_groupbox_settitle as *const () as usize,
            original_slot: &raw mut ORIG_QT4_GROUPBOX_SETTITLE,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "?setText@QAction@@QEAAXAEBVQString@@@Z",
            replacement: hook_qt4_action_settext as *const () as usize,
            original_slot: &raw mut ORIG_QT4_ACTION_SETTEXT,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "?setTitle@QMenu@@QEAAXAEBVQString@@@Z",
            replacement: hook_qt4_menu_settitle as *const () as usize,
            original_slot: &raw mut ORIG_QT4_MENU_SETTITLE,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "?setToolTip@QAction@@QEAAXAEBVQString@@@Z",
            replacement: hook_qt4_action_settooltip as *const () as usize,
            original_slot: &raw mut ORIG_QT4_ACTION_SETTOOLTIP,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "?setToolTip@QWidget@@QEAAXAEBVQString@@@Z",
            replacement: hook_qt4_widget_settooltip as *const () as usize,
            original_slot: &raw mut ORIG_QT4_WIDGET_SETTOOLTIP,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "?setTabText@QTabWidget@@QEAAXHAEBVQString@@@Z",
            replacement: hook_qt4_tab_settext as *const () as usize,
            original_slot: &raw mut ORIG_QT4_TAB_SETTEXT,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "?addTab@QTabWidget@@QEAAHPEAVQWidget@@AEBVQString@@@Z",
            replacement: hook_qt4_tab_add as *const () as usize,
            original_slot: &raw mut ORIG_QT4_TAB_ADD,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "?insertTab@QTabWidget@@QEAAHHPEAVQWidget@@AEBVQString@@@Z",
            replacement: hook_qt4_tab_insert as *const () as usize,
            original_slot: &raw mut ORIG_QT4_TAB_INSERT,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "??0QPushButton@@QEAA@AEBVQString@@PEAVQWidget@@@Z",
            replacement: hook_qt4_pushbutton_ctor as *const () as usize,
            original_slot: &raw mut ORIG_QT4_PUSHBUTTON_CTOR,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "??0QCheckBox@@QEAA@AEBVQString@@PEAVQWidget@@@Z",
            replacement: hook_qt4_checkbox_ctor as *const () as usize,
            original_slot: &raw mut ORIG_QT4_CHECKBOX_CTOR,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "??0QRadioButton@@QEAA@AEBVQString@@PEAVQWidget@@@Z",
            replacement: hook_qt4_radiobutton_ctor as *const () as usize,
            original_slot: &raw mut ORIG_QT4_RADIOBUTTON_CTOR,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "??0QGroupBox@@QEAA@AEBVQString@@PEAVQWidget@@@Z",
            replacement: hook_qt4_groupbox_ctor as *const () as usize,
            original_slot: &raw mut ORIG_QT4_GROUPBOX_CTOR,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "??0QAction@@QEAA@AEBVQString@@PEAVQObject@@@Z",
            replacement: hook_qt4_action_ctor as *const () as usize,
            original_slot: &raw mut ORIG_QT4_ACTION_CTOR,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "??0QLabel@@QEAA@AEBVQString@@PEAVQWidget@@V?$QFlags@W4WindowType@Qt@@@@@Z",
            replacement: hook_qt4_label_ctor as *const () as usize,
            original_slot: &raw mut ORIG_QT4_LABEL_CTOR,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "?addMenu@QMenuBar@@QEAAPEAVQMenu@@AEBVQString@@@Z",
            replacement: hook_qt4_menubar_addmenu as *const () as usize,
            original_slot: &raw mut ORIG_QT4_MENUBAR_ADDMENU,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "?addMenu@QMenu@@QEAAPEAV1@AEBVQString@@@Z",
            replacement: hook_qt4_menu_addmenu as *const () as usize,
            original_slot: &raw mut ORIG_QT4_MENU_ADDMENU,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "?addAction@QMenu@@QEAAPEAVQAction@@AEBVQString@@@Z",
            replacement: hook_qt4_menu_addaction as *const () as usize,
            original_slot: &raw mut ORIG_QT4_MENU_ADDACTION,
        },
        HookEntry {
            dll_name: "QtGui4.dll",
            func_name: "?addAction@QToolBar@@QEAAPEAVQAction@@AEBVQString@@@Z",
            replacement: hook_qt4_toolbar_addaction as *const () as usize,
            original_slot: &raw mut ORIG_QT4_TOOLBAR_ADDACTION,
        },
    ]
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

unsafe fn read_wide_z(ptr: *const u16) -> Option<String> {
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

unsafe fn read_ansi_z(ptr: *const u8) -> Option<String> {
    if (ptr as usize) < 0x10000 {
        return None;
    }
    let slice = std::ffi::CStr::from_ptr(ptr as *const i8).to_bytes();
    if slice.is_empty() || slice.len() > 8192 {
        return None;
    }
    std::str::from_utf8(slice).ok().map(|s| s.to_string())
}

unsafe fn read_ansi_n(ptr: *const u8, n: i32) -> Option<String> {
    if (ptr as usize) < 0x10000 || n <= 0 {
        return None;
    }
    let len = (n as usize).min(8192);
    let slice = std::slice::from_raw_parts(ptr, len);
    std::str::from_utf8(slice).ok().map(|s| s.to_string())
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
        if ORIG_SET_WINDOW_TEXT_W != 0 {
            if let Some(text) = read_ansi_z(lp_string) {
                if let Some(buf) = translate_to_wide_z(&text) {
                    type FnW = unsafe extern "system" fn(HWND, *const u16) -> BOOL;
                    let orig_w: FnW = std::mem::transmute(ORIG_SET_WINDOW_TEXT_W);
                    return orig_w(hwnd, buf.as_ptr());
                }
            }
        }
    }
    orig(hwnd, lp_string)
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
        if (u_flags & MF_NON_STRING_MASK) == 0 && ORIG_INSERT_MENU_W != 0 {
            if let Some(text) = read_ansi_z(lp_new_item) {
                if let Some(buf) = translate_to_wide_z(&text) {
                    type FnW = unsafe extern "system" fn(HMENU, u32, u32, usize, *const u16) -> BOOL;
                    let orig_w: FnW = std::mem::transmute(ORIG_INSERT_MENU_W);
                    return orig_w(h_menu, u_position, u_flags, u_id_new_item, buf.as_ptr());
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
        if ORIG_MESSAGE_BOX_W != 0 {
            let t_str = if (lp_text as usize) >= 0x10000 {
                std::ffi::CStr::from_ptr(lp_text as *const i8).to_str().ok()
            } else {
                None
            };
            let c_str = if (lp_caption as usize) >= 0x10000 {
                std::ffi::CStr::from_ptr(lp_caption as *const i8).to_str().ok()
            } else {
                None
            };
            let t_tr = t_str.and_then(translate_to_wide_z);
            let c_tr = c_str.and_then(translate_to_wide_z);
            if t_tr.is_some() || c_tr.is_some() {
                type FnW = unsafe extern "system" fn(HWND, *const u16, *const u16, u32) -> i32;
                let orig_w: FnW = std::mem::transmute(ORIG_MESSAGE_BOX_W);
                let t_fallback: Option<Vec<u16>> = t_str.map(|s| s.encode_utf16().chain([0]).collect());
                let c_fallback: Option<Vec<u16>> = c_str.map(|s| s.encode_utf16().chain([0]).collect());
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
        if c > 0 && ORIG_TEXT_OUT_W != 0 {
            if let Some(text) = read_ansi_n(lp_string, c) {
                if let Some(buf) = translate_to_wide(&text) {
                    type FnW = unsafe extern "system" fn(HDC, i32, i32, *const u16, i32) -> BOOL;
                    let orig_w: FnW = std::mem::transmute(ORIG_TEXT_OUT_W);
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
        if c > 0 && ORIG_GET_TEXT_EXTENT_POINT_32_W != 0 {
            if let Some(text) = read_ansi_n(lp_string, c) {
                if let Some(buf) = translate_to_wide(&text) {
                    type FnW = unsafe extern "system" fn(HDC, *const u16, i32, *mut SIZE) -> BOOL;
                    let orig_w: FnW = std::mem::transmute(ORIG_GET_TEXT_EXTENT_POINT_32_W);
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

// ============================================================================
// QtCore4.dll hooks (Qt 4 C++ i18n APIs: translate / tr / trUtf8)
// ============================================================================

type Qt4FromUtf8Fn =
    unsafe extern "C" fn(ret: *mut *mut c_void, s: *const u8, size: i32) -> *mut *mut c_void;
type Qt4Utf16Fn = unsafe extern "C" fn(this: *const *mut c_void) -> *const u16;
type Qt4DtorFn = unsafe extern "C" fn(this: *mut *mut c_void);

unsafe fn resolve_qt4_sym(cache: &AtomicUsize, symbol: &[u8]) -> Option<usize> {
    let cached = cache.load(Ordering::Relaxed);
    if cached != 0 {
        return Some(cached);
    }
    let mod_name: [u16; 12] = [
        b'Q' as u16, b't' as u16, b'C' as u16, b'o' as u16, b'r' as u16, b'e' as u16,
        b'4' as u16, b'.' as u16, b'd' as u16, b'l' as u16, b'l' as u16, 0,
    ];
    let hmod = GetModuleHandleW(mod_name.as_ptr());
    if hmod.is_null() {
        return None;
    }
    let addr = GetProcAddress(hmod, symbol.as_ptr())? as usize;
    cache.store(addr, Ordering::Relaxed);
    Some(addr)
}

unsafe fn qt4_init_from_utf8(slot: *mut *mut c_void, utf8: &str) -> bool {
    let Some(addr) = resolve_qt4_sym(&QT4_FROM_UTF8_PTR, b"?fromUtf8@QString@@SA?AV1@PEBDH@Z\0")
    else {
        return false;
    };
    let from_utf8: Qt4FromUtf8Fn = std::mem::transmute(addr);
    from_utf8(slot, utf8.as_ptr(), utf8.len() as i32);
    true
}

unsafe fn with_translated_qt4_qstring<R>(
    qstr: *const *mut c_void,
    fallback: impl FnOnce() -> R,
    apply: impl FnOnce(*const *mut c_void) -> R,
) -> R {
    if !qstr.is_null() {
        if let Some(_g) = HookGuard::enter() {
            if let (Some(utf16_addr), Some(dtor_addr)) = (
                resolve_qt4_sym(&QT4_UTF16_PTR, b"?utf16@QString@@QEBAPEBGXZ\0"),
                resolve_qt4_sym(&QT4_DTOR_PTR, b"??1QString@@QEAA@XZ\0"),
            ) {
                let utf16_fn: Qt4Utf16Fn = std::mem::transmute(utf16_addr);
                let ptr = utf16_fn(qstr);
                if let Some(text) = read_wide_z(ptr) {
                    if let Some(tr) = global_engine().and_then(|e| e.translate(&text)) {
                        let mut tmp: *mut c_void = std::ptr::null_mut();
                        if qt4_init_from_utf8(&mut tmp, &tr) {
                            let res = apply(&tmp);
                            let dtor: Qt4DtorFn = std::mem::transmute(dtor_addr);
                            dtor(&mut tmp);
                            return res;
                        }
                    }
                }
            }
        }
    }
    fallback()
}

unsafe fn try_qt4_tr_into_slot(
    ret: *mut *mut c_void,
    source_text: *const u8,
    plural_n: Option<i32>,
) -> bool {
    if ret.is_null() {
        return false;
    }
    let Some(_g) = HookGuard::enter() else {
        return false;
    };
    let Some(text) = read_ansi_z(source_text) else {
        return false;
    };
    let Some(mut tr) = global_engine().and_then(|e| e.translate(&text)) else {
        return false;
    };
    if let Some(n) = plural_n {
        if tr.contains("%n") {
            tr = tr.replace("%n", &n.to_string());
        }
    }
    qt4_init_from_utf8(ret, &tr)
}

unsafe extern "C" fn hook_qt4_coreapp_translate(
    ret: *mut *mut c_void,
    context: *const u8,
    source_text: *const u8,
    disambiguation: *const u8,
    encoding: i32,
) -> *mut *mut c_void {
    type FnType = unsafe extern "C" fn(
        *mut *mut c_void, *const u8, *const u8, *const u8, i32,
    ) -> *mut *mut c_void;
    if try_qt4_tr_into_slot(ret, source_text, None) {
        return ret;
    }
    let orig: FnType = std::mem::transmute(ORIG_QT4_COREAPP_TRANSLATE);
    orig(ret, context, source_text, disambiguation, encoding)
}

unsafe extern "C" fn hook_qt4_coreapp_translate_n(
    ret: *mut *mut c_void,
    context: *const u8,
    source_text: *const u8,
    disambiguation: *const u8,
    encoding: i32,
    n: i32,
) -> *mut *mut c_void {
    type FnType = unsafe extern "C" fn(
        *mut *mut c_void, *const u8, *const u8, *const u8, i32, i32,
    ) -> *mut *mut c_void;
    if try_qt4_tr_into_slot(ret, source_text, Some(n)) {
        return ret;
    }
    let orig: FnType = std::mem::transmute(ORIG_QT4_COREAPP_TRANSLATE_N);
    orig(ret, context, source_text, disambiguation, encoding, n)
}

unsafe extern "C" fn hook_qt4_meta_tr(
    this: *const c_void,
    ret: *mut *mut c_void,
    source_text: *const u8,
    disambiguation: *const u8,
) -> *mut *mut c_void {
    type FnType = unsafe extern "C" fn(
        *const c_void, *mut *mut c_void, *const u8, *const u8,
    ) -> *mut *mut c_void;
    if try_qt4_tr_into_slot(ret, source_text, None) {
        return ret;
    }
    let orig: FnType = std::mem::transmute(ORIG_QT4_META_TR);
    orig(this, ret, source_text, disambiguation)
}

unsafe extern "C" fn hook_qt4_meta_tr_n(
    this: *const c_void,
    ret: *mut *mut c_void,
    source_text: *const u8,
    disambiguation: *const u8,
    n: i32,
) -> *mut *mut c_void {
    type FnType = unsafe extern "C" fn(
        *const c_void, *mut *mut c_void, *const u8, *const u8, i32,
    ) -> *mut *mut c_void;
    if try_qt4_tr_into_slot(ret, source_text, Some(n)) {
        return ret;
    }
    let orig: FnType = std::mem::transmute(ORIG_QT4_META_TR_N);
    orig(this, ret, source_text, disambiguation, n)
}

unsafe extern "C" fn hook_qt4_meta_tr_utf8(
    this: *const c_void,
    ret: *mut *mut c_void,
    source_text: *const u8,
    disambiguation: *const u8,
) -> *mut *mut c_void {
    type FnType = unsafe extern "C" fn(
        *const c_void, *mut *mut c_void, *const u8, *const u8,
    ) -> *mut *mut c_void;
    if try_qt4_tr_into_slot(ret, source_text, None) {
        return ret;
    }
    let orig: FnType = std::mem::transmute(ORIG_QT4_META_TR_UTF8);
    orig(this, ret, source_text, disambiguation)
}

unsafe extern "C" fn hook_qt4_meta_tr_utf8_n(
    this: *const c_void,
    ret: *mut *mut c_void,
    source_text: *const u8,
    disambiguation: *const u8,
    n: i32,
) -> *mut *mut c_void {
    type FnType = unsafe extern "C" fn(
        *const c_void, *mut *mut c_void, *const u8, *const u8, i32,
    ) -> *mut *mut c_void;
    if try_qt4_tr_into_slot(ret, source_text, Some(n)) {
        return ret;
    }
    let orig: FnType = std::mem::transmute(ORIG_QT4_META_TR_UTF8_N);
    orig(this, ret, source_text, disambiguation, n)
}

// QtGui4.dll widget setters / constructors (shared helpers)
unsafe fn qt4_setter_void(this: *mut c_void, text: *const *mut c_void, orig_addr: usize) {
    type FnType = unsafe extern "C" fn(*mut c_void, *const *mut c_void);
    let orig: FnType = std::mem::transmute(orig_addr);
    with_translated_qt4_qstring(text, || orig(this, text), |tr| orig(this, tr));
}

unsafe fn qt4_ctor_parent(
    this: *mut c_void,
    text: *const *mut c_void,
    parent: *mut c_void,
    orig_addr: usize,
) -> *mut c_void {
    type FnType = unsafe extern "C" fn(*mut c_void, *const *mut c_void, *mut c_void) -> *mut c_void;
    let orig: FnType = std::mem::transmute(orig_addr);
    with_translated_qt4_qstring(text, || orig(this, text, parent), |tr| orig(this, tr, parent))
}

unsafe fn qt4_ret_ptr_qstr(
    this: *mut c_void,
    text: *const *mut c_void,
    orig_addr: usize,
) -> *mut c_void {
    type FnType = unsafe extern "C" fn(*mut c_void, *const *mut c_void) -> *mut c_void;
    let orig: FnType = std::mem::transmute(orig_addr);
    with_translated_qt4_qstring(text, || orig(this, text), |tr| orig(this, tr))
}

unsafe extern "C" fn hook_qt4_absbutton_settext(this: *mut c_void, text: *const *mut c_void) {
    qt4_setter_void(this, text, ORIG_QT4_ABSBUTTON_SETTEXT);
}
unsafe extern "C" fn hook_qt4_label_settext(this: *mut c_void, text: *const *mut c_void) {
    qt4_setter_void(this, text, ORIG_QT4_LABEL_SETTEXT);
}
unsafe extern "C" fn hook_qt4_groupbox_settitle(this: *mut c_void, text: *const *mut c_void) {
    qt4_setter_void(this, text, ORIG_QT4_GROUPBOX_SETTITLE);
}
unsafe extern "C" fn hook_qt4_action_settext(this: *mut c_void, text: *const *mut c_void) {
    qt4_setter_void(this, text, ORIG_QT4_ACTION_SETTEXT);
}
unsafe extern "C" fn hook_qt4_menu_settitle(this: *mut c_void, text: *const *mut c_void) {
    qt4_setter_void(this, text, ORIG_QT4_MENU_SETTITLE);
}
unsafe extern "C" fn hook_qt4_action_settooltip(this: *mut c_void, text: *const *mut c_void) {
    qt4_setter_void(this, text, ORIG_QT4_ACTION_SETTOOLTIP);
}
unsafe extern "C" fn hook_qt4_widget_settooltip(this: *mut c_void, text: *const *mut c_void) {
    qt4_setter_void(this, text, ORIG_QT4_WIDGET_SETTOOLTIP);
}

unsafe extern "C" fn hook_qt4_tab_settext(
    this: *mut c_void,
    index: i32,
    text: *const *mut c_void,
) {
    type FnType = unsafe extern "C" fn(*mut c_void, i32, *const *mut c_void);
    let orig: FnType = std::mem::transmute(ORIG_QT4_TAB_SETTEXT);
    with_translated_qt4_qstring(
        text,
        || orig(this, index, text),
        |tr| orig(this, index, tr),
    );
}

unsafe extern "C" fn hook_qt4_tab_add(
    this: *mut c_void,
    page: *mut c_void,
    label: *const *mut c_void,
) -> i32 {
    type FnType = unsafe extern "C" fn(*mut c_void, *mut c_void, *const *mut c_void) -> i32;
    let orig: FnType = std::mem::transmute(ORIG_QT4_TAB_ADD);
    with_translated_qt4_qstring(
        label,
        || orig(this, page, label),
        |tr| orig(this, page, tr),
    )
}

unsafe extern "C" fn hook_qt4_tab_insert(
    this: *mut c_void,
    index: i32,
    page: *mut c_void,
    label: *const *mut c_void,
) -> i32 {
    type FnType = unsafe extern "C" fn(*mut c_void, i32, *mut c_void, *const *mut c_void) -> i32;
    let orig: FnType = std::mem::transmute(ORIG_QT4_TAB_INSERT);
    with_translated_qt4_qstring(
        label,
        || orig(this, index, page, label),
        |tr| orig(this, index, page, tr),
    )
}

unsafe extern "C" fn hook_qt4_pushbutton_ctor(
    this: *mut c_void,
    text: *const *mut c_void,
    parent: *mut c_void,
) -> *mut c_void {
    qt4_ctor_parent(this, text, parent, ORIG_QT4_PUSHBUTTON_CTOR)
}
unsafe extern "C" fn hook_qt4_checkbox_ctor(
    this: *mut c_void,
    text: *const *mut c_void,
    parent: *mut c_void,
) -> *mut c_void {
    qt4_ctor_parent(this, text, parent, ORIG_QT4_CHECKBOX_CTOR)
}
unsafe extern "C" fn hook_qt4_radiobutton_ctor(
    this: *mut c_void,
    text: *const *mut c_void,
    parent: *mut c_void,
) -> *mut c_void {
    qt4_ctor_parent(this, text, parent, ORIG_QT4_RADIOBUTTON_CTOR)
}
unsafe extern "C" fn hook_qt4_groupbox_ctor(
    this: *mut c_void,
    text: *const *mut c_void,
    parent: *mut c_void,
) -> *mut c_void {
    qt4_ctor_parent(this, text, parent, ORIG_QT4_GROUPBOX_CTOR)
}
unsafe extern "C" fn hook_qt4_action_ctor(
    this: *mut c_void,
    text: *const *mut c_void,
    parent: *mut c_void,
) -> *mut c_void {
    qt4_ctor_parent(this, text, parent, ORIG_QT4_ACTION_CTOR)
}

unsafe extern "C" fn hook_qt4_label_ctor(
    this: *mut c_void,
    text: *const *mut c_void,
    parent: *mut c_void,
    flags: u32,
) -> *mut c_void {
    type FnType =
        unsafe extern "C" fn(*mut c_void, *const *mut c_void, *mut c_void, u32) -> *mut c_void;
    let orig: FnType = std::mem::transmute(ORIG_QT4_LABEL_CTOR);
    with_translated_qt4_qstring(
        text,
        || orig(this, text, parent, flags),
        |tr| orig(this, tr, parent, flags),
    )
}

unsafe extern "C" fn hook_qt4_menubar_addmenu(
    this: *mut c_void,
    title: *const *mut c_void,
) -> *mut c_void {
    qt4_ret_ptr_qstr(this, title, ORIG_QT4_MENUBAR_ADDMENU)
}
unsafe extern "C" fn hook_qt4_menu_addmenu(
    this: *mut c_void,
    title: *const *mut c_void,
) -> *mut c_void {
    qt4_ret_ptr_qstr(this, title, ORIG_QT4_MENU_ADDMENU)
}
unsafe extern "C" fn hook_qt4_menu_addaction(
    this: *mut c_void,
    text: *const *mut c_void,
) -> *mut c_void {
    qt4_ret_ptr_qstr(this, text, ORIG_QT4_MENU_ADDACTION)
}
unsafe extern "C" fn hook_qt4_toolbar_addaction(
    this: *mut c_void,
    text: *const *mut c_void,
) -> *mut c_void {
    qt4_ret_ptr_qstr(this, text, ORIG_QT4_TOOLBAR_ADDACTION)
}
