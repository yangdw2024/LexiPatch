use crate::models::ScannedFileInfo;
use crate::parsers::{infer_format, is_supported_extension, parse_content, validate_content};
use crate::pe_scanner::{detect_pe_hook_target, extract_pe_ui_strings};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;
use walkdir::WalkDir;

const SKIP_DIRS: &[&str] = &[
    "node_modules",
    ".git",
    ".transcore_backup",
    "target",
    "__pycache__",
    ".venv",
    "dist",
    "build",
];

pub fn scan_directory(root_dir: &str) -> Result<Vec<ScannedFileInfo>, String> {
    let root = Path::new(root_dir);
    if !root.is_dir() {
        return Err("所选路径不是有效目录".into());
    }

    let mut results = Vec::new();
    let walker = WalkDir::new(root).into_iter().filter_entry(|e| {
        if e.depth() > 0 && e.file_type().is_dir() {
            if let Some(name) = e.file_name().to_str() {
                let lower = name.to_ascii_lowercase();
                if lower.ends_with(".asar.unpacked") {
                    return false;
                }
                return !SKIP_DIRS.iter().any(|s| s.eq_ignore_ascii_case(name));
            }
        }
        true
    });

    for entry in walker.flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower_name = name.to_ascii_lowercase();
        if entry.depth() == 1
            && lower_name.ends_with(".exe")
            && !lower_name.starts_with("unins")
            && !lower_name.starts_with("setup")
            && !lower_name.contains("patcher")
            && !lower_name.contains("汉化补丁")
        {
            if let Ok(meta) = entry.metadata() {
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(path)
                    .to_string_lossy()
                    .replace('\\', "/");
                if let Ok(doc) = crate::rsrc_editor::extract_rsrc_document(path) {
                    if !doc.items.is_empty() {
                        let warning = if doc.has_authenticode {
                            Some("原程序含 Authenticode 数字签名，修改 .rsrc 将使原签名失效（补丁器会自动备份原版并支持一键还原）".to_string())
                        } else {
                            None
                        };
                        results.push(ScannedFileInfo {
                            abs_path: path.to_string_lossy().to_string(),
                            rel_path: rel.clone(),
                            format: "pe_rsrc".to_string(),
                            size_bytes: meta.len(),
                            preview_unit_count: doc.items.len(),
                            status: "translatable".to_string(),
                            error: warning,
                        });
                    }
                }
                if detect_pe_hook_target(path).is_some() {
                    let count = extract_pe_ui_strings(path).map(|v| v.len()).unwrap_or(0);
                    if count > 0 {
                        results.push(ScannedFileInfo {
                            abs_path: path.to_string_lossy().to_string(),
                            rel_path: rel,
                            format: "pe_hook".to_string(),
                            size_bytes: meta.len(),
                            preview_unit_count: count,
                            status: "translatable".to_string(),
                            error: None,
                        });
                    }
                }
            }
            continue;
        }
        if lower_name.ends_with(".asar") {
            if let Ok(meta) = entry.metadata() {
                if meta.len() <= 512 * 1024 * 1024 {
                    if let Ok(asar_entries) = crate::asar::scan_asar_entries(root, path) {
                        results.extend(asar_entries);
                    }
                }
            }
            continue;
        }
        if !is_supported_extension(name) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        // Skip oversized files (> 8 MB)
        if meta.len() > 8 * 1024 * 1024 {
            continue;
        }
        let format = infer_format(name);
        let (preview_unit_count, status, error) = match fs::read_to_string(path) {
            Ok(content) => match validate_content(&content, &format) {
                Ok(()) => {
                    let count = parse_content(&content, &format).len();
                    let status = if count > 0 { "translatable" } else { "empty" };
                    (count, status.to_string(), None)
                }
                Err(e) => (0, "invalid".to_string(), Some(e)),
            },
            Err(e) => (
                0,
                "invalid".to_string(),
                Some(format!("文件读取失败（需要 UTF-8 文本）: {e}")),
            ),
        };
        let rel = path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");

        results.push(ScannedFileInfo {
            abs_path: path.to_string_lossy().to_string(),
            rel_path: rel,
            format,
            size_bytes: meta.len(),
            preview_unit_count,
            status,
            error,
        });
    }

    results.sort_by(|a, b| a.rel_path.cmp(&b.rel_path).then_with(|| a.format.cmp(&b.format)));
    Ok(results)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::path::PathBuf;

    fn scan_fixtures() -> Vec<ScannedFileInfo> {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("tests/fixtures");
        scan_directory(&root.to_string_lossy()).unwrap()
    }

    #[test]
    fn scan_keeps_supported_empty_files_and_nested_paths() {
        let results = scan_fixtures();
        let by_path: HashMap<_, _> = results
            .iter()
            .map(|f| (f.rel_path.as_str(), f.preview_unit_count))
            .collect();

        assert_eq!(results.len(), 11, "supported empty and invalid files must remain visible");
        assert!(!by_path.contains_key("unsupported.txt"));
        assert_eq!(by_path.get("nested/normal.ini"), Some(&3));
        assert_eq!(by_path.get("nested/deep/placeholders.json"), Some(&3));
        assert_eq!(by_path.get("empty.ini"), Some(&0));
        assert_eq!(by_path.get("empty.xml"), Some(&0));
        assert_eq!(by_path.get("invalid.json"), Some(&0));
        assert_eq!(by_path.get("qt_states.ts"), Some(&3));
        assert_eq!(by_path.get("sample.po"), Some(&1));
        assert_eq!(by_path.get("sample.properties"), Some(&2));
        assert_eq!(by_path.get("sample.resx"), Some(&1));
        assert_eq!(by_path.get("sample.toml"), Some(&1));
        assert_eq!(by_path.get("sample.yaml"), Some(&2));

        let empty = results.iter().find(|f| f.rel_path == "empty.ini").unwrap();
        assert_eq!(empty.status, "empty");
        assert_eq!(empty.error, None);
        for rel in ["empty.xml", "invalid.json"] {
            let invalid = results.iter().find(|f| f.rel_path == rel).unwrap();
            assert_eq!(invalid.status, "invalid");
            assert!(invalid.error.is_some());
        }
        for rel in [
            "nested/normal.ini",
            "nested/deep/placeholders.json",
            "qt_states.ts",
            "sample.po",
            "sample.properties",
            "sample.resx",
            "sample.toml",
            "sample.yaml",
        ] {
            let translatable = results.iter().find(|f| f.rel_path == rel).unwrap();
            assert_eq!(translatable.status, "translatable");
            assert_eq!(translatable.error, None);
        }
    }

    #[test]
    #[ignore = "requires the local isolated G1 VESTA copy"]
    fn isolated_vesta_is_visible_but_has_no_translatable_units() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("build/g1-sandbox/VESTA-win64");
        let results = scan_directory(&root.to_string_lossy()).unwrap();
        assert_eq!(results.len(), 5);
        assert!(results.iter().all(|f| f.status == "empty" && f.preview_unit_count == 0));
    }

    #[test]
    #[ignore = "requires the local isolated G1 QtGrace copy"]
    fn isolated_qtgrace_ts_contains_real_translatable_units() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("build/g1-sandbox/QtGrace_v027_Win7_64bit/src");
        let results = scan_directory(&root.to_string_lossy()).unwrap();
        let ts = results
            .iter()
            .find(|f| f.rel_path == "qt_grace_zh_CN.ts")
            .unwrap();
        assert_eq!(ts.status, "translatable");
        assert_eq!(ts.preview_unit_count, 3775);
    }
}
