use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use walkdir::WalkDir;

#[derive(Debug, Clone)]
pub struct PeHookInfo {
    pub arch: String,
    pub proxy_dll: String,
    pub imported_ui_dlls: Vec<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct PeHeaders {
    pub arch: &'static str,
    pub import_rva: u32,
    pub resource_rva: u32,
    pub has_authenticode: bool,
    pub sections: Vec<PeSection>,
}

const SUPPORTED_PROXY_DLLS: &[&str] = &["msimg32.dll", "winmm.dll", "version.dll"];

const COMMON_UI_SINGLE_WORDS: &[&str] = &[
    "File", "Edit", "View", "Objects", "Style", "Utilities", "Window", "Help", "Tools",
    "Molecule", "Graphics", "Display", "Mouse", "Extensions", "Representations", "Colors",
    "Materials", "Labels", "Render", "Quit", "Exit", "Open", "Save", "Close", "Reset",
    "Apply", "Cancel", "OK", "Yes", "No", "Delete", "Remove", "Add", "Create", "Insert",
    "Copy", "Cut", "Paste", "Undo", "Redo", "Find", "Replace", "Select", "Clear", "Refresh",
    "Update", "Import", "Export", "Print", "Properties", "Preferences", "Settings", "Options",
    "General", "Default", "Defaults", "Advanced", "Appearance", "Boundary", "Orientation",
    "Atoms", "Bonds", "Polyhedra", "Isosurfaces", "Vectors", "Planes", "Lattice", "Structure",
    "Crystal", "Phase", "Summary", "Output", "Comment", "Comments", "Perspective", "Orthographic",
    "Wireframe", "Stick", "Polyhedral", "Show", "Hide", "Visible", "Hidden", "Active", "Fixed",
    "Top", "Frame", "Frames", "Speed", "Step", "Once", "Loop", "Rock", "Color", "Material",
    "Selection", "Trajectory", "Periodic", "Lines", "Points", "Licorice", "Ribbons", "Cartoon",
    "Surface", "Volume", "Opaque", "Transparent", "Thickness", "Resolution", "Radius", "Scale",
    "Rotate", "Translate", "Zoom", "Center", "About", "Version", "License", "Manual", "Search",
    "Filter", "Sort", "Name", "Type", "Value", "Size", "Width", "Height", "Coloring", "Drawing",
    "Method", "Unicolor", "Vol", "ID",
    "Positioning", "Shapes", "Contours", "Viewpoint", "Preview", "Shininess", "Line", "Edges",
    "Symmetry", "Negative", "Positive", "Linear", "Logarithmic", "Atomic", "Ionic", "Relative",
    "Link", "None", "Auto", "Graph", "Element", "Resname", "Grayscale", "Automatically", "Off",
    "OutlineWidth", "DoF", "step", "speed", "zoom", "Ambient", "Diffuse", "Specular", "Opacity",
    "Categories", "Names", "Load", "Browse", "Background", "Projection", "Cutoff", "Lighting",
    "Sections", "Outline", "Mirror", "Clip", "Light", "Lights", "Axes", "Stage", "Stereo",
    "Quality", "Position", "Rotation", "Angle", "Distance", "Depth", "Near", "Far", "Screen",
    "Modeling", "Analysis", "Data", "Simulation", "Visualization", "Backbone", "Trace", "Tube",
    "Beads", "Residue", "ResID", "ColorID", "Chain", "Charge", "Beta", "Occupancy", "Timestep",
    "Console", "History", "Interp", "Prefs", "Average", "Align", "Category", "Custom", "Behind",
];

#[derive(Debug, Clone)]
pub(crate) struct PeSection {
    pub name: String,
    pub vaddr: u32,
    pub vsize: u32,
    pub rptr: u32,
    pub rsize: u32,
}

fn read_u16(data: &[u8], off: usize) -> Option<u16> {
    let bytes: [u8; 2] = data.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(bytes))
}

