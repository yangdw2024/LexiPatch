#![cfg(all(windows, target_arch = "x86_64"))]

use crate::dict::global_engine;
use crate::hooks::{read_ansi_z, read_wide_z, HookGuard};
use crate::iat::HookEntry;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

const VER_QT4: usize = 0;
const VER_QT5: usize = 1;
const VER_QT6: usize = 2;
const VER_COUNT: usize = 3;
const SLOT_COUNT: usize = 38;

/// Stack buffer large enough for QString value storage across Qt4 (8B), Qt5 (8B), and Qt6 (24B).
#[repr(C)]
#[derive(Clone, Copy)]
struct QStringSlot([usize; 8]);

impl QStringSlot {
    const fn zeroed() -> Self {
        Self([0; 8])
    }
}

static mut ORIG_QT_SLOTS: [[usize; SLOT_COUNT]; VER_COUNT] = [[0; SLOT_COUNT]; VER_COUNT];
static CORE_SYM_CACHE: [[AtomicUsize; 3]; VER_COUNT] = [
    [AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0)],
    [AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0)],
    [AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0)],
];

const SYM_FROM_UTF8: usize = 0;
const SYM_UTF16: usize = 1;
const SYM_DTOR: usize = 2;

const S_COREAPP_TRANSLATE: usize = 0;
const S_COREAPP_TRANSLATE_ENC: usize = 1;
const S_META_TR: usize = 2;
const S_META_TR_N: usize = 3;
const S_META_TR_UTF8: usize = 4;
const S_META_TR_UTF8_N: usize = 5;
const S_ABSBUTTON_SETTEXT: usize = 6;
const S_LABEL_SETTEXT: usize = 7;
const S_GROUPBOX_SETTITLE: usize = 8;
const S_ACTION_SETTEXT: usize = 9;
const S_MENU_SETTITLE: usize = 10;
const S_WIDGET_SETWINTITLE: usize = 11;
const S_ACTION_SETTOOLTIP: usize = 12;
const S_WIDGET_SETTOOLTIP: usize = 13;
const S_TAB_SETTEXT: usize = 14;
const S_TAB_ADD: usize = 15;
const S_TAB_ADD_ICON: usize = 16;
const S_TAB_INSERT: usize = 17;
const S_TAB_INSERT_ICON: usize = 18;
const S_PUSHBUTTON_CTOR: usize = 19;
const S_PUSHBUTTON_ICON_CTOR: usize = 20;
const S_CHECKBOX_CTOR: usize = 21;
const S_RADIOBUTTON_CTOR: usize = 22;
const S_GROUPBOX_CTOR: usize = 23;
const S_ACTION_CTOR: usize = 24;
const S_ACTION_ICON_CTOR: usize = 25;
const S_LABEL_CTOR: usize = 26;
const S_MENUBAR_ADDMENU: usize = 27;
const S_MENUBAR_ADDMENU_ICON: usize = 28;
const S_MENU_ADDMENU: usize = 29;
const S_MENU_ADDMENU_ICON: usize = 30;
const S_MENU_ADDACTION: usize = 31;
const S_MENU_ADDACTION_ICON: usize = 32;
const S_MENU_ADDACTION_SLOT: usize = 33;
const S_MENU_ADDACTION_ICON_SLOT: usize = 34;
const S_TOOLBAR_ADDACTION: usize = 35;
const S_TOOLBAR_ADDACTION_ICON: usize = 36;
const S_MAINWIN_ADDTOOLBAR: usize = 37;

struct QtLayout {
    core_dll: &'static str,
    widgets_dll: &'static str,
    action_dll: &'static str,
}

const QT_LAYOUTS: [QtLayout; 3] = [
    QtLayout {
        core_dll: "QtCore4.dll",
        widgets_dll: "QtGui4.dll",
        action_dll: "QtGui4.dll",
    },
    QtLayout {
        core_dll: "Qt5Core.dll",
        widgets_dll: "Qt5Widgets.dll",
        action_dll: "Qt5Widgets.dll",
    },
    QtLayout {
        core_dll: "Qt6Core.dll",
        widgets_dll: "Qt6Widgets.dll",
        action_dll: "Qt6Gui.dll",
    },
];

