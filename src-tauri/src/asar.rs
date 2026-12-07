use crate::models::ScannedFileInfo;
use crate::parsers::{infer_format, parse_content, validate_content};
use crate::scanner::sha256_hex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

const PICKLE_HEADER_LEN: usize = 16;
const DEFAULT_BLOCK_SIZE: usize = 4 * 1024 * 1024;
const MAX_ASAR_HEADER_BYTES: usize = 64 * 1024 * 1024;

// Electron fuses sentinel v1 (legacy) and v2+ (Electron 2x..44+)
const FUSE_SENTINEL_V2: &[u8] = b"dL7pKGdnNz796PbbjQWNKmHXBZaB9tsX";
const FUSE_SENTINEL_V1: &[u8] = b"dL7pKGdnNz796P7tvQWNKg==";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AsarEntryManifest {
    pub version: u32,
    pub binary_sha256: String,
    pub source_asar_path: Option<String>,
    pub asar_rel_path: String,
    pub inner_path: String,
    pub inner_format: String,
    pub has_integrity_fuse: bool,
    pub raw_inner_content: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElectronFuseStatus {
    pub has_fuse_block: bool,
    pub integrity_validation_enabled: bool,
    pub inspected_exe: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AsarHeader {
    pub data_offset: usize,
    pub tree: Value,
}

fn align4(n: usize) -> usize {
    (n + 3) & !3
}

fn read_u32_le(data: &[u8], off: usize) -> Option<u32> {
    let bytes: [u8; 4] = data.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

/// Parses an ASAR archive's Chromium Pickle header and UTF-8 JSON file index.
pub fn parse_asar_header(bytes: &[u8]) -> Result<AsarHeader, String> {
    if bytes.len() < PICKLE_HEADER_LEN {
        return Err("无效的 ASAR 归档：文件头不足 16 字节".into());
    }
    let size_len = read_u32_le(bytes, 0).unwrap_or(0);
    let pickle_len = read_u32_le(bytes, 4).unwrap_or(0) as usize;
    let payload_len = read_u32_le(bytes, 8).unwrap_or(0) as usize;
    let json_len = read_u32_le(bytes, 12).unwrap_or(0) as usize;

    if size_len != 4 || json_len == 0 || json_len > MAX_ASAR_HEADER_BYTES {
        return Err("无效的 ASAR 归档：Chromium Pickle 头参数异常".into());
    }
    let aligned_json = align4(json_len);
    let data_offset = PICKLE_HEADER_LEN
        .checked_add(aligned_json)
        .ok_or_else(|| "ASAR 头偏移溢出".to_string())?;

    if pickle_len < payload_len || payload_len < json_len.saturating_add(4) {
        return Err("无效的 ASAR 归档：Pickle 长度字段不一致".into());
    }
    if bytes.len() < data_offset {
        return Err("无效的 ASAR 归档：文件截断于索引区".into());
    }

    let json_slice = bytes
        .get(PICKLE_HEADER_LEN..PICKLE_HEADER_LEN + json_len)
        .ok_or_else(|| "ASAR JSON 索引区越界".to_string())?;
    let tree: Value =
        serde_json::from_slice(json_slice).map_err(|e| format!("解析 ASAR JSON 索引失败: {e}"))?;
    if !tree.is_object() {
        return Err("无效的 ASAR 索引根对象".into());
    }
    Ok(AsarHeader { data_offset, tree })
}

fn serialize_asar_header(tree: &Value) -> Result<Vec<u8>, String> {
    let json_bytes =
        serde_json::to_vec(tree).map_err(|e| format!("序列化 ASAR 索引失败: {e}"))?;
    let json_len = json_bytes.len();
    let aligned = align4(json_len);
    let payload_len = aligned + 4;
    let pickle_len = payload_len + 4;

    let mut out = Vec::with_capacity(PICKLE_HEADER_LEN + aligned);
    out.extend_from_slice(&4u32.to_le_bytes());
    out.extend_from_slice(&(pickle_len as u32).to_le_bytes());
    out.extend_from_slice(&(payload_len as u32).to_le_bytes());
    out.extend_from_slice(&(json_len as u32).to_le_bytes());
    out.extend_from_slice(&json_bytes);
    out.resize(PICKLE_HEADER_LEN + aligned, 0);
    Ok(out)
}

fn compute_integrity_object(bytes: &[u8], block_size: usize) -> Value {
    let bs = if block_size == 0 {
        DEFAULT_BLOCK_SIZE
    } else {
        block_size
    };
    let whole_hash = sha256_hex(bytes);
    let blocks: Vec<String> = if bytes.is_empty() {
        vec![sha256_hex(&[])]
    } else {
        bytes.chunks(bs).map(sha256_hex).collect()
    };
    json!({
        "algorithm": "SHA256",
        "hash": whole_hash,
        "blockSize": bs,
        "blocks": blocks,
    })
}

/// Checks whether any Electron executable associated with `asar_path` enables
/// `EmbeddedAsarIntegrityValidation` via Electron Fuses.
pub fn detect_electron_integrity_fuse(asar_path: &Path) -> ElectronFuseStatus {
    let mut dirs = Vec::new();
    if let Some(p) = asar_path.parent() {
        dirs.push(p.to_path_buf());
        if let Some(gp) = p.parent() {
            dirs.push(gp.to_path_buf());
        }
    }
    for dir in dirs {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let mut exes: Vec<_> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
            })
            .filter(|p| {
                let low = p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                !low.starts_with("unins") && !low.starts_with("setup")
            })
            .collect();
        exes.sort();
        for exe in exes {
            let Ok(bytes) = fs::read(&exe) else {
                continue;
            };
            if let Some(enabled) = inspect_fuse_sentinel_in_bytes(&bytes) {
                return ElectronFuseStatus {
                    has_fuse_block: true,
                    integrity_validation_enabled: enabled,
                    inspected_exe: Some(exe.to_string_lossy().to_string()),
                };
            }
        }
    }
    ElectronFuseStatus {
        has_fuse_block: false,
        integrity_validation_enabled: false,
        inspected_exe: None,
    }
}

pub fn inspect_fuse_sentinel_in_bytes(bytes: &[u8]) -> Option<bool> {
    for sentinel in [FUSE_SENTINEL_V2, FUSE_SENTINEL_V1] {
        if let Some(idx) = bytes.windows(sentinel.len()).position(|w| w == sentinel) {
            let base = idx + sentinel.len();
            let ver = *bytes.get(base)?;
            let count = *bytes.get(base + 1)? as usize;
            if ver == 1 && (5..=32).contains(&count) {
                let flag4 = *bytes.get(base + 2 + 4)?;
                return Some(flag4 == b'1' || flag4 == 1);
            }
        }
    }
    None
}

fn collect_packed_files(
    node: &Value,
    prefix: &str,
    out: &mut Vec<(String, usize, usize)>,
) {
    let Some(files) = node.get("files").and_then(|v| v.as_object()) else {
        return;
    };
    let mut keys: Vec<&String> = files.keys().collect();
    keys.sort();
    for k in keys {
        let v = &files[k];
        let inner = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}/{k}")
        };
        if v.get("files").and_then(|c| c.as_object()).is_some() {
            collect_packed_files(v, &inner, out);
            continue;
        }
        if v.get("unpacked").and_then(|u| u.as_bool()) == Some(true) || v.get("link").is_some() {
            continue;
        }
        let size = v.get("size").and_then(|s| s.as_u64()).unwrap_or(0) as usize;
        let offset = v
            .get("offset")
            .and_then(|o| o.as_str().and_then(|s| s.parse::<usize>().ok()).or_else(|| o.as_u64().map(|n| n as usize)));
        if let Some(off) = offset {
            out.push((inner, off, size));
        }
    }
}