fn read_u32(data: &[u8], off: usize) -> Option<u32> {
    let bytes: [u8; 4] = data.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn read_cstr(data: &[u8], off: usize) -> Option<String> {
    let slice = data.get(off..)?;
    let end = slice.iter().position(|&b| b == 0)?;
    std::str::from_utf8(&slice[..end]).ok().map(|s| s.to_string())
}

pub(crate) fn parse_pe_headers(data: &[u8]) -> Option<PeHeaders> {
    if data.len() < 0x100 || &data[0..2] != b"MZ" {
        return None;
    }
    let e_lfanew = read_u32(data, 0x3C)? as usize;
    if data.get(e_lfanew..e_lfanew + 4)? != b"PE\0\0" {
        return None;
    }
    let num_sec = read_u16(data, e_lfanew + 6)? as usize;
    let opt_size = read_u16(data, e_lfanew + 20)? as usize;
    let opt_off = e_lfanew + 24;
    let magic = read_u16(data, opt_off)?;
    let (arch, dir_base, num_rva_off) = match magic {
        0x020B => ("x64", opt_off + 112, opt_off + 108),
        0x010B => ("x86", opt_off + 96, opt_off + 92),
        _ => return None,
    };
    let num_dirs = read_u32(data, num_rva_off).unwrap_or(0);
    let import_rva = if num_dirs > 1 {
        read_u32(data, dir_base + 8)?
    } else {
        0
    };
    let resource_rva = if num_dirs > 2 {
        read_u32(data, dir_base + 16)?
    } else {
        0
    };
    let has_authenticode = if num_dirs > 4 {
        let sec_rva = read_u32(data, dir_base + 32).unwrap_or(0);
        let sec_sz = read_u32(data, dir_base + 36).unwrap_or(0);
        sec_rva != 0 && sec_sz != 0
    } else {
        false
    };
    let sec_off = opt_off + opt_size;
    let mut sections = Vec::with_capacity(num_sec);
    for i in 0..num_sec {
        let off = sec_off + i * 40;
        let name_bytes = data.get(off..off + 8)?;
        let name_end = name_bytes.iter().position(|&b| b == 0).unwrap_or(8);
        let name = String::from_utf8_lossy(&name_bytes[..name_end]).to_string();
        let vsize = read_u32(data, off + 8)?;
        let vaddr = read_u32(data, off + 12)?;
        let rsize = read_u32(data, off + 16)?;
        let rptr = read_u32(data, off + 20)?;
        sections.push(PeSection {
            name,
            vaddr,
            vsize,
            rptr,
            rsize,
        });
    }
    Some(PeHeaders {
        arch,
        import_rva,
        resource_rva,
        has_authenticode,
        sections,
    })
}

pub(crate) fn rva_to_off(rva: u32, sections: &[PeSection]) -> Option<usize> {
    for s in sections {
        let span = s.vsize.max(s.rsize);
        if rva >= s.vaddr && rva < s.vaddr.saturating_add(span) {
            return Some((s.rptr + (rva - s.vaddr)) as usize);
        }
    }
    None
}

/// Inspects a Windows x86/x64 PE executable's Import Directory to determine whether
/// LexiPatch's non-destructive runtime proxy hook can localize it.
///
/// For modular C++/Qt applications whose launcher `.exe` delegates UI & audio/multimedia
/// calls to a sibling DLL (e.g. `gview.exe` -> `QtGui4.dll` -> `WINMM.dll`), this falls back
/// to scanning same-architecture sibling `.dll` files in the same directory.
pub fn detect_pe_hook_target(exe_path: &Path) -> Option<PeHookInfo> {
    let data = fs::read(exe_path).ok()?;
    let exe_headers = parse_pe_headers(&data)?;
    if let Some(direct) = detect_pe_hook_from_bytes(&data) {
        return Some(direct);
    }

    let parent = exe_path.parent()?;
    let mut sibling_dlls: Vec<std::path::PathBuf> = fs::read_dir(parent)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("dll"))
        })
        .collect();
    sibling_dlls.sort();

    // Prioritize primary Qt runtime DLLs before alphabetical fallback (apps with 100+ DLLs
    // such as Avogadro2 ship many CRT/API-set stubs alongside Qt5Core/Qt6Core).
    let priority_names = [
        "QtCore4.dll",
        "QtGui4.dll",
        "Qt5Core.dll",
        "Qt5Widgets.dll",
        "Qt6Core.dll",
        "Qt6Widgets.dll",
    ];
    for pname in priority_names {
        let cand = parent.join(pname);
        if cand.is_file() {
            if let Ok(dll_bytes) = fs::read(&cand) {
                if let Some(info) = detect_pe_hook_from_bytes(&dll_bytes) {
                    if info.arch == exe_headers.arch {
                        return Some(info);
                    }
                }
            }
        }
    }

    for dll_path in sibling_dlls
        .into_iter()
        .filter(|p| {
            p.file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| !n.to_ascii_lowercase().starts_with("api-ms-"))
        })
        .take(64)
    {
        let Some(name) = dll_path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if SUPPORTED_PROXY_DLLS
            .iter()
            .any(|p| p.eq_ignore_ascii_case(name))
        {
            continue;
        }
        if let Ok(dll_bytes) = fs::read(&dll_path) {
            if let Some(info) = detect_pe_hook_from_bytes(&dll_bytes) {
                if info.arch == exe_headers.arch {
                    return Some(info);
                }
            }
        }
    }
    None
}