const fn wide_lit<const N: usize>(s: &[u8; N]) -> [u16; N] {
    let mut out = [0u16; N];
    let mut i = 0;
    while i < N {
        out[i] = s[i] as u16;
        i += 1;
    }
    out
}

const QT4_CORE_W: [u16; 12] = wide_lit(b"QtCore4.dll\0");
const QT5_CORE_W: [u16; 12] = wide_lit(b"Qt5Core.dll\0");
const QT6_CORE_W: [u16; 12] = wide_lit(b"Qt6Core.dll\0");

unsafe fn append_version_hooks<const V: usize>(table: &mut Vec<HookEntry>, layout: &QtLayout) {
    let entry = |dll_name: &'static str,
                 func_name: &'static str,
                 slot: usize,
                 replacement: usize| HookEntry {
        dll_name,
        func_name,
        replacement,
        original_slot: &raw mut ORIG_QT_SLOTS[V][slot],
    };

    // Core i18n APIs
    table.push(entry(
        layout.core_dll,
        "?translate@QCoreApplication@@SA?AVQString@@PEBD00H@Z",
        S_COREAPP_TRANSLATE,
        hook_qt_coreapp_translate::<V> as *const () as usize,
    ));
    if V != VER_QT6 {
        table.push(entry(
            layout.core_dll,
            "?translate@QCoreApplication@@SA?AVQString@@PEBD00W4Encoding@1@H@Z",
            S_COREAPP_TRANSLATE_ENC,
            hook_qt_coreapp_translate_enc::<V> as *const () as usize,
        ));
    }
    table.push(entry(
        layout.core_dll,
        "?tr@QMetaObject@@QEBA?AVQString@@PEBD0H@Z",
        S_META_TR_N,
        hook_qt_meta_tr_n::<V, S_META_TR_N> as *const () as usize,
    ));
    if V == VER_QT4 {
        table.push(entry(
            layout.core_dll,
            "?tr@QMetaObject@@QEBA?AVQString@@PEBD0@Z",
            S_META_TR,
            hook_qt_meta_tr::<V, S_META_TR> as *const () as usize,
        ));
        table.push(entry(
            layout.core_dll,
            "?trUtf8@QMetaObject@@QEBA?AVQString@@PEBD0@Z",
            S_META_TR_UTF8,
            hook_qt_meta_tr::<V, S_META_TR_UTF8> as *const () as usize,
        ));
        table.push(entry(
            layout.core_dll,
            "?trUtf8@QMetaObject@@QEBA?AVQString@@PEBD0H@Z",
            S_META_TR_UTF8_N,
            hook_qt_meta_tr_n::<V, S_META_TR_UTF8_N> as *const () as usize,
        ));
    }

    // Widget text / title / tooltip setters (void(this, const QString &))
    table.extend([
        entry(
            layout.widgets_dll,
            "?setText@QAbstractButton@@QEAAXAEBVQString@@@Z",
            S_ABSBUTTON_SETTEXT,
            hook_qt_setter_void::<V, S_ABSBUTTON_SETTEXT> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "?setText@QLabel@@QEAAXAEBVQString@@@Z",
            S_LABEL_SETTEXT,
            hook_qt_setter_void::<V, S_LABEL_SETTEXT> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "?setTitle@QGroupBox@@QEAAXAEBVQString@@@Z",
            S_GROUPBOX_SETTITLE,
            hook_qt_setter_void::<V, S_GROUPBOX_SETTITLE> as *const () as usize,
        ),
        entry(
            layout.action_dll,
            "?setText@QAction@@QEAAXAEBVQString@@@Z",
            S_ACTION_SETTEXT,
            hook_qt_setter_void::<V, S_ACTION_SETTEXT> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "?setTitle@QMenu@@QEAAXAEBVQString@@@Z",
            S_MENU_SETTITLE,
            hook_qt_setter_void::<V, S_MENU_SETTITLE> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "?setWindowTitle@QWidget@@QEAAXAEBVQString@@@Z",
            S_WIDGET_SETWINTITLE,
            hook_qt_setter_void::<V, S_WIDGET_SETWINTITLE> as *const () as usize,
        ),
        entry(
            layout.action_dll,
            "?setToolTip@QAction@@QEAAXAEBVQString@@@Z",
            S_ACTION_SETTOOLTIP,
            hook_qt_setter_void::<V, S_ACTION_SETTOOLTIP> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "?setToolTip@QWidget@@QEAAXAEBVQString@@@Z",
            S_WIDGET_SETTOOLTIP,
            hook_qt_setter_void::<V, S_WIDGET_SETTOOLTIP> as *const () as usize,
        ),
    ]);

    // QTabWidget tabs
    table.extend([
        entry(
            layout.widgets_dll,
            "?setTabText@QTabWidget@@QEAAXHAEBVQString@@@Z",
            S_TAB_SETTEXT,
            hook_qt_tab_settext::<V> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "?addTab@QTabWidget@@QEAAHPEAVQWidget@@AEBVQString@@@Z",
            S_TAB_ADD,
            hook_qt_tab_add::<V> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "?addTab@QTabWidget@@QEAAHPEAVQWidget@@AEBVQIcon@@AEBVQString@@@Z",
            S_TAB_ADD_ICON,
            hook_qt_tab_add_icon::<V> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "?insertTab@QTabWidget@@QEAAHHPEAVQWidget@@AEBVQString@@@Z",
            S_TAB_INSERT,
            hook_qt_tab_insert::<V> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "?insertTab@QTabWidget@@QEAAHHPEAVQWidget@@AEBVQIcon@@AEBVQString@@@Z",
            S_TAB_INSERT_ICON,
            hook_qt_tab_insert_icon::<V> as *const () as usize,
        ),
    ]);

    // Constructors
    table.extend([
        entry(
            layout.widgets_dll,
            "??0QPushButton@@QEAA@AEBVQString@@PEAVQWidget@@@Z",
            S_PUSHBUTTON_CTOR,
            hook_qt_ctor_parent::<V, S_PUSHBUTTON_CTOR> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "??0QPushButton@@QEAA@AEBVQIcon@@AEBVQString@@PEAVQWidget@@@Z",
            S_PUSHBUTTON_ICON_CTOR,
            hook_qt_ctor_icon_parent::<V, S_PUSHBUTTON_ICON_CTOR> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "??0QCheckBox@@QEAA@AEBVQString@@PEAVQWidget@@@Z",
            S_CHECKBOX_CTOR,
            hook_qt_ctor_parent::<V, S_CHECKBOX_CTOR> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "??0QRadioButton@@QEAA@AEBVQString@@PEAVQWidget@@@Z",
            S_RADIOBUTTON_CTOR,
            hook_qt_ctor_parent::<V, S_RADIOBUTTON_CTOR> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "??0QGroupBox@@QEAA@AEBVQString@@PEAVQWidget@@@Z",
            S_GROUPBOX_CTOR,
            hook_qt_ctor_parent::<V, S_GROUPBOX_CTOR> as *const () as usize,
        ),
        entry(
            layout.action_dll,
            "??0QAction@@QEAA@AEBVQString@@PEAVQObject@@@Z",
            S_ACTION_CTOR,
            hook_qt_ctor_parent::<V, S_ACTION_CTOR> as *const () as usize,
        ),
        entry(
            layout.action_dll,
            "??0QAction@@QEAA@AEBVQIcon@@AEBVQString@@PEAVQObject@@@Z",
            S_ACTION_ICON_CTOR,
            hook_qt_ctor_icon_parent::<V, S_ACTION_ICON_CTOR> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "??0QLabel@@QEAA@AEBVQString@@PEAVQWidget@@V?$QFlags@W4WindowType@Qt@@@@@Z",
            S_LABEL_CTOR,
            hook_qt_label_ctor::<V> as *const () as usize,
        ),
    ]);

    // Menus & toolbars
    table.extend([
        entry(
            layout.widgets_dll,
            "?addMenu@QMenuBar@@QEAAPEAVQMenu@@AEBVQString@@@Z",
            S_MENUBAR_ADDMENU,
            hook_qt_ret_ptr_qstr::<V, S_MENUBAR_ADDMENU> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "?addMenu@QMenuBar@@QEAAPEAVQMenu@@AEBVQIcon@@AEBVQString@@@Z",
            S_MENUBAR_ADDMENU_ICON,
            hook_qt_ret_ptr_icon_qstr::<V, S_MENUBAR_ADDMENU_ICON> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "?addMenu@QMenu@@QEAAPEAV1@AEBVQString@@@Z",
            S_MENU_ADDMENU,
            hook_qt_ret_ptr_qstr::<V, S_MENU_ADDMENU> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "?addMenu@QMenu@@QEAAPEAV1@AEBVQIcon@@AEBVQString@@@Z",
            S_MENU_ADDMENU_ICON,
            hook_qt_ret_ptr_icon_qstr::<V, S_MENU_ADDMENU_ICON> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "?addAction@QMenu@@QEAAPEAVQAction@@AEBVQString@@@Z",
            S_MENU_ADDACTION,
            hook_qt_ret_ptr_qstr::<V, S_MENU_ADDACTION> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "?addAction@QMenu@@QEAAPEAVQAction@@AEBVQIcon@@AEBVQString@@@Z",
            S_MENU_ADDACTION_ICON,
            hook_qt_ret_ptr_icon_qstr::<V, S_MENU_ADDACTION_ICON> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "?addAction@QMenu@@QEAAPEAVQAction@@AEBVQString@@PEBVQObject@@PEBDAEBVQKeySequence@@@Z",
            S_MENU_ADDACTION_SLOT,
            hook_qt_menu_addaction_slot::<V> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "?addAction@QMenu@@QEAAPEAVQAction@@AEBVQIcon@@AEBVQString@@PEBVQObject@@PEBDAEBVQKeySequence@@@Z",
            S_MENU_ADDACTION_ICON_SLOT,
            hook_qt_menu_addaction_icon_slot::<V> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "?addAction@QToolBar@@QEAAPEAVQAction@@AEBVQString@@@Z",
            S_TOOLBAR_ADDACTION,
            hook_qt_ret_ptr_qstr::<V, S_TOOLBAR_ADDACTION> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "?addAction@QToolBar@@QEAAPEAVQAction@@AEBVQIcon@@AEBVQString@@@Z",
            S_TOOLBAR_ADDACTION_ICON,
            hook_qt_ret_ptr_icon_qstr::<V, S_TOOLBAR_ADDACTION_ICON> as *const () as usize,
        ),
        entry(
            layout.widgets_dll,
            "?addToolBar@QMainWindow@@QEAAPEAVQToolBar@@AEBVQString@@@Z",
            S_MAINWIN_ADDTOOLBAR,
            hook_qt_ret_ptr_qstr::<V, S_MAINWIN_ADDTOOLBAR> as *const () as usize,
        ),
    ]);
}

