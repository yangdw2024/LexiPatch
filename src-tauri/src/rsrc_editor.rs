use crate::pe_scanner::{parse_pe_headers, rva_to_off, PeHeaders};
use crate::scanner::sha256_hex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

pub const RT_MENU: u16 = 4;
pub const RT_DIALOG: u16 = 5;
pub const RT_STRING: u16 = 6;

const MF_POPUP: u16 = 0x0010;
const MF_END: u16 = 0x0080;
const MFT_SEPARATOR_FLAG: u16 = 0x0800;
const DS_SETFONT: u32 = 0x0040;
const DS_SHELLFONT: u32 = 0x0048;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RsrcNameOrId {
    Id(u16),
    Name(String),
}

impl RsrcNameOrId {
    pub fn display_key(&self) -> String {
        match self {
            Self::Id(id) => format!("#{id}"),
            Self::Name(name) => name.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeRsrcEntry {
    pub key_path: String,
    pub rsrc_type: u16,
    pub resource_id: String,
    pub lang_id: u16,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeRsrcDocument {
    pub version: u32,
    pub binary_sha256: String,
    pub source_exe_path: Option<String>,
    pub has_authenticode: bool,
    pub menu_count: usize,
    pub dialog_count: usize,
    pub string_table_count: usize,
    #[serde(default)]
    pub entries: BTreeMap<String, String>,
    pub items: Vec<PeRsrcEntry>,
}

#[derive(Debug, Clone)]
pub struct RsrcBlobRef {
    pub rsrc_type: u16,
    pub name_or_id: RsrcNameOrId,
    pub lang_id: u16,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone)]
enum SzOrOrd {
    Empty,
    Ordinal(u16),
    Str(String),
}

fn read_u16_le(buf: &[u8], pos: &mut usize) -> Option<u16> {
    let bytes: [u8; 2] = buf.get(*pos..*pos + 2)?.try_into().ok()?;
    *pos += 2;
    Some(u16::from_le_bytes(bytes))
}

fn read_i16_le(buf: &[u8], pos: &mut usize) -> Option<i16> {
    Some(read_u16_le(buf, pos)? as i16)
}

fn read_u32_le(buf: &[u8], pos: &mut usize) -> Option<u32> {
    let bytes: [u8; 4] = buf.get(*pos..*pos + 4)?.try_into().ok()?;
    *pos += 4;
    Some(u32::from_le_bytes(bytes))
}

fn read_utf16z(buf: &[u8], pos: &mut usize) -> Option<String> {
    let mut units = Vec::new();
    loop {
        let u = read_u16_le(buf, pos)?;
        if u == 0 {
            break;
        }
        units.push(u);
    }
    Some(String::from_utf16_lossy(&units))
}

fn write_utf16z(out: &mut Vec<u8>, s: &str) {
    for u in s.encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out.extend_from_slice(&0u16.to_le_bytes());
}

fn read_sz_or_ord(buf: &[u8], pos: &mut usize) -> Option<SzOrOrd> {
    let first = read_u16_le(buf, pos)?;
    if first == 0x0000 {
        return Some(SzOrOrd::Empty);
    }
    if first == 0xFFFF {
        let ord = read_u16_le(buf, pos)?;
        return Some(SzOrOrd::Ordinal(ord));
    }
    let mut units = vec![first];
    loop {
        let u = read_u16_le(buf, pos)?;
        if u == 0 {
            break;
        }
        units.push(u);
    }
    Some(SzOrOrd::Str(String::from_utf16_lossy(&units)))
}

fn write_sz_or_ord(out: &mut Vec<u8>, val: &SzOrOrd) {
    match val {
        SzOrOrd::Empty => out.extend_from_slice(&0u16.to_le_bytes()),
        SzOrOrd::Ordinal(ord) => {
            out.extend_from_slice(&0xFFFFu16.to_le_bytes());
            out.extend_from_slice(&ord.to_le_bytes());
        }
        SzOrOrd::Str(s) => write_utf16z(out, s),
    }
}

fn align4(pos: usize) -> usize {
    (pos + 3) & !3
}

fn pad_to_align4(out: &mut Vec<u8>) {
    let rem = out.len() & 3;
    if rem != 0 {
        out.resize(out.len() + (4 - rem), 0);
    }
}

fn is_translatable_rsrc_text(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed.len() > 512 {
        return false;
    }
    trimmed.bytes().any(|b| b.is_ascii_alphabetic())
}

fn read_rsrc_dir_name(rsrc_base: &[u8], offset: usize) -> Option<String> {
    let mut p = offset;
    let char_len = read_u16_le(rsrc_base, &mut p)? as usize;
    let mut units = Vec::with_capacity(char_len);
    for _ in 0..char_len {
        units.push(read_u16_le(rsrc_base, &mut p)?);
    }
    Some(String::from_utf16_lossy(&units))
}

/// Collects raw RT_MENU (4), RT_DIALOG (5), and RT_STRING (6) resource blobs from a PE32 or PE32+ binary.
pub(crate) fn collect_rsrc_blobs(pe_bytes: &[u8]) -> Result<(PeHeaders, Vec<RsrcBlobRef>), String> {
    let headers = parse_pe_headers(pe_bytes).ok_or_else(|| "不是有效的 PE32/PE32+ 可执行文件".to_string())?;
    if headers.resource_rva == 0 {
        return Ok((headers, Vec::new()));
    }
    let rsrc_off = rva_to_off(headers.resource_rva, &headers.sections)
        .ok_or_else(|| "无法定位 .rsrc 资源目录偏移".to_string())?;
    let rsrc_base = pe_bytes
        .get(rsrc_off..)
        .ok_or_else(|| ".rsrc 资源目录越界".to_string())?;

    let mut blobs = Vec::new();
    let type_entries = read_dir_entries(rsrc_base, 0).unwrap_or_default();
    for (type_key, type_val) in type_entries {
        let RsrcNameOrId::Id(rsrc_type) = type_key else {
            continue;
        };
        if !matches!(rsrc_type, RT_MENU | RT_DIALOG | RT_STRING) {
            continue;
        }
        if (type_val & 0x8000_0000) == 0 {
            continue;
        }
        let name_dir_off = (type_val & 0x7FFF_FFFF) as usize;
        for (res_key, res_val) in read_dir_entries(rsrc_base, name_dir_off).unwrap_or_default() {
            if (res_val & 0x8000_0000) == 0 {
                continue;
            }
            let lang_dir_off = (res_val & 0x7FFF_FFFF) as usize;
            for (lang_key, lang_val) in read_dir_entries(rsrc_base, lang_dir_off).unwrap_or_default() {
                if (lang_val & 0x8000_0000) != 0 {
                    continue;
                }
                let lang_id = match lang_key {
                    RsrcNameOrId::Id(id) => id,
                    RsrcNameOrId::Name(_) => 0,
                };
                let data_entry_off = lang_val as usize;
                let mut p = data_entry_off;
                let Some(data_rva) = read_u32_le(rsrc_base, &mut p) else {
                    continue;
                };
                let Some(size) = read_u32_le(rsrc_base, &mut p) else {
                    continue;
                };
                let Some(file_off) = rva_to_off(data_rva, &headers.sections) else {
                    continue;
                };
                if let Some(slice) = pe_bytes.get(file_off..file_off.saturating_add(size as usize)) {
                    blobs.push(RsrcBlobRef {
                        rsrc_type,
                        name_or_id: res_key.clone(),
                        lang_id,
                        bytes: slice.to_vec(),
                    });
                }
            }
        }
    }
    Ok((headers, blobs))
}

fn read_dir_entries(rsrc_base: &[u8], dir_off: usize) -> Option<Vec<(RsrcNameOrId, u32)>> {
    let mut p = dir_off + 12; // Skip Characteristics, TimeDateStamp, Major/MinorVersion
    let named_count = read_u16_le(rsrc_base, &mut p)? as usize;
    let id_count = read_u16_le(rsrc_base, &mut p)? as usize;
    let total = named_count.saturating_add(id_count).min(4096);
    let mut out = Vec::with_capacity(total);
    for _ in 0..total {
        let name_or_id = read_u32_le(rsrc_base, &mut p)?;
        let offset = read_u32_le(rsrc_base, &mut p)?;
        let key = if (name_or_id & 0x8000_0000) != 0 {
            let str_off = (name_or_id & 0x7FFF_FFFF) as usize;
            RsrcNameOrId::Name(read_rsrc_dir_name(rsrc_base, str_off)?)
        } else {
            RsrcNameOrId::Id(name_or_id as u16)
        };
        out.push((key, offset));
    }
    Some(out)
}

// ----------------------------------------------------------------------------
// RT_STRING (Type 6)
// ----------------------------------------------------------------------------

pub fn parse_string_table_blob(blob: &[u8]) -> Option<Vec<String>> {
    let mut p = 0usize;
    let mut out = Vec::with_capacity(16);
    for _ in 0..16 {
        let len = read_u16_le(blob, &mut p)? as usize;
        let mut units = Vec::with_capacity(len);
        for _ in 0..len {
            units.push(read_u16_le(blob, &mut p)?);
        }
        out.push(String::from_utf16_lossy(&units));
    }
    Some(out)
}

pub fn build_string_table_blob(strings: &[String]) -> Vec<u8> {
    let mut out = Vec::new();
    for idx in 0..16 {
        let s = strings.get(idx).map(|v| v.as_str()).unwrap_or("");
        let units: Vec<u16> = s.encode_utf16().collect();
        let len = units.len().min(u16::MAX as usize) as u16;
        out.extend_from_slice(&len.to_le_bytes());
        for &u in units.iter().take(len as usize) {
            out.extend_from_slice(&u.to_le_bytes());
        }
    }
    out
}

fn process_string_table_blob(
    res_key: &RsrcNameOrId,
    lang_id: u16,
    blob: &[u8],
    replacements: Option<&HashMap<String, String>>,
    out_items: &mut Vec<PeRsrcEntry>,
) -> Option<Vec<u8>> {
    let mut slots = parse_string_table_blob(blob)?;
    let res_label = res_key.display_key();
    let mut changed = false;
    for (slot_idx, text) in slots.iter_mut().enumerate() {
        let key_path = format!("str:{res_label}:{lang_id}:{slot_idx}");
        if let Some(map) = replacements {
            if let Some(new_val) = map.get(&key_path) {
                if !new_val.trim().is_empty() && new_val != text {
                    *text = new_val.clone();
                    changed = true;
                }
            }
        } else if is_translatable_rsrc_text(text) {
            out_items.push(PeRsrcEntry {
                key_path,
                rsrc_type: RT_STRING,
                resource_id: res_label.clone(),
                lang_id,
                text: text.clone(),
            });
        }
    }
    if changed {
        Some(build_string_table_blob(&slots))
    } else {
        None
    }
}

// ----------------------------------------------------------------------------
// RT_MENU (Type 4): standard MENUITEMTEMPLATE (ver=0) & MENUEX (ver=1)
// ----------------------------------------------------------------------------

fn process_menu_blob(
    res_key: &RsrcNameOrId,
    lang_id: u16,
    blob: &[u8],
    replacements: Option<&HashMap<String, String>>,
    out_items: &mut Vec<PeRsrcEntry>,
) -> Option<Vec<u8>> {
    let mut p = 0usize;
    let version = read_u16_le(blob, &mut p)?;
    let offset = read_u16_le(blob, &mut p)?;
    let skip_end = p.checked_add(offset as usize)?;
    if skip_end > blob.len() {
        return None;
    }
    let header_extra = &blob[p..skip_end];
    p = skip_end;

    let res_label = res_key.display_key();
    let mut out = Vec::with_capacity(blob.len() + 64);
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(header_extra);

    let mut changed = false;
    if version == 0 {
        let mut stack: Vec<bool> = vec![true];
        let mut idx = 0usize;
        while p < blob.len() {
            let opt = read_u16_le(blob, &mut p)?;
            let is_popup = (opt & MF_POPUP) != 0;
            let is_end = (opt & MF_END) != 0;
            let id = if is_popup {
                None
            } else {
                Some(read_u16_le(blob, &mut p)?)
            };
            let mut text = read_utf16z(blob, &mut p)?;
            let key_path = format!("menu:{res_label}:{lang_id}:{idx}");
            if let Some(map) = replacements {
                if let Some(new_val) = map.get(&key_path) {
                    if !new_val.trim().is_empty() && new_val != &text {
                        text = new_val.clone();
                        changed = true;
                    }
                }
            } else if is_translatable_rsrc_text(&text) {
                out_items.push(PeRsrcEntry {
                    key_path,
                    rsrc_type: RT_MENU,
                    resource_id: res_label.clone(),
                    lang_id,
                    text: text.clone(),
                });
            }
            out.extend_from_slice(&opt.to_le_bytes());
            if let Some(item_id) = id {
                out.extend_from_slice(&item_id.to_le_bytes());
            }
            write_utf16z(&mut out, &text);
            idx += 1;

            if is_popup {
                stack.push(is_end);
            } else if is_end {
                while stack.pop() == Some(true) {}
                if stack.is_empty() {
                    break;
                }
            }
        }
    } else if version == 1 {
        let help_id = read_u32_le(blob, &mut p)?;
        out.extend_from_slice(&help_id.to_le_bytes());
        let mut stack: Vec<bool> = vec![true];
        let mut idx = 0usize;
        while p < blob.len() {
            p = align4(p);
            if p >= blob.len() {
                break;
            }
            pad_to_align4(&mut out);
            let dw_type = read_u32_le(blob, &mut p)?;
            let dw_state = read_u32_le(blob, &mut p)?;
            let uid = read_u32_le(blob, &mut p)?;
            let flags = read_u16_le(blob, &mut p)?;
            let mut text = read_utf16z(blob, &mut p)?;
            let is_popup = (flags & 0x0001) != 0;
            let is_end = (flags & 0x0080) != 0;
            let is_sep = (dw_type as u16 & MFT_SEPARATOR_FLAG) != 0;

            let key_path = format!("menu:{res_label}:{lang_id}:{idx}");
            if let Some(map) = replacements {
                if let Some(new_val) = map.get(&key_path) {
                    if !new_val.trim().is_empty() && new_val != &text {
                        text = new_val.clone();
                        changed = true;
                    }
                }
            } else if !is_sep && is_translatable_rsrc_text(&text) {
                out_items.push(PeRsrcEntry {
                    key_path,
                    rsrc_type: RT_MENU,
                    resource_id: res_label.clone(),
                    lang_id,
                    text: text.clone(),
                });
            }

            out.extend_from_slice(&dw_type.to_le_bytes());
            out.extend_from_slice(&dw_state.to_le_bytes());
            out.extend_from_slice(&uid.to_le_bytes());
            out.extend_from_slice(&flags.to_le_bytes());
            write_utf16z(&mut out, &text);
            idx += 1;

            if is_popup {
                p = align4(p);
                let sub_help = read_u32_le(blob, &mut p)?;
                pad_to_align4(&mut out);
                out.extend_from_slice(&sub_help.to_le_bytes());
                stack.push(is_end);
            } else if is_end {
                while stack.pop() == Some(true) {}
                if stack.is_empty() {
                    break;
                }
            }
        }
    } else {
        return None;
    }

    if changed {
        Some(out)
    } else {
        None
    }
}

// ----------------------------------------------------------------------------
// RT_DIALOG (Type 5): DLGTEMPLATE & DLGTEMPLATEEX
// ----------------------------------------------------------------------------

fn process_dialog_blob(
    res_key: &RsrcNameOrId,
    lang_id: u16,
    blob: &[u8],
    replacements: Option<&HashMap<String, String>>,
    out_items: &mut Vec<PeRsrcEntry>,
) -> Option<Vec<u8>> {
    if blob.len() < 18 {
        return None;
    }
    let mut peek = 0usize;
    let first_u16 = read_u16_le(blob, &mut peek)?;
    let second_u16 = read_u16_le(blob, &mut peek)?;
    let is_ex = first_u16 == 1 && second_u16 == 0xFFFF;

    let res_label = res_key.display_key();
    let mut p = 0usize;
    let mut out = Vec::with_capacity(blob.len() + 128);
    let mut changed = false;

    let (cdit, has_font) = if is_ex {
        let dlg_ver = read_u16_le(blob, &mut p)?;
        let sig = read_u16_le(blob, &mut p)?;
        let help_id = read_u32_le(blob, &mut p)?;
        let ex_style = read_u32_le(blob, &mut p)?;
        let style = read_u32_le(blob, &mut p)?;
        let cdit = read_u16_le(blob, &mut p)?;
        let x = read_i16_le(blob, &mut p)?;
        let y = read_i16_le(blob, &mut p)?;
        let cx = read_i16_le(blob, &mut p)?;
        let cy = read_i16_le(blob, &mut p)?;
        out.extend_from_slice(&dlg_ver.to_le_bytes());
        out.extend_from_slice(&sig.to_le_bytes());
        out.extend_from_slice(&help_id.to_le_bytes());
        out.extend_from_slice(&ex_style.to_le_bytes());
        out.extend_from_slice(&style.to_le_bytes());
        out.extend_from_slice(&cdit.to_le_bytes());
        out.extend_from_slice(&x.to_le_bytes());
        out.extend_from_slice(&y.to_le_bytes());
        out.extend_from_slice(&cx.to_le_bytes());
        out.extend_from_slice(&cy.to_le_bytes());
        (cdit, (style & DS_SETFONT) != 0 || (style & DS_SHELLFONT) == DS_SHELLFONT)
    } else {
        let style = read_u32_le(blob, &mut p)?;
        let ex_style = read_u32_le(blob, &mut p)?;
        let cdit = read_u16_le(blob, &mut p)?;
        let x = read_i16_le(blob, &mut p)?;
        let y = read_i16_le(blob, &mut p)?;
        let cx = read_i16_le(blob, &mut p)?;
        let cy = read_i16_le(blob, &mut p)?;
        out.extend_from_slice(&style.to_le_bytes());
        out.extend_from_slice(&ex_style.to_le_bytes());
        out.extend_from_slice(&cdit.to_le_bytes());
        out.extend_from_slice(&x.to_le_bytes());
        out.extend_from_slice(&y.to_le_bytes());
        out.extend_from_slice(&cx.to_le_bytes());
        out.extend_from_slice(&cy.to_le_bytes());
        (cdit, (style & DS_SETFONT) != 0)
    };

    let menu = read_sz_or_ord(blob, &mut p)?;
    let wnd_class = read_sz_or_ord(blob, &mut p)?;
    let mut title = read_utf16z(blob, &mut p)?;

    let caption_key = format!("dlg:{res_label}:{lang_id}:caption");
    if let Some(map) = replacements {
        if let Some(new_val) = map.get(&caption_key) {
            if !new_val.trim().is_empty() && new_val != &title {
                title = new_val.clone();
                changed = true;
            }
        }
    } else if is_translatable_rsrc_text(&title) {
        out_items.push(PeRsrcEntry {
            key_path: caption_key,
            rsrc_type: RT_DIALOG,
            resource_id: res_label.clone(),
            lang_id,
            text: title.clone(),
        });
    }

    write_sz_or_ord(&mut out, &menu);
    write_sz_or_ord(&mut out, &wnd_class);
    write_utf16z(&mut out, &title);

    if has_font {
        let point_size = read_u16_le(blob, &mut p)?;
        out.extend_from_slice(&point_size.to_le_bytes());
        if is_ex {
            let weight = read_u16_le(blob, &mut p)?;
            let italic = *blob.get(p)?;
            let charset = *blob.get(p + 1)?;
            p += 2;
            out.extend_from_slice(&weight.to_le_bytes());
            out.push(italic);
            out.push(charset);
        }
        let typeface = read_utf16z(blob, &mut p)?;
        write_utf16z(&mut out, &typeface);
    }

    for item_idx in 0..cdit {
        p = align4(p);
        pad_to_align4(&mut out);

        if is_ex {
            let help_id = read_u32_le(blob, &mut p)?;
            let ex_style = read_u32_le(blob, &mut p)?;
            let style = read_u32_le(blob, &mut p)?;
            let x = read_i16_le(blob, &mut p)?;
            let y = read_i16_le(blob, &mut p)?;
            let cx = read_i16_le(blob, &mut p)?;
            let cy = read_i16_le(blob, &mut p)?;
            let id = read_u32_le(blob, &mut p)?;
            out.extend_from_slice(&help_id.to_le_bytes());
            out.extend_from_slice(&ex_style.to_le_bytes());
            out.extend_from_slice(&style.to_le_bytes());
            out.extend_from_slice(&x.to_le_bytes());
            out.extend_from_slice(&y.to_le_bytes());
            out.extend_from_slice(&cx.to_le_bytes());
            out.extend_from_slice(&cy.to_le_bytes());
            out.extend_from_slice(&id.to_le_bytes());
        } else {
            let style = read_u32_le(blob, &mut p)?;
            let ex_style = read_u32_le(blob, &mut p)?;
            let x = read_i16_le(blob, &mut p)?;
            let y = read_i16_le(blob, &mut p)?;
            let cx = read_i16_le(blob, &mut p)?;
            let cy = read_i16_le(blob, &mut p)?;
            let id = read_u16_le(blob, &mut p)?;
            out.extend_from_slice(&style.to_le_bytes());
            out.extend_from_slice(&ex_style.to_le_bytes());
            out.extend_from_slice(&x.to_le_bytes());
            out.extend_from_slice(&y.to_le_bytes());
            out.extend_from_slice(&cx.to_le_bytes());
            out.extend_from_slice(&cy.to_le_bytes());
            out.extend_from_slice(&id.to_le_bytes());
        }

        let item_class = read_sz_or_ord(blob, &mut p)?;
        let mut item_title = read_sz_or_ord(blob, &mut p)?;
        let extra_count = read_u16_le(blob, &mut p)?;
        let extra_end = p.checked_add(extra_count as usize)?;
        let extra_bytes = blob.get(p..extra_end)?;
        p = extra_end;

        if let SzOrOrd::Str(ref mut s) = item_title {
            let ctrl_key = format!("dlg:{res_label}:{lang_id}:ctrl:{item_idx}");
            if let Some(map) = replacements {
                if let Some(new_val) = map.get(&ctrl_key) {
                    if !new_val.trim().is_empty() && new_val != s {
                        *s = new_val.clone();
                        changed = true;
                    }
                }
            } else if is_translatable_rsrc_text(s) {
                out_items.push(PeRsrcEntry {
                    key_path: ctrl_key,
                    rsrc_type: RT_DIALOG,
                    resource_id: res_label.clone(),
                    lang_id,
                    text: s.clone(),
                });
            }
        }

        write_sz_or_ord(&mut out, &item_class);
        write_sz_or_ord(&mut out, &item_title);
        out.extend_from_slice(&extra_count.to_le_bytes());
        out.extend_from_slice(extra_bytes);
    }

    if changed {
        Some(out)
    } else {
        None
    }
}

pub fn extract_rsrc_document(exe_path: &Path) -> Result<PeRsrcDocument, String> {
    let pe_bytes = fs::read(exe_path).map_err(|e| format!("读取 PE 文件失败: {e}"))?;
    extract_rsrc_document_from_bytes(&pe_bytes, Some(exe_path.to_string_lossy().to_string()))
}

pub fn extract_rsrc_document_from_bytes(
    pe_bytes: &[u8],
    source_exe_path: Option<String>,
) -> Result<PeRsrcDocument, String> {
    let (headers, blobs) = collect_rsrc_blobs(pe_bytes)?;
    let mut items = Vec::new();
    let mut menu_count = 0usize;
    let mut dialog_count = 0usize;
    let mut string_table_count = 0usize;

    for blob in &blobs {
        match blob.rsrc_type {
            RT_MENU => {
                menu_count += 1;
                let _ = process_menu_blob(&blob.name_or_id, blob.lang_id, &blob.bytes, None, &mut items);
            }
            RT_DIALOG => {
                dialog_count += 1;
                let _ = process_dialog_blob(&blob.name_or_id, blob.lang_id, &blob.bytes, None, &mut items);
            }
            RT_STRING => {
                string_table_count += 1;
                let _ = process_string_table_blob(
                    &blob.name_or_id,
                    blob.lang_id,
                    &blob.bytes,
                    None,
                    &mut items,
                );
            }
            _ => {}
        }
    }

    Ok(PeRsrcDocument {
        version: 1,
        binary_sha256: sha256_hex(pe_bytes),
        source_exe_path,
        has_authenticode: headers.has_authenticode,
        menu_count,
        dialog_count,
        string_table_count,
        entries: BTreeMap::new(),
        items,
    })
}

pub fn compute_updated_rsrc_blobs(
    pe_bytes: &[u8],
    patches: &HashMap<String, String>,
) -> Result<Vec<RsrcBlobRef>, String> {
    let (_, blobs) = collect_rsrc_blobs(pe_bytes)?;
    let mut updated = Vec::new();
    let mut dummy = Vec::new();
    for blob in blobs {
        let patched = match blob.rsrc_type {
            RT_MENU => process_menu_blob(
                &blob.name_or_id,
                blob.lang_id,
                &blob.bytes,
                Some(patches),
                &mut dummy,
            ),
            RT_DIALOG => process_dialog_blob(
                &blob.name_or_id,
                blob.lang_id,
                &blob.bytes,
                Some(patches),
                &mut dummy,
            ),
            RT_STRING => process_string_table_blob(
                &blob.name_or_id,
                blob.lang_id,
                &blob.bytes,
                Some(patches),
                &mut dummy,
            ),
            _ => None,
        };
        if let Some(new_bytes) = patched {
            updated.push(RsrcBlobRef {
                rsrc_type: blob.rsrc_type,
                name_or_id: blob.name_or_id,
                lang_id: blob.lang_id,
                bytes: new_bytes,
            });
        }
    }
    Ok(updated)
}

#[cfg(windows)]
pub fn apply_rsrc_patches_to_exe(
    src_exe: &Path,
    patches: &HashMap<String, String>,
) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::System::LibraryLoader::{
        BeginUpdateResourceW, EndUpdateResourceW, UpdateResourceW,
    };

    let pe_bytes = fs::read(src_exe).map_err(|e| format!("读取目标 PE 文件失败: {e}"))?;
    let updated_blobs = compute_updated_rsrc_blobs(&pe_bytes, patches)?;
    if updated_blobs.is_empty() {
        return Ok(pe_bytes);
    }

    let tmp_path = std::env::temp_dir().join(format!(
        "lexipatch_rsrc_{}.exe",
        uuid::Uuid::new_v4().simple()
    ));
    fs::write(&tmp_path, &pe_bytes).map_err(|e| format!("创建临时 PE 副本失败: {e}"))?;

    let mut path_w: Vec<u16> = tmp_path.to_string_lossy().encode_utf16().collect();
    path_w.push(0);

    let result = (|| -> Result<Vec<u8>, String> {
        let handle = unsafe { BeginUpdateResourceW(path_w.as_ptr(), 0) };
        if handle.is_null() {
            return Err("BeginUpdateResourceW 失败，无法打开目标 PE 资源区".into());
        }

        for blob in &updated_blobs {
            let lp_type = blob.rsrc_type as usize as *const u16;
            let name_buf: Option<Vec<u16>> = match &blob.name_or_id {
                RsrcNameOrId::Id(_) => None,
                RsrcNameOrId::Name(name) => Some(name.encode_utf16().chain([0]).collect()),
            };
            let lp_name = match (&blob.name_or_id, &name_buf) {
                (RsrcNameOrId::Id(id), _) => *id as usize as *const u16,
                (RsrcNameOrId::Name(_), Some(buf)) => buf.as_ptr(),
                _ => std::ptr::null(),
            };
            let ok = unsafe {
                UpdateResourceW(
                    handle,
                    lp_type,
                    lp_name,
                    blob.lang_id,
                    blob.bytes.as_ptr().cast(),
                    blob.bytes.len() as u32,
                )
            };
            if ok == 0 {
                unsafe { EndUpdateResourceW(handle, 1) };
                return Err(format!(
                    "UpdateResourceW 更新资源 {}:{} 失败",
                    blob.rsrc_type,
                    blob.name_or_id.display_key()
                ));
            }
        }

        let committed = unsafe { EndUpdateResourceW(handle, 0) };
        if committed == 0 {
            return Err("EndUpdateResourceW 提交修改失败".into());
        }
        fs::read(&tmp_path).map_err(|e| format!("读取更新后的 PE 失败: {e}"))
    })();

    let _ = fs::remove_file(&tmp_path);
    result
}

#[cfg(not(windows))]
pub fn apply_rsrc_patches_to_exe(
    _src_exe: &Path,
    _patches: &HashMap<String, String>,
) -> Result<Vec<u8>, String> {
    Err(".rsrc 二进制写回当前仅支持 Windows 构建环境".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_table_roundtrips_all_16_slots() {
        let mut slots = vec![String::new(); 16];
        slots[0] = "Open File".to_string();
        slots[5] = "Calculate &Job".to_string();
        slots[15] = "Ready".to_string();

        let raw = build_string_table_blob(&slots);
        let mut items = Vec::new();
        let parsed = parse_string_table_blob(&raw).unwrap();
        assert_eq!(parsed, slots);

        let mut patches = HashMap::new();
        patches.insert("str:#10:1033:0".to_string(), "打开文件".to_string());
        let updated =
            process_string_table_blob(&RsrcNameOrId::Id(10), 1033, &raw, Some(&patches), &mut items)
                .expect("should rebuild string table");
        let reparsed = parse_string_table_blob(&updated).unwrap();
        assert_eq!(reparsed[0], "打开文件");
        assert_eq!(reparsed[5], "Calculate &Job");
        assert_eq!(reparsed[15], "Ready");
    }

    #[test]
    fn standard_menu_and_dialog_roundtrip_preserve_structure() {
        // Build a minimal RT_MENU (version=0): Popup "&File" -> Item "&Open" (ID 101, MF_END), Item "E&xit" (ID 102, MF_END)
        let mut menu_blob = Vec::new();
        menu_blob.extend_from_slice(&0u16.to_le_bytes()); // wVersion = 0
        menu_blob.extend_from_slice(&0u16.to_le_bytes()); // wOffset = 0
        menu_blob.extend_from_slice(&MF_POPUP.to_le_bytes());
        write_utf16z(&mut menu_blob, "&File");
        menu_blob.extend_from_slice(&MF_END.to_le_bytes());
        menu_blob.extend_from_slice(&101u16.to_le_bytes());
        write_utf16z(&mut menu_blob, "&Open");
        menu_blob.extend_from_slice(&MF_END.to_le_bytes());
        menu_blob.extend_from_slice(&102u16.to_le_bytes());
        write_utf16z(&mut menu_blob, "E&xit");

        let mut menu_items = Vec::new();
        let none = process_menu_blob(&RsrcNameOrId::Name("MAIN".into()), 1033, &menu_blob, None, &mut menu_items);
        assert!(none.is_none());
        assert_eq!(menu_items.len(), 3);
        assert_eq!(menu_items[0].key_path, "menu:MAIN:1033:0");
        assert_eq!(menu_items[1].text, "&Open");

        let mut patches = HashMap::new();
        patches.insert("menu:MAIN:1033:0".into(), "文件(&F)".into());
        patches.insert("menu:MAIN:1033:1".into(), "打开(&O)".into());
        let rebuilt = process_menu_blob(
            &RsrcNameOrId::Name("MAIN".into()),
            1033,
            &menu_blob,
            Some(&patches),
            &mut menu_items,
        )
        .expect("menu should rebuild");
        let mut check_items = Vec::new();
        let _ = process_menu_blob(
            &RsrcNameOrId::Name("MAIN".into()),
            1033,
            &rebuilt,
            None,
            &mut check_items,
        );
        assert!(check_items.iter().any(|i| i.text == "&Exit" || i.text == "E&xit"));

        // Build a minimal DLGTEMPLATE with 1 button
        let mut dlg_blob = Vec::new();
        dlg_blob.extend_from_slice(&0x80C8_0000u32.to_le_bytes()); // style
        dlg_blob.extend_from_slice(&0u32.to_le_bytes()); // exStyle
        dlg_blob.extend_from_slice(&1u16.to_le_bytes()); // cdit = 1
        dlg_blob.extend_from_slice(&[0u8; 8]); // x,y,cx,cy
        write_sz_or_ord(&mut dlg_blob, &SzOrOrd::Empty); // menu
        write_sz_or_ord(&mut dlg_blob, &SzOrOrd::Empty); // class
        write_utf16z(&mut dlg_blob, "About App");
        pad_to_align4(&mut dlg_blob);
        dlg_blob.extend_from_slice(&0x5001_0000u32.to_le_bytes()); // item style
        dlg_blob.extend_from_slice(&0u32.to_le_bytes()); // exStyle
        dlg_blob.extend_from_slice(&[0u8; 8]); // x,y,cx,cy
        dlg_blob.extend_from_slice(&1u16.to_le_bytes()); // id
        write_sz_or_ord(&mut dlg_blob, &SzOrOrd::Ordinal(0x0080)); // BUTTON
        write_sz_or_ord(&mut dlg_blob, &SzOrOrd::Str("OK".into()));
        dlg_blob.extend_from_slice(&0u16.to_le_bytes()); // extraCount

        let mut dlg_items = Vec::new();
        let _ = process_dialog_blob(&RsrcNameOrId::Id(1), 1033, &dlg_blob, None, &mut dlg_items);
        assert_eq!(dlg_items.len(), 2);
        assert_eq!(dlg_items[0].key_path, "dlg:#1:1033:caption");
        assert_eq!(dlg_items[1].key_path, "dlg:#1:1033:ctrl:0");
    }
}