pub fn detect_pe_hook_from_bytes(data: &[u8]) -> Option<PeHookInfo> {
    let headers = parse_pe_headers(data)?;
    let imported_dlls = read_pe_imported_dlls(data);
    if imported_dlls.is_empty() {
        return None;
    }

    let imported_ui_dlls: Vec<String> = imported_dlls
        .iter()
        .filter(|d| {
            let l = d.to_ascii_lowercase();
            l == "user32.dll" || l == "gdi32.dll" || l == "uxtheme.dll"
        })
        .cloned()
        .collect();

    if imported_ui_dlls.is_empty() {
        return None;
    }

    let proxy_dll = SUPPORTED_PROXY_DLLS.iter().find_map(|candidate| {
        imported_dlls
            .iter()
            .find(|d| d.eq_ignore_ascii_case(candidate))
            .map(|_| (*candidate).to_string())
    })?;

    Some(PeHookInfo {
        arch: headers.arch.to_string(),
        proxy_dll,
        imported_ui_dlls,
    })
}

/// Extracts candidate human-readable UI strings from a PE `.rdata` section,
/// merged with any `lexipatch_captured.json` recorded during live runtime capture.
pub fn extract_pe_ui_strings(exe_path: &Path) -> Result<Vec<String>, String> {
    let data = fs::read(exe_path).map_err(|e| format!("读取 PE 文件失败: {}", e))?;
    let mut set = BTreeSet::new();

    // 1. Merge runtime-captured strings if present next to the executable
    if let Some(parent) = exe_path.parent() {
        let cap_path = parent.join("lexipatch_captured.json");
        if let Ok(raw) = fs::read_to_string(&cap_path) {
            if let Ok(items) = serde_json::from_str::<Vec<String>>(&raw) {
                for s in items {
                    let t = s.trim();
                    if !t.is_empty() && t.len() <= 200 {
                        set.insert(t.to_string());
                    }
                }
            }
        }
    }

    // 2. Static extraction from .rdata / _RDATA / .rodata / .data
    extract_pe_bytes_ui_strings(&data, &mut set);

    // 3. Extract UI strings from non-runtime app-owned sibling DLLs (e.g. AvogadroQtPlugins.dll)
    if let Some(parent) = exe_path.parent() {
        extract_sibling_app_dll_strings(&data, parent, &mut set);
        // 4. Extract UI strings from sibling Tcl/Tk scripts (e.g. VMD plugins & Extensions menus)
        extract_tcl_dir_ui_strings(parent, &mut set);
    }

    Ok(set.into_iter().collect())
}

fn extract_pe_bytes_ui_strings(data: &[u8], set: &mut BTreeSet<String>) {
    if let Some(headers) = parse_pe_headers(data) {
        for sec in &headers.sections {
            let is_str_sec = matches!(sec.name.as_str(), ".rdata" | "_RDATA" | ".rodata" | ".data");
            if is_str_sec && sec.rsize <= 16 * 1024 * 1024 {
                let start = sec.rptr as usize;
                let end = start.saturating_add(sec.rsize as usize).min(data.len());
                if start < end {
                    let slice = &data[start..end];
                    extract_ascii_ui_strings(slice, set);
                    extract_utf16le_ui_strings(slice, set);
                }
            }
        }
    }
}