pub unsafe fn append_hooks(table: &mut Vec<HookEntry>) {
    append_version_hooks::<VER_QT4>(table, &QT_LAYOUTS[VER_QT4]);
    append_version_hooks::<VER_QT5>(table, &QT_LAYOUTS[VER_QT5]);
    append_version_hooks::<VER_QT6>(table, &QT_LAYOUTS[VER_QT6]);
}

type QtUtf16Fn = unsafe extern "C" fn(this: *const QStringSlot) -> *const u16;
type QtDtorFn = unsafe extern "C" fn(this: *mut QStringSlot);
type Qt45FromUtf8Fn =
    unsafe extern "C" fn(ret: *mut QStringSlot, s: *const u8, size: i32) -> *mut QStringSlot;
type Qt6FromUtf8Fn =
    unsafe extern "C" fn(ret: *mut QStringSlot, s: *const u8, size: isize) -> *mut QStringSlot;

unsafe fn resolve_qt_core_sym<const V: usize>(sym_idx: usize) -> Option<usize> {
    let cache = &CORE_SYM_CACHE[V][sym_idx];
    let cached = cache.load(Ordering::Relaxed);
    if cached != 0 {
        return Some(cached);
    }
    let mod_w: &[u16] = match V {
        VER_QT4 => &QT4_CORE_W,
        VER_QT5 => &QT5_CORE_W,
        _ => &QT6_CORE_W,
    };
    let hmod = GetModuleHandleW(mod_w.as_ptr());
    if hmod.is_null() {
        return None;
    }
    let sym: &[u8] = match (V, sym_idx) {
        (VER_QT6, SYM_FROM_UTF8) => b"?fromUtf8@QString@@SA?AV1@PEBD_J@Z\0",
        (_, SYM_FROM_UTF8) => b"?fromUtf8@QString@@SA?AV1@PEBDH@Z\0",
        (_, SYM_UTF16) => b"?utf16@QString@@QEBAPEBGXZ\0",
        _ => b"??1QString@@QEAA@XZ\0",
    };
    let addr = GetProcAddress(hmod, sym.as_ptr())? as usize;
    cache.store(addr, Ordering::Relaxed);
    Some(addr)
}