fn should_skip_asar_inner_path(inner_path: &str) -> bool {
    let lower = inner_path.to_ascii_lowercase();
    lower.starts_with("node_modules/")
        || lower.contains("/node_modules/")
        || lower.ends_with(".min.json")
        || lower.ends_with("package-lock.json")
        || lower.ends_with("pnpm-lock.yaml")
        || lower.ends_with("tsconfig.json")
}

fn detect_inner_i18n_format(inner_path: &str, text: &str) -> Option<String> {
    if should_skip_asar_inner_path(inner_path) {
        return None;
    }
    let lower = inner_path.to_ascii_lowercase();
    if lower.ends_with(".html") || lower.ends_with(".htm") {
        return Some("html".into());
    }
    let is_json_i18n_dir = lower.starts_with("locales/")
        || lower.starts_with("locale/")
        || lower.starts_with("i18n/")
        || lower.starts_with("lang/")
        || lower.starts_with("_locales/")
        || lower.contains("/locales/")
        || lower.contains("/locale/")
        || lower.contains("/i18n/")
        || lower.contains("/lang/")
        || lower.contains("/translations/")
        || lower.contains("/_locales/");
    if lower.ends_with(".json") {
        if is_json_i18n_dir {
            return Some("json".into());
        }
        return None;
    }
    let inferred = infer_format(inner_path);
    if inferred != "txt" {
        return Some(inferred);
    }
    // Support Electron apps storing key=value .properties catalogs under .txt (e.g. draw.io dia.txt)
    if lower.ends_with(".txt")
        && (lower.contains("/resources/")
            || lower.contains("/i18n/")
            || lower.contains("/locale")
            || lower.contains("/lang"))
    {
        let mut kv_lines = 0usize;
        let mut non_empty = 0usize;
        for line in text.lines().take(80) {
            let t = line.trim();
            if t.is_empty() || t.starts_with('#') || t.starts_with('!') {
                continue;
            }
            non_empty += 1;
            if let Some((k, v)) = t.split_once('=') {
                if !k.trim().is_empty() && !k.contains(' ') && !v.trim().is_empty() {
                    kv_lines += 1;
                }
            }
        }
        if kv_lines >= 5 && kv_lines * 2 >= non_empty {
            return Some("properties".into());
        }
    }
    None
}