fn is_thirdparty_runtime_dll(lower_name: &str) -> bool {
    SUPPORTED_PROXY_DLLS.contains(&lower_name)
        || lower_name.starts_with("qt5")
        || lower_name.starts_with("qt6")
        || matches!(
            lower_name,
            "qtcore4.dll"
                | "qtgui4.dll"
                | "qtxml4.dll"
                | "qtsvg4.dll"
                | "qtnetwork4.dll"
                | "qtopengl4.dll"
                | "qtsql4.dll"
                | "qt3support4.dll"
                | "qtxmlpatterns4.dll"
                | "opengl32sw.dll"
                | "d3dcompiler_47.dll"
                | "dxcompiler.dll"
                | "dxil.dll"
                | "libegl.dll"
                | "libglesv2.dll"
        )
        || lower_name.starts_with("api-ms-")
        || lower_name.starts_with("vcruntime")
        || lower_name.starts_with("msvcp")
        || lower_name.starts_with("msvcr")
        || lower_name.starts_with("ucrt")
        || lower_name.starts_with("icu")
        || lower_name.starts_with("libstdc++")
        || lower_name.starts_with("libgcc")
}

fn read_pe_imported_dlls(data: &[u8]) -> Vec<String> {
    let Some(headers) = parse_pe_headers(data) else {
        return Vec::new();
    };
    if headers.import_rva == 0 {
        return Vec::new();
    }
    let Some(mut off) = rva_to_off(headers.import_rva, &headers.sections) else {
        return Vec::new();
    };
    let mut imported = Vec::new();
    for _ in 0..512 {
        let Some(ilt_rva) = read_u32(data, off) else {
            break;
        };
        let Some(name_rva) = read_u32(data, off + 12) else {
            break;
        };
        if ilt_rva == 0 && name_rva == 0 {
            break;
        }
        if let Some(name_off) = rva_to_off(name_rva, &headers.sections) {
            if let Some(dll) = read_cstr(data, name_off) {
                imported.push(dll);
            }
        }
        off += 20;
    }
    imported
}

fn extract_sibling_app_dll_strings(exe_data: &[u8], parent: &Path, out: &mut BTreeSet<String>) {
    let exe_imports = read_pe_imported_dlls(exe_data);
    let mut scanned = 0usize;
    for dll in exe_imports {
        let lower = dll.to_ascii_lowercase();
        if is_thirdparty_runtime_dll(&lower) {
            continue;
        }
        let sibling_path = parent.join(&dll);
        if !sibling_path.is_file() {
            continue;
        }
        if let Ok(meta) = fs::metadata(&sibling_path) {
            if meta.len() > 24 * 1024 * 1024 {
                continue;
            }
        }
        if let Ok(bytes) = fs::read(&sibling_path) {
            let sub_imps = read_pe_imported_dlls(&bytes);
            let touches_ui = sub_imps.iter().any(|d| {
                let dl = d.to_ascii_lowercase();
                dl == "user32.dll"
                    || dl == "qtgui4.dll"
                    || dl == "qt5widgets.dll"
                    || dl == "qt6widgets.dll"
                    || dl == "qt6gui.dll"
            });
            if touches_ui {
                extract_pe_bytes_ui_strings(&bytes, out);
                scanned += 1;
                if scanned >= 16 {
                    break;
                }
            }
        }
    }
}

fn extract_tcl_dir_ui_strings(root: &Path, out: &mut BTreeSet<String>) {
    let mut visited_files = 0usize;
    let walker = WalkDir::new(root)
        .max_depth(7)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() > 0 && e.file_type().is_dir() {
                if let Some(name) = e.file_name().to_str() {
                    return !name.eq_ignore_ascii_case(".transcore_backup");
                }
            }
            true
        });

    for entry in walker.flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let is_tcl = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("tcl"));
        if !is_tcl {
            continue;
        }
        if let Ok(meta) = entry.metadata() {
            if meta.len() > 512 * 1024 {
                continue;
            }
        }
        visited_files += 1;
        if visited_files > 800 {
            break;
        }
        if let Ok(content) = fs::read_to_string(path) {
            extract_tcl_content_ui_strings(&content, out);
        }
    }
}