unsafe fn qt_init_from_utf8<const V: usize>(slot: *mut QStringSlot, utf8: &str) -> bool {
    let Some(addr) = resolve_qt_core_sym::<V>(SYM_FROM_UTF8) else {
        return false;
    };
    if V == VER_QT6 {
        let f: Qt6FromUtf8Fn = std::mem::transmute(addr);
        f(slot, utf8.as_ptr(), utf8.len() as isize);
    } else {
        let f: Qt45FromUtf8Fn = std::mem::transmute(addr);
        f(slot, utf8.as_ptr(), utf8.len() as i32);
    }
    true
}

unsafe fn with_translated_qstring<const V: usize, R>(
    qstr: *const QStringSlot,
    fallback: impl FnOnce() -> R,
    apply: impl FnOnce(*const QStringSlot) -> R,
) -> R {
    if !qstr.is_null() {
        if let Some(_g) = HookGuard::enter() {
            if let (Some(utf16_addr), Some(dtor_addr)) = (
                resolve_qt_core_sym::<V>(SYM_UTF16),
                resolve_qt_core_sym::<V>(SYM_DTOR),
            ) {
                let utf16_fn: QtUtf16Fn = std::mem::transmute(utf16_addr);
                let ptr = utf16_fn(qstr);
                if let Some(text) = read_wide_z(ptr) {
                    if let Some(tr) = global_engine().and_then(|e| e.translate(&text)) {
                        let mut tmp = QStringSlot::zeroed();
                        if qt_init_from_utf8::<V>(&mut tmp, &tr) {
                            let res = apply(&tmp);
                            let dtor: QtDtorFn = std::mem::transmute(dtor_addr);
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

unsafe fn try_qt_tr_into_slot<const V: usize>(
    ret: *mut QStringSlot,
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
    qt_init_from_utf8::<V>(ret, &tr)
}

unsafe extern "C" fn hook_qt_coreapp_translate<const V: usize>(
    ret: *mut QStringSlot,
    context: *const u8,
    source_text: *const u8,
    disambiguation: *const u8,
    n: i32,
) -> *mut QStringSlot {
    type FnType = unsafe extern "C" fn(
        *mut QStringSlot,
        *const u8,
        *const u8,
        *const u8,
        i32,
    ) -> *mut QStringSlot;
    if try_qt_tr_into_slot::<V>(ret, source_text, Some(n)) {
        return ret;
    }
    let orig: FnType = std::mem::transmute(ORIG_QT_SLOTS[V][S_COREAPP_TRANSLATE]);
    orig(ret, context, source_text, disambiguation, n)
}

unsafe extern "C" fn hook_qt_coreapp_translate_enc<const V: usize>(
    ret: *mut QStringSlot,
    context: *const u8,
    source_text: *const u8,
    disambiguation: *const u8,
    encoding: i32,
    n: i32,
) -> *mut QStringSlot {
    type FnType = unsafe extern "C" fn(
        *mut QStringSlot,
        *const u8,
        *const u8,
        *const u8,
        i32,
        i32,
    ) -> *mut QStringSlot;
    if try_qt_tr_into_slot::<V>(ret, source_text, Some(n)) {
        return ret;
    }
    let orig: FnType = std::mem::transmute(ORIG_QT_SLOTS[V][S_COREAPP_TRANSLATE_ENC]);
    orig(ret, context, source_text, disambiguation, encoding, n)
}

unsafe extern "C" fn hook_qt_meta_tr<const V: usize, const S: usize>(
    this: *const c_void,
    ret: *mut QStringSlot,
    source_text: *const u8,
    disambiguation: *const u8,
) -> *mut QStringSlot {
    type FnType = unsafe extern "C" fn(
        *const c_void,
        *mut QStringSlot,
        *const u8,
        *const u8,
    ) -> *mut QStringSlot;
    if try_qt_tr_into_slot::<V>(ret, source_text, None) {
        return ret;
    }
    let orig: FnType = std::mem::transmute(ORIG_QT_SLOTS[V][S]);
    orig(this, ret, source_text, disambiguation)
}

unsafe extern "C" fn hook_qt_meta_tr_n<const V: usize, const S: usize>(
    this: *const c_void,
    ret: *mut QStringSlot,
    source_text: *const u8,
    disambiguation: *const u8,
    n: i32,
) -> *mut QStringSlot {
    type FnType = unsafe extern "C" fn(
        *const c_void,
        *mut QStringSlot,
        *const u8,
        *const u8,
        i32,
    ) -> *mut QStringSlot;
    if try_qt_tr_into_slot::<V>(ret, source_text, Some(n)) {
        return ret;
    }
    let orig: FnType = std::mem::transmute(ORIG_QT_SLOTS[V][S]);
    orig(this, ret, source_text, disambiguation, n)
}

unsafe extern "C" fn hook_qt_setter_void<const V: usize, const S: usize>(
    this: *mut c_void,
    text: *const QStringSlot,
) {
    type FnType = unsafe extern "C" fn(*mut c_void, *const QStringSlot);
    let orig: FnType = std::mem::transmute(ORIG_QT_SLOTS[V][S]);
    with_translated_qstring::<V, _>(text, || orig(this, text), |tr| orig(this, tr));
}

unsafe extern "C" fn hook_qt_ctor_parent<const V: usize, const S: usize>(
    this: *mut c_void,
    text: *const QStringSlot,
    parent: *mut c_void,
) -> *mut c_void {
    type FnType = unsafe extern "C" fn(*mut c_void, *const QStringSlot, *mut c_void) -> *mut c_void;
    let orig: FnType = std::mem::transmute(ORIG_QT_SLOTS[V][S]);
    with_translated_qstring::<V, _>(text, || orig(this, text, parent), |tr| orig(this, tr, parent))
}

unsafe extern "C" fn hook_qt_ctor_icon_parent<const V: usize, const S: usize>(
    this: *mut c_void,
    icon: *const c_void,
    text: *const QStringSlot,
    parent: *mut c_void,
) -> *mut c_void {
    type FnType = unsafe extern "C" fn(
        *mut c_void,
        *const c_void,
        *const QStringSlot,
        *mut c_void,
    ) -> *mut c_void;
    let orig: FnType = std::mem::transmute(ORIG_QT_SLOTS[V][S]);
    with_translated_qstring::<V, _>(
        text,
        || orig(this, icon, text, parent),
        |tr| orig(this, icon, tr, parent),
    )
}

unsafe extern "C" fn hook_qt_label_ctor<const V: usize>(
    this: *mut c_void,
    text: *const QStringSlot,
    parent: *mut c_void,
    flags: u32,
) -> *mut c_void {
    type FnType =
        unsafe extern "C" fn(*mut c_void, *const QStringSlot, *mut c_void, u32) -> *mut c_void;
    let orig: FnType = std::mem::transmute(ORIG_QT_SLOTS[V][S_LABEL_CTOR]);
    with_translated_qstring::<V, _>(
        text,
        || orig(this, text, parent, flags),
        |tr| orig(this, tr, parent, flags),
    )
}

unsafe extern "C" fn hook_qt_ret_ptr_qstr<const V: usize, const S: usize>(
    this: *mut c_void,
    text: *const QStringSlot,
) -> *mut c_void {
    type FnType = unsafe extern "C" fn(*mut c_void, *const QStringSlot) -> *mut c_void;
    let orig: FnType = std::mem::transmute(ORIG_QT_SLOTS[V][S]);
    with_translated_qstring::<V, _>(text, || orig(this, text), |tr| orig(this, tr))
}

unsafe extern "C" fn hook_qt_ret_ptr_icon_qstr<const V: usize, const S: usize>(
    this: *mut c_void,
    icon: *const c_void,
    text: *const QStringSlot,
) -> *mut c_void {
    type FnType =
        unsafe extern "C" fn(*mut c_void, *const c_void, *const QStringSlot) -> *mut c_void;
    let orig: FnType = std::mem::transmute(ORIG_QT_SLOTS[V][S]);
    with_translated_qstring::<V, _>(text, || orig(this, icon, text), |tr| orig(this, icon, tr))
}

unsafe extern "C" fn hook_qt_menu_addaction_slot<const V: usize>(
    this: *mut c_void,
    text: *const QStringSlot,
    receiver: *const c_void,
    member: *const u8,
    shortcut: *const c_void,
) -> *mut c_void {
    type FnType = unsafe extern "C" fn(
        *mut c_void,
        *const QStringSlot,
        *const c_void,
        *const u8,
        *const c_void,
    ) -> *mut c_void;
    let orig: FnType = std::mem::transmute(ORIG_QT_SLOTS[V][S_MENU_ADDACTION_SLOT]);
    with_translated_qstring::<V, _>(
        text,
        || orig(this, text, receiver, member, shortcut),
        |tr| orig(this, tr, receiver, member, shortcut),
    )
}

unsafe extern "C" fn hook_qt_menu_addaction_icon_slot<const V: usize>(
    this: *mut c_void,
    icon: *const c_void,
    text: *const QStringSlot,
    receiver: *const c_void,
    member: *const u8,
    shortcut: *const c_void,
) -> *mut c_void {
    type FnType = unsafe extern "C" fn(
        *mut c_void,
        *const c_void,
        *const QStringSlot,
        *const c_void,
        *const u8,
        *const c_void,
    ) -> *mut c_void;
    let orig: FnType = std::mem::transmute(ORIG_QT_SLOTS[V][S_MENU_ADDACTION_ICON_SLOT]);
    with_translated_qstring::<V, _>(
        text,
        || orig(this, icon, text, receiver, member, shortcut),
        |tr| orig(this, icon, tr, receiver, member, shortcut),
    )
}

unsafe extern "C" fn hook_qt_tab_settext<const V: usize>(
    this: *mut c_void,
    index: i32,
    text: *const QStringSlot,
) {
    type FnType = unsafe extern "C" fn(*mut c_void, i32, *const QStringSlot);
    let orig: FnType = std::mem::transmute(ORIG_QT_SLOTS[V][S_TAB_SETTEXT]);
    with_translated_qstring::<V, _>(
        text,
        || orig(this, index, text),
        |tr| orig(this, index, tr),
    );
}

unsafe extern "C" fn hook_qt_tab_add<const V: usize>(
    this: *mut c_void,
    page: *mut c_void,
    label: *const QStringSlot,
) -> i32 {
    type FnType = unsafe extern "C" fn(*mut c_void, *mut c_void, *const QStringSlot) -> i32;
    let orig: FnType = std::mem::transmute(ORIG_QT_SLOTS[V][S_TAB_ADD]);
    with_translated_qstring::<V, _>(
        label,
        || orig(this, page, label),
        |tr| orig(this, page, tr),
    )
}

unsafe extern "C" fn hook_qt_tab_add_icon<const V: usize>(
    this: *mut c_void,
    page: *mut c_void,
    icon: *const c_void,
    label: *const QStringSlot,
) -> i32 {
    type FnType =
        unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_void, *const QStringSlot) -> i32;
    let orig: FnType = std::mem::transmute(ORIG_QT_SLOTS[V][S_TAB_ADD_ICON]);
    with_translated_qstring::<V, _>(
        label,
        || orig(this, page, icon, label),
        |tr| orig(this, page, icon, tr),
    )
}

unsafe extern "C" fn hook_qt_tab_insert<const V: usize>(
    this: *mut c_void,
    index: i32,
    page: *mut c_void,
    label: *const QStringSlot,
) -> i32 {
    type FnType = unsafe extern "C" fn(*mut c_void, i32, *mut c_void, *const QStringSlot) -> i32;
    let orig: FnType = std::mem::transmute(ORIG_QT_SLOTS[V][S_TAB_INSERT]);
    with_translated_qstring::<V, _>(
        label,
        || orig(this, index, page, label),
        |tr| orig(this, index, page, tr),
    )
}

unsafe extern "C" fn hook_qt_tab_insert_icon<const V: usize>(
    this: *mut c_void,
    index: i32,
    page: *mut c_void,
    icon: *const c_void,
    label: *const QStringSlot,
) -> i32 {
    type FnType = unsafe extern "C" fn(
        *mut c_void,
        i32,
        *mut c_void,
        *const c_void,
        *const QStringSlot,
    ) -> i32;
    let orig: FnType = std::mem::transmute(ORIG_QT_SLOTS[V][S_TAB_INSERT_ICON]);
    with_translated_qstring::<V, _>(
        label,
        || orig(this, index, page, icon, label),
        |tr| orig(this, index, page, icon, tr),
    )
}