/// Scans an `.asar` archive and yields virtual `ScannedFileInfo` items for every
/// non-empty translatable resource entry inside it.
pub fn scan_asar_entries(root_dir: &Path, asar_path: &Path) -> Result<Vec<ScannedFileInfo>, String> {
    let asar_bytes = fs::read(asar_path).map_err(|e| format!("读取 ASAR 文件失败: {e}"))?;
    let header = parse_asar_header(&asar_bytes)?;
    let fuse = detect_electron_integrity_fuse(asar_path);
    let fuse_warning = if fuse.integrity_validation_enabled {
        Some("检测到 Electron EmbeddedAsarIntegrityValidation Fuse 已启用，修改 app.asar 后需要配合关闭 Fuse 或重签名。".to_string())
    } else {
        None
    };

    let asar_abs = asar_path.to_string_lossy().to_string();
    let asar_rel = asar_path
        .strip_prefix(root_dir)
        .unwrap_or(asar_path)
        .to_string_lossy()
        .replace('\\', "/");

    let mut files = Vec::new();
    collect_packed_files(&header.tree, "", &mut files);

    let mut results = Vec::new();
    for (inner_path, off, size) in files {
        if size == 0 || size > 4 * 1024 * 1024 {
            continue;
        }
        let Some(start) = header.data_offset.checked_add(off) else {
            continue;
        };
        let Some(end) = start.checked_add(size) else {
            continue;
        };
        let Some(raw_bytes) = asar_bytes.get(start..end) else {
            continue;
        };
        let Ok(text) = std::str::from_utf8(raw_bytes) else {
            continue;
        };
        let Some(inner_fmt) = detect_inner_i18n_format(&inner_path, text) else {
            continue;
        };
        if validate_content(text, &inner_fmt).is_err() {
            continue;
        }
        let unit_count = parse_content(text, &inner_fmt).len();
        if unit_count == 0 {
            continue;
        }
        results.push(ScannedFileInfo {
            abs_path: format!("{asar_abs}#{inner_path}"),
            rel_path: format!("{asar_rel}#{inner_path}"),
            format: "electron_asar".to_string(),
            size_bytes: size as u64,
            preview_unit_count: unit_count,
            status: "translatable".to_string(),
            error: fuse_warning.clone(),
        });
    }
    Ok(results)
}