pub fn extract_tcl_content_ui_strings(content: &str, out: &mut BTreeSet<String>) {
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        // vmd_install_extension <pkg> <cb> "Category/Plugin Name"
        if let Some(idx) = trimmed.find("vmd_install_extension") {
            let rest = &trimmed[idx + "vmd_install_extension".len()..];
            if let Some(quoted) = extract_first_quoted(rest) {
                for seg in quoted.split('/') {
                    let s = seg.trim();
                    if is_clean_tcl_ui_string(s) {
                        out.insert(s.to_string());
                    }
                }
            }
        }
        // Tcl/Tk UI flags: -text "...", -label "...", -title "..."
        for flag in ["-text \"", "-label \"", "-title \""] {
            let mut search_from = 0usize;
            while let Some(pos) = trimmed[search_from..].find(flag) {
                let start = search_from + pos + flag.len();
                if let Some(end_rel) = find_unescaped_quote(&trimmed[start..]) {
                    let val = trimmed[start..start + end_rel].trim();
                    if is_clean_tcl_ui_string(val) {
                        out.insert(val.to_string());
                    }
                    search_from = start + end_rel + 1;
                } else {
                    break;
                }
            }
        }
        // wm title $w "..."
        if let Some(idx) = trimmed.find("wm title ") {
            if let Some(quoted) = extract_first_quoted(&trimmed[idx + "wm title ".len()..]) {
                let s = quoted.trim();
                if is_clean_tcl_ui_string(s) {
                    out.insert(s.to_string());
                }
            }
        }
    }
}

fn extract_first_quoted(s: &str) -> Option<&str> {
    let q1 = s.find('"')?;
    let rest = &s[q1 + 1..];
    let q2 = find_unescaped_quote(rest)?;
    Some(&rest[..q2])
}