/// Extracts an `AsarEntryManifest` JSON payload from `<abs_asar>#<inner_path>`.
pub fn extract_asar_entry_manifest(
    virtual_abs_path: &str,
    virtual_rel_path: &str,
) -> Result<AsarEntryManifest, String> {
    let (asar_abs_str, inner_path) = virtual_abs_path
        .rsplit_once('#')
        .ok_or_else(|| format!("无效的 ASAR 虚拟路径: {virtual_abs_path}"))?;
    let asar_rel_path = virtual_rel_path
        .rsplit_once('#')
        .map(|(a, _)| a.to_string())
        .unwrap_or_else(|| virtual_rel_path.to_string());

    let asar_path = Path::new(asar_abs_str);
    let asar_bytes = fs::read(asar_path).map_err(|e| format!("读取 ASAR 文件失败: {e}"))?;
    let header = parse_asar_header(&asar_bytes)?;
    let binary_sha256 = sha256_hex(&asar_bytes);
    let fuse = detect_electron_integrity_fuse(asar_path);

    let mut cur = &header.tree;
    for part in inner_path.split('/') {
        cur = cur
            .get("files")
            .and_then(|m| m.get(part))
            .ok_or_else(|| format!("ASAR 内未找到文件: {inner_path}"))?;
    }
    if cur.get("unpacked").and_then(|u| u.as_bool()) == Some(true) || cur.get("link").is_some() {
        return Err(format!("ASAR 条目 {inner_path} 为 unpacked 或软链接，不支持直接内嵌替换"));
    }
    let size = cur
        .get("size")
        .and_then(|s| s.as_u64())
        .ok_or_else(|| format!("ASAR 条目 {inner_path} 缺少 size"))? as usize;
    let off = cur
        .get("offset")
        .and_then(|o| {
            o.as_str()
                .and_then(|s| s.parse::<usize>().ok())
                .or_else(|| o.as_u64().map(|n| n as usize))
        })
        .ok_or_else(|| format!("ASAR 条目 {inner_path} 缺少 offset"))?;

    let start = header
        .data_offset
        .checked_add(off)
        .ok_or_else(|| "ASAR 文件偏移溢出".to_string())?;
    let end = start
        .checked_add(size)
        .ok_or_else(|| "ASAR 文件长度溢出".to_string())?;
    let slice = asar_bytes
        .get(start..end)
        .ok_or_else(|| format!("ASAR 条目 {inner_path} 数据越界"))?;
    let raw_inner_content = std::str::from_utf8(slice)
        .map_err(|e| format!("ASAR 条目 {inner_path} 不是有效 UTF-8: {e}"))?
        .to_string();
    let inner_format = detect_inner_i18n_format(inner_path, &raw_inner_content)
        .unwrap_or_else(|| infer_format(inner_path));

    Ok(AsarEntryManifest {
        version: 1,
        binary_sha256,
        source_asar_path: Some(asar_abs_str.to_string()),
        asar_rel_path,
        inner_path: inner_path.to_string(),
        inner_format,
        has_integrity_fuse: fuse.integrity_validation_enabled,
        raw_inner_content,
    })
}

/// Repacks an Electron ASAR archive in pure Rust, replacing any entries in `replacements`,
/// recomputing sequential offsets, and recalculating ASAR v2 SHA-256 `integrity` blocks.
pub fn repack_asar(
    src_asar_bytes: &[u8],
    replacements: &HashMap<String, Vec<u8>>,
) -> Result<Vec<u8>, String> {
    let header = parse_asar_header(src_asar_bytes)?;
    let mut new_tree = header.tree.clone();
    let mut payload = Vec::with_capacity(src_asar_bytes.len());

    fn walk_repack(
        node: &mut Value,
        prefix: &str,
        src: &[u8],
        data_offset: usize,
        replacements: &HashMap<String, Vec<u8>>,
        payload: &mut Vec<u8>,
    ) -> Result<(), String> {
        let Some(files_val) = node.get_mut("files") else {
            return Ok(());
        };
        let Some(files_map) = files_val.as_object_mut() else {
            return Ok(());
        };
        let keys: Vec<String> = files_map.keys().cloned().collect();
        for k in keys {
            let inner = if prefix.is_empty() {
                k.clone()
            } else {
                format!("{prefix}/{k}")
            };
            let entry = files_map.get_mut(&k).expect("key exists");
            if entry.get("files").and_then(|c| c.as_object()).is_some() {
                walk_repack(entry, &inner, src, data_offset, replacements, payload)?;
                continue;
            }
            if entry.get("unpacked").and_then(|u| u.as_bool()) == Some(true)
                || entry.get("link").is_some()
            {
                continue;
            }
            let obj = entry
                .as_object_mut()
                .ok_or_else(|| format!("ASAR 条目 {inner} 不是有效对象"))?;
            let orig_size = obj
                .get("size")
                .and_then(|s| s.as_u64())
                .ok_or_else(|| format!("ASAR 条目 {inner} 缺少 size"))?
                as usize;
            let orig_off = obj
                .get("offset")
                .and_then(|o| {
                    o.as_str()
                        .and_then(|s| s.parse::<usize>().ok())
                        .or_else(|| o.as_u64().map(|n| n as usize))
                })
                .ok_or_else(|| format!("ASAR 条目 {inner} 缺少 offset"))?;

            let start = data_offset
                .checked_add(orig_off)
                .ok_or_else(|| "ASAR 原始偏移溢出".to_string())?;
            let end = start
                .checked_add(orig_size)
                .ok_or_else(|| "ASAR 原始长度溢出".to_string())?;
            let orig_slice = src
                .get(start..end)
                .ok_or_else(|| format!("ASAR 条目 {inner} 超出源文件边界"))?;

            let new_bytes: &[u8] = replacements
                .get(&inner)
                .map(|v| v.as_slice())
                .unwrap_or(orig_slice);

            let new_off = payload.len();
            payload.extend_from_slice(new_bytes);

            let block_size = obj
                .get("integrity")
                .and_then(|i| i.get("blockSize"))
                .and_then(|b| b.as_u64())
                .unwrap_or(DEFAULT_BLOCK_SIZE as u64) as usize;
            let had_integrity = obj.contains_key("integrity");
            let updated_integrity = compute_integrity_object(new_bytes, block_size);

            obj.insert("size".to_string(), json!(new_bytes.len()));
            obj.insert("offset".to_string(), Value::String(new_off.to_string()));
            if had_integrity || replacements.contains_key(&inner) {
                obj.insert("integrity".to_string(), updated_integrity);
            }
        }
        Ok(())
    }

    walk_repack(
        &mut new_tree,
        "",
        src_asar_bytes,
        header.data_offset,
        replacements,
        &mut payload,
    )?;

    let mut header_bytes = serialize_asar_header(&new_tree)?;
    header_bytes.extend_from_slice(&payload);
    Ok(header_bytes)
}