fn find_unescaped_quote(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'"' {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn is_clean_tcl_ui_string(s: &str) -> bool {
    if s.len() < 2 || s.len() > 96 {
        return false;
    }
    if !s.bytes().any(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    if s.bytes()
        .any(|b| matches!(b, b'$' | b'[' | b']' | b'{' | b'}' | b'\\' | b';'))
    {
        return false;
    }
    let lower = s.to_ascii_lowercase();
    !(lower.contains("::") || lower.contains(".tcl") || lower.contains("http://") || lower.contains("https://"))
}

fn extract_ascii_ui_strings(slice: &[u8], out: &mut BTreeSet<String>) {
    let mut i = 0usize;
    let n = slice.len();
    while i < n {
        if is_printable_ascii(slice[i]) {
            let start = i;
            while i < n && (is_printable_ascii(slice[i]) || slice[i] == b'\t') {
                i += 1;
            }
            if i < n && slice[i] == 0 {
                let len = i - start;
                if (2..=96).contains(&len) {
                    if let Ok(s) = std::str::from_utf8(&slice[start..i]) {
                        if is_likely_ui_string(s) {
                            out.insert(s.to_string());
                        }
                    }
                }
            }
        }
        i += 1;
    }
}

fn extract_utf16le_ui_strings(slice: &[u8], out: &mut BTreeSet<String>) {
    let mut i = 0usize;
    let n = slice.len();
    let mut buf: Vec<u16> = Vec::with_capacity(96);
    while i + 1 < n {
        let ch = u16::from_le_bytes([slice[i], slice[i + 1]]);
        if (0x20..=0x7E).contains(&ch) || ch == 0x0009 {
            buf.clear();
            while i + 1 < n {
                let c = u16::from_le_bytes([slice[i], slice[i + 1]]);
                if (0x20..=0x7E).contains(&c) || c == 0x0009 {
                    if buf.len() < 96 {
                        buf.push(c);
                    } else {
                        buf.clear();
                        break;
                    }
                    i += 2;
                } else {
                    if c == 0 && buf.len() >= 2 {
                        let s = String::from_utf16_lossy(&buf);
                        if is_likely_ui_string(&s) {
                            out.insert(s);
                        }
                    }
                    break;
                }
            }
        }
        i += 2;
    }
}

fn is_printable_ascii(b: u8) -> bool {
    (0x20..=0x7E).contains(&b)
}

pub fn is_likely_ui_string(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.len() < 2 || trimmed.len() > 96 {
        return false;
    }
    if !trimmed.bytes().any(|b| b.is_ascii_alphabetic()) {
        return false;
    }
    // Reject obvious non-UI technical strings
    let lower = trimmed.to_ascii_lowercase();
    for bad in [
        ".?av", ".?au", "std::", "http://", "https://", "://", "\\", ".dll", ".exe", ".cpp",
        ".cxx", ".hpp", ".obj", ".pdb", ".lib", ".png", ".jpg", ".svg", ".ttf", ".otf", ".glsl",
        "opengl", "gl_", "wgl", "cuda", "nvml", "ospray", "embree", "msvc", "ucrt", "api-ms-",
        "kernel32", "user32", "gdi32", "ntdll", "comctl", "shell32", "ole32", "advapi",
        "wxmsw", "fltk", "tcl_", "tk_", "error:", "warning:", "fatal:", "assert", "0x", "@@",
        "__cdecl", "__stdcall", "nullptr", "malloc", "printf", "scanf", "stderr", "stdout",
    ] {
        if lower.contains(bad) {
            return false;
        }
    }
    // Reject strings containing code-like punctuation
    if trimmed.bytes().any(|b| matches!(b, b'{' | b'}' | b'<' | b'>' | b';' | b'=' | b'|' | b'^' | b'`' | b'~' | b'$' | b'#' | b'@' | b'[' | b']')) {
        return false;
    }
    // Reject format specifiers like %s, %d, %f
    if trimmed.contains('%') {
        return false;
    }
    // Reject snake_case / double-underscore technical identifiers
    if trimmed.contains('_') {
        return false;
    }

    // Strip leading & mnemonic and optional \tShortcut for classification
    let main_part = trimmed.split('\t').next().unwrap_or(trimmed);
    let clean = main_part.replace('&', "");
    let clean_stem = clean
        .trim_end_matches("...")
        .trim_end_matches(':')
        .trim();

    if clean_stem.is_empty() {
        return false;
    }

    // 1. Menu item with mnemonic or shortcut or ellipsis: "&File", "&Open...\tCtrl+O", "Properties..."
    let has_mnemonic = main_part.starts_with('&') && main_part.len() >= 3;
    let has_shortcut = trimmed.contains('\t');
    let has_ellipsis = main_part.ends_with("...");
    let has_colon = main_part.ends_with(':') && clean_stem.len() >= 3;

    if (has_mnemonic || has_shortcut || has_ellipsis || has_colon)
        && clean_stem.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && clean_stem.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '/' | '(' | ')' | '+' | '.' | ',' | '%' | '~'))
    {
        return true;
    }

    // 2. Multi-word English UI phrase starting with Capital letter (up to 16 words)
    if clean_stem.contains(' ') {
        let words: Vec<&str> = clean_stem.split_whitespace().collect();
        if words.len() >= 2
            && words.len() <= 16
            && words[0].chars().next().is_some_and(|c| c.is_ascii_uppercase())
            && words.iter().all(|w| {
                !w.is_empty()
                    && w.len() <= 24
                    && w.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '/' | '(' | ')' | '.' | ',' | '\'' | '+' | ':' | '~' | '%'))
            })
        {
            // Reject ALL CAPS phrases (constants/headers)
            let alpha_count = clean_stem.chars().filter(|c| c.is_ascii_alphabetic()).count();
            let lower_count = clean_stem.chars().filter(|c| c.is_ascii_lowercase()).count();
            if alpha_count >= 4 && lower_count >= 2 {
                return true;
            }
        }
    }

    // 3. Hyphenated UI labels (e.g. "Ball-and-stick", "Space-filling", "Auto-scale")
    if clean_stem.contains('-') && !clean_stem.contains(' ') {
        let parts: Vec<&str> = clean_stem.split('-').collect();
        if parts.len() >= 2
            && parts.len() <= 4
            && parts[0].chars().next().is_some_and(|c| c.is_ascii_uppercase())
            && parts
                .iter()
                .all(|p| p.len() >= 2 && p.chars().all(|c| c.is_ascii_alphabetic()))
        {
            let lower_count = clean_stem.chars().filter(|c| c.is_ascii_lowercase()).count();
            if lower_count >= 2 {
                return true;
            }
        }
    }

    // 4. CamelCase UI labels (e.g. "NewCartoon", "BlownGlass", "BrushedMetal", "OutlineWidth")
    if (4..=28).contains(&clean_stem.len())
        && !clean_stem.contains(' ')
        && clean_stem.chars().all(|c| c.is_ascii_alphanumeric())
        && clean_stem.chars().next().is_some_and(|c| c.is_ascii_uppercase())
    {
        let upper = clean_stem.chars().filter(|c| c.is_ascii_uppercase()).count();
        let lower = clean_stem.chars().filter(|c| c.is_ascii_lowercase()).count();
        let bad_prefix = ["Wx", "Fl", "Gl", "Wgl", "Tcl", "Tk", "Win32", "Create", "Destroy", "Register", "Dispatch", "Get", "Set"]
            .iter()
            .any(|p| clean_stem.starts_with(p));
        if upper >= 2 && lower >= 2 && !bad_prefix {
            return true;
        }
    }

    // 5. Curated common single-word UI labels
    COMMON_UI_SINGLE_WORDS.contains(&clean_stem)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_string_filter_keeps_menus_and_rejects_code_noise() {
        assert!(is_likely_ui_string("&File"));
        assert!(is_likely_ui_string("&Open...\tCtrl+O"));
        assert!(is_likely_ui_string("Properties..."));
        assert!(is_likely_ui_string("Graphical Representations"));
        assert!(is_likely_ui_string("Apply Changes Automatically"));
        assert!(is_likely_ui_string("Ball-and-stick"));
        assert!(is_likely_ui_string("Molecule"));
        assert!(is_likely_ui_string("NewCartoon"));
        assert!(is_likely_ui_string("BlownGlass"));
        assert!(is_likely_ui_string("Modeling"));

        assert!(!is_likely_ui_string(".?AVwxWindow@@"));
        assert!(!is_likely_ui_string("USER32.dll"));
        assert!(!is_likely_ui_string("GL_TEXTURE_2D"));
        assert!(!is_likely_ui_string("some_internal_func"));
        assert!(!is_likely_ui_string("https://example.com"));
        assert!(!is_likely_ui_string("C:\\Windows\\System32"));
    }

    #[test]
    fn tcl_extractor_reads_vmd_extensions_and_tk_labels() {
        let script = r#"
vmd_install_extension rmsdtt rmsdtt_tk_cb "Analysis/RMSD Trajectory Tool"
button $w.ok -text "Calculate RMSD"
$m add command -label "Clear Console"
wm title $w "VMD Preferences"
label $w.dyn -text "$dynamic_var"
"#;
        let mut set = BTreeSet::new();
        extract_tcl_content_ui_strings(script, &mut set);
        assert!(set.contains("Analysis"));
        assert!(set.contains("RMSD Trajectory Tool"));
        assert!(set.contains("Calculate RMSD"));
        assert!(set.contains("Clear Console"));
        assert!(set.contains("VMD Preferences"));
        assert!(!set.contains("$dynamic_var"));
    }

    fn make_minimal_pe(magic: u16, imported_dlls: &[&str]) -> Vec<u8> {
        let mut buf = vec![0u8; 0x1000];
        buf[0..2].copy_from_slice(b"MZ");
        buf[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        buf[0x80..0x84].copy_from_slice(b"PE\0\0");
        // COFF: 1 section, OptionalHeader size = 0xF0
        buf[0x86..0x88].copy_from_slice(&1u16.to_le_bytes());
        buf[0x94..0x96].copy_from_slice(&0xF0u16.to_le_bytes());
        let opt = 0x98usize;
        buf[opt..opt + 2].copy_from_slice(&magic.to_le_bytes());
        // Import directory at RVA 0x400 (file offset 0x400 in identity-mapped section)
        let imp_rva = 0x400u32;
        if magic == 0x010B {
            buf[opt + 92..opt + 96].copy_from_slice(&16u32.to_le_bytes());
            buf[opt + 104..opt + 108].copy_from_slice(&imp_rva.to_le_bytes());
        } else {
            buf[opt + 108..opt + 112].copy_from_slice(&16u32.to_le_bytes());
            buf[opt + 120..opt + 124].copy_from_slice(&imp_rva.to_le_bytes());
        }
        // 1 section at opt + 0xF0 covering 0x200..0x1000
        let sec = opt + 0xF0;
        buf[sec..sec + 6].copy_from_slice(b".rdata");
        buf[sec + 8..sec + 12].copy_from_slice(&0xE00u32.to_le_bytes()); // vsize
        buf[sec + 12..sec + 16].copy_from_slice(&0x200u32.to_le_bytes()); // vaddr
        buf[sec + 16..sec + 20].copy_from_slice(&0xE00u32.to_le_bytes()); // rsize
        buf[sec + 20..sec + 24].copy_from_slice(&0x200u32.to_le_bytes()); // rptr

        let mut str_cursor = 0x600usize;
        for (idx, dll) in imported_dlls.iter().enumerate() {
            let desc = imp_rva as usize + idx * 20;
            buf[desc..desc + 4].copy_from_slice(&0x500u32.to_le_bytes()); // ilt_rva
            buf[desc + 12..desc + 16].copy_from_slice(&(str_cursor as u32).to_le_bytes());
            let bytes = dll.as_bytes();
            buf[str_cursor..str_cursor + bytes.len()].copy_from_slice(bytes);
            buf[str_cursor + bytes.len()] = 0;
            str_cursor += bytes.len() + 1;
        }
        buf
    }

    #[test]
    fn pe_hook_detector_handles_direct_x86_and_sibling_dlls() {
        let dir = std::env::temp_dir().join(format!("lexipatch_pe_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);

        // 1. Unknown optional magic is rejected
        let bad_path = dir.join("bad_magic.exe");
        fs::write(&bad_path, make_minimal_pe(0x9999, &["USER32.dll", "WINMM.dll"])).unwrap();
        assert!(detect_pe_hook_target(&bad_path).is_none());

        // 2. x86 PE32 (0x010B) detects x86 + VERSION.dll
        let x86_path = dir.join("legacy_x86.exe");
        fs::write(&x86_path, make_minimal_pe(0x010B, &["USER32.dll", "VERSION.dll"])).unwrap();
        let x86_info = detect_pe_hook_target(&x86_path).expect("should detect x86 version.dll");
        assert_eq!(x86_info.arch, "x86");
        assert_eq!(x86_info.proxy_dll, "version.dll");

        // 3. Modular x64 exe without direct proxy falls back to same-arch sibling QtGui4.dll
        let exe_path = dir.join("modular.exe");
        let qt_path = dir.join("QtGui4.dll");
        fs::write(&exe_path, make_minimal_pe(0x020B, &["QtGui4.dll", "QtCore4.dll"])).unwrap();
        fs::write(&qt_path, make_minimal_pe(0x020B, &["USER32.dll", "WINMM.dll"])).unwrap();
        let detected = detect_pe_hook_target(&exe_path).expect("should detect sibling DLL proxy");
        assert_eq!(detected.arch, "x64");
        assert_eq!(detected.proxy_dll, "winmm.dll");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn extracts_ui_strings_from_sibling_app_dll_and_prioritizes_qt6_runtime() {
        let dir = std::env::temp_dir().join(format!("lexipatch_qt6_sib_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);

        // Thin exe importing MyAppPlugins.dll + Qt6Core.dll (even past 64 api-ms- stubs)
        for i in 0..70 {
            let stub = dir.join(format!("api-ms-win-crt-dummy-{i:02}.dll"));
            fs::write(&stub, make_minimal_pe(0x020B, &["USER32.dll", "MSIMG32.dll"])).unwrap();
        }
        let exe = dir.join("thin_app.exe");
        fs::write(&exe, make_minimal_pe(0x020B, &["MyAppPlugins.dll", "Qt6Core.dll"])).unwrap();

        let qt6 = dir.join("Qt6Core.dll");
        fs::write(&qt6, make_minimal_pe(0x020B, &["USER32.dll", "VERSION.dll"])).unwrap();

        let mut plugin_pe = make_minimal_pe(0x020B, &["Qt6Widgets.dll"]);
        let marker = b"Extension Preferences\0";
        plugin_pe[0x800..0x800 + marker.len()].copy_from_slice(marker);
        fs::write(dir.join("MyAppPlugins.dll"), &plugin_pe).unwrap();

        let info = detect_pe_hook_target(&exe).expect("must prioritize Qt6Core.dll past api-ms stubs");
        assert_eq!(info.proxy_dll, "version.dll");

        let strings = extract_pe_ui_strings(&exe).unwrap();
        assert!(
            strings.iter().any(|s| s == "Extension Preferences"),
            "must extract UI strings from app-owned sibling MyAppPlugins.dll"
        );
        assert!(
            !strings.iter().any(|s| s == "Qt6Widgets.dll"),
            "must not accidentally treat DLL import names as UI strings"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