/// Builds a valid ASAR archive in memory from `(path, content_bytes)` pairs (primarily for testing).
pub fn build_synthetic_asar(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, String> {
    let mut root_files = Map::new();
    let mut payload = Vec::new();
    for &(path, bytes) in entries {
        let off = payload.len();
        payload.extend_from_slice(bytes);
        let integrity = compute_integrity_object(bytes, DEFAULT_BLOCK_SIZE);
        let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        insert_tree_node(&mut root_files, &parts, bytes.len(), off, integrity);
    }
    let tree = json!({ "files": Value::Object(root_files) });
    let mut out = serialize_asar_header(&tree)?;
    out.extend_from_slice(&payload);
    Ok(out)
}

fn insert_tree_node(
    dir_map: &mut Map<String, Value>,
    parts: &[&str],
    size: usize,
    offset: usize,
    integrity: Value,
) {
    if parts.is_empty() {
        return;
    }
    if parts.len() == 1 {
        dir_map.insert(
            parts[0].to_string(),
            json!({
                "size": size,
                "offset": offset.to_string(),
                "integrity": integrity
            }),
        );
        return;
    }
    let child = dir_map
        .entry(parts[0].to_string())
        .or_insert_with(|| json!({ "files": {} }));
    if let Some(sub) = child.get_mut("files").and_then(|v| v.as_object_mut()) {
        insert_tree_node(sub, &parts[1..], size, offset, integrity);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asar_roundtrip_updates_sizes_offsets_and_integrity_hashes() {
        let orig_json = br#"{
  "file": "File",
  "exit": "Exit"
}"#;
        let orig_html = b"<html><head><title>Hello App</title></head></html>";
        let orig_blob = [1u8, 2, 3, 4, 5];

        let archive = build_synthetic_asar(&[
            ("locales/en.json", orig_json),
            ("index.html", orig_html),
            ("bin/data.bin", &orig_blob),
        ])
        .unwrap();

        let parsed = parse_asar_header(&archive).unwrap();
        assert_eq!(parsed.data_offset % 4, 0);

        let new_json = r#"{
  "file": "文件（已汉化加长文本）",
  "exit": "退出"
}"#
        .as_bytes();
        let mut reps = HashMap::new();
        reps.insert("locales/en.json".to_string(), new_json.to_vec());

        let repacked = repack_asar(&archive, &reps).unwrap();
        let reparsed = parse_asar_header(&repacked).unwrap();

        let en_node = &reparsed.tree["files"]["locales"]["files"]["en.json"];
        assert_eq!(en_node["size"].as_u64(), Some(new_json.len() as u64));
        assert_eq!(
            en_node["integrity"]["hash"].as_str(),
            Some(sha256_hex(new_json).as_str())
        );
        let en_off = en_node["offset"].as_str().unwrap().parse::<usize>().unwrap();
        assert_eq!(
            &repacked[reparsed.data_offset + en_off..reparsed.data_offset + en_off + new_json.len()],
            new_json
        );

        let html_node = &reparsed.tree["files"]["index.html"];
        let html_off = html_node["offset"].as_str().unwrap().parse::<usize>().unwrap();
        assert_eq!(
            &repacked[reparsed.data_offset + html_off..reparsed.data_offset + html_off + orig_html.len()],
            orig_html
        );
        assert_eq!(
            html_node["integrity"]["hash"].as_str(),
            Some(sha256_hex(orig_html).as_str())
        );

        let bin_node = &reparsed.tree["files"]["bin"]["files"]["data.bin"];
        let bin_off = bin_node["offset"].as_str().unwrap().parse::<usize>().unwrap();
        assert_eq!(
            &repacked[reparsed.data_offset + bin_off..reparsed.data_offset + bin_off + orig_blob.len()],
            &orig_blob
        );
    }

    #[test]
    fn electron_fuse_sentinel_detector_handles_v1_and_v2() {
        let mut exe_v2_on = vec![0u8; 64];
        exe_v2_on[10..10 + FUSE_SENTINEL_V2.len()].copy_from_slice(FUSE_SENTINEL_V2);
        exe_v2_on[10 + FUSE_SENTINEL_V2.len()] = 1;
        exe_v2_on[10 + FUSE_SENTINEL_V2.len() + 1] = 9;
        exe_v2_on[10 + FUSE_SENTINEL_V2.len() + 2..10 + FUSE_SENTINEL_V2.len() + 11]
            .copy_from_slice(b"010011011");
        assert_eq!(inspect_fuse_sentinel_in_bytes(&exe_v2_on), Some(true));

        let mut exe_v1_off = vec![0u8; 64];
        exe_v1_off[4..4 + FUSE_SENTINEL_V1.len()].copy_from_slice(FUSE_SENTINEL_V1);
        exe_v1_off[4 + FUSE_SENTINEL_V1.len()] = 1;
        exe_v1_off[4 + FUSE_SENTINEL_V1.len() + 1] = 6;
        exe_v1_off[4 + FUSE_SENTINEL_V1.len() + 2..4 + FUSE_SENTINEL_V1.len() + 8]
            .copy_from_slice(b"000000");
        assert_eq!(inspect_fuse_sentinel_in_bytes(&exe_v1_off), Some(false));
    }
}
