use crate::db::DbState;
use crate::models::{PatchBuild, Project, ResourceFile, TranslationUnit};
use crate::parsers::patch_content;
use crate::scanner::sha256_hex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use tauri::{AppHandle, Manager};
use uuid::Uuid;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

const MAGIC: &[u8; 8] = b"TCPATCH2";

#[derive(Debug, Serialize, Deserialize)]
struct PatchFileEntry {
    target_path: String,
    original_sha256: Option<String>,
    patched_sha256: String,
    unit_count: usize,
}

#[derive(Debug, Serialize, Deserialize)]
struct PatchManifest {
    patch_id: String,
    project_name: String,
    software_name: String,
    version: String,
    author: String,
    note: String,
    exe_name: Option<String>,
    default_paths: Vec<String>,
    created_at: String,
    files: Vec<PatchFileEntry>,
}

fn find_bundled_asset(
    app: Option<&AppHandle>,
    resource_names: &[&str],
    target_rel_paths: &[&str],
) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(app) = app {
        if let Ok(res_dir) = app.path().resource_dir() {
            for name in resource_names {
                candidates.push(res_dir.join(name));
                candidates.push(res_dir.join("resources").join(name));
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let is_deps = dir
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("deps"));
            if !is_deps {
                for name in resource_names {
                    candidates.push(dir.join(name));
                    candidates.push(dir.join("resources").join(name));
                }
            }
        }
        for anc in exe.ancestors().skip(1).take(4) {
            for name in resource_names {
                candidates.push(anc.join("resources").join(name));
                candidates.push(anc.join("src-tauri").join("resources").join(name));
            }
            for rel in target_rel_paths {
                candidates.push(anc.join(rel));
            }
        }
    }
    for name in resource_names {
        candidates.push(PathBuf::from("resources").join(name));
        candidates.push(PathBuf::from("src-tauri/resources").join(name));
    }
    for rel in target_rel_paths {
        candidates.push(PathBuf::from("target").join(rel));
        candidates.push(PathBuf::from("../target").join(rel));
    }
    candidates.into_iter().find(|p| p.is_file())
}

fn locate_patcher_stub(app: Option<&AppHandle>) -> Result<PathBuf, String> {
    find_bundled_asset(
        app,
        &["patcher-stub.exe"],
        &["release/transcore-patcher.exe", "debug/transcore-patcher.exe"],
    )
    .ok_or_else(|| "未找到独立补丁引导器 (patcher-stub.exe)，请先编译 patcher-stub。".into())
}

fn locate_hook_dll(app: Option<&AppHandle>, arch: &str) -> Result<PathBuf, String> {
    let is_x86 = arch.eq_ignore_ascii_case("x86");
    let (names, target_rels): (&[&str], &[&str]) = if is_x86 {
        (
            &["lexipatch_hook_x86.dll"],
            &[
                "i686-pc-windows-msvc/release/lexipatch_hook.dll",
                "i686-pc-windows-msvc/debug/lexipatch_hook.dll",
            ],
        )
    } else {
        (
            &["lexipatch_hook.dll", "lexipatch_hook_x64.dll"],
            &[
                "release/lexipatch_hook.dll",
                "debug/lexipatch_hook.dll",
                "x86_64-pc-windows-msvc/release/lexipatch_hook.dll",
            ],
        )
    };
    find_bundled_asset(app, names, target_rels).ok_or_else(|| {
        format!(
            "未找到 {} 运行时汉化代理库 ({})，请先编译 lexipatch-hook。",
            if is_x86 { "x86 (32位)" } else { "x64 (64位)" },
            names[0]
        )
    })
}

fn extract_pe_hook_proxy_dll(raw_content: &str) -> String {
    serde_json::from_str::<serde_json::Value>(raw_content)
        .ok()
        .and_then(|v| v.get("proxy_dll")?.as_str().map(|s| s.to_string()))
        .unwrap_or_else(|| "msimg32.dll".to_string())
}

fn extract_pe_hook_arch(raw_content: &str) -> String {
    serde_json::from_str::<serde_json::Value>(raw_content)
        .ok()
        .and_then(|v| v.get("arch")?.as_str().map(|s| s.to_string()))
        .unwrap_or_else(|| "x64".to_string())
}

fn extract_pe_rsrc_binary_sha256(raw_content: &str) -> Option<String> {
    serde_json::from_str::<crate::rsrc_editor::PeRsrcDocument>(raw_content)
        .ok()
        .map(|d| d.binary_sha256)
        .filter(|h| !h.is_empty())
}

fn find_lrelease() -> Option<PathBuf> {
    if let Ok(out) = std::process::Command::new("where").arg("lrelease").output() {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout);
            if let Some(first) = s.lines().next() {
                let p = PathBuf::from(first.trim());
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    for drive in ["D:\\Qt", "C:\\Qt"] {
        let base = Path::new(drive);
        if let Ok(entries) = fs::read_dir(base) {
            for e in entries.flatten() {
                let p = e.path();
                if let Ok(kits) = fs::read_dir(&p) {
                    for k in kits.flatten() {
                        let cand = k.path().join("bin").join("lrelease.exe");
                        if cand.is_file() {
                            return Some(cand);
                        }
                    }
                }
            }
        }
    }
    None
}

fn resolve_source_binary_path(
    project: &Project,
    rel_path: &str,
    recorded_abs: Option<&str>,
) -> Result<PathBuf, String> {
    if let Some(dir) = project.source_dir.as_deref() {
        let candidate = Path::new(dir).join(rel_path);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    if let Some(abs) = recorded_abs {
        let candidate = PathBuf::from(abs);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    Err(format!(
        "未找到 {} 对应的原始二进制文件，无法打包写回补丁。",
        rel_path
    ))
}

fn render_output_bytes(
    project: &Project,
    file: &ResourceFile,
    units: &[TranslationUnit],
) -> Result<Vec<u8>, String> {
    let patched_str = patch_content(&file.raw_content, &file.format, units);
    if file.format == "pe_rsrc" {
        let doc: crate::rsrc_editor::PeRsrcDocument = serde_json::from_str(&patched_str)
            .map_err(|e| format!("解析 .rsrc 翻译清单失败: {e}"))?;
        let src_exe = resolve_source_binary_path(
            project,
            &file.rel_path,
            doc.source_exe_path.as_deref(),
        )?;
        if !doc.binary_sha256.is_empty() {
            let disk_bytes = fs::read(&src_exe)
                .map_err(|e| format!("读取原始 PE 文件 {} 失败: {e}", src_exe.display()))?;
            let actual_hash = sha256_hex(&disk_bytes);
            if actual_hash != doc.binary_sha256 {
                return Err(format!(
                    "原始 PE 文件 {} 校验和不匹配（可能已被修改），已阻止写回 .rsrc。",
                    file.rel_path
                ));
            }
        }
        let patches: HashMap<String, String> = doc.entries.into_iter().collect();
        return crate::rsrc_editor::apply_rsrc_patches_to_exe(&src_exe, &patches);
    }
    if file.format == "ts" && file.target_rel_path.to_ascii_lowercase().ends_with(".qm") {
        let lrelease = find_lrelease().ok_or_else(|| {
            "目标路径为 Qt .qm 二进制文件，但未在系统 PATH 或 C:/D:\\Qt 中找到 lrelease.exe".to_string()
        })?;
        let tmp = std::env::temp_dir();
        let uid = Uuid::new_v4().simple().to_string();
        let ts_path = tmp.join(format!("lexipatch_{uid}.ts"));
        let qm_path = tmp.join(format!("lexipatch_{uid}.qm"));
        fs::write(&ts_path, patched_str.as_bytes()).map_err(|e| e.to_string())?;
        let out = std::process::Command::new(&lrelease)
            .arg(&ts_path)
            .arg("-qm")
            .arg(&qm_path)
            .output()
            .map_err(|e| format!("调用 lrelease 失败: {e}"))?;
        let _ = fs::remove_file(&ts_path);
        if !out.status.success() {
            let _ = fs::remove_file(&qm_path);
            return Err(format!(
                "lrelease 编译 .qm 失败: {}",
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        let bytes = fs::read(&qm_path).map_err(|e| e.to_string())?;
        let _ = fs::remove_file(&qm_path);
        return Ok(bytes);
    }
    Ok(patched_str.into_bytes())
}

fn group_units(units: &[TranslationUnit]) -> HashMap<String, Vec<TranslationUnit>> {
    let mut map: HashMap<String, Vec<TranslationUnit>> = HashMap::new();
    for u in units {
        map.entry(u.file_id.clone()).or_default().push(u.clone());
    }
    map
}

struct RenderedPatchFile<'a> {
    file: &'a ResourceFile,
    target_path: String,
    original_sha256: Option<String>,
    bytes: Vec<u8>,
    unit_count: usize,
}

fn render_effective_files<'a>(
    project: &Project,
    files: &'a [ResourceFile],
    by_file: &HashMap<String, Vec<TranslationUnit>>,
) -> Result<Vec<RenderedPatchFile<'a>>, String> {
    let mut rendered = Vec::new();
    let mut asar_groups: std::collections::BTreeMap<
        String,
        Vec<(&'a ResourceFile, crate::asar::AsarEntryManifest, usize)>,
    > = std::collections::BTreeMap::new();

    for file in files {
        let file_units = by_file.get(&file.id).map(|v| v.as_slice()).unwrap_or(&[]);
        let has_effective_translation = file_units
            .iter()
            .any(|u| !u.target.trim().is_empty() && u.target != u.source);
        if !has_effective_translation {
            continue;
        }
        if file.format == "electron_asar" {
            let orig_manifest: crate::asar::AsarEntryManifest =
                serde_json::from_str(&file.raw_content)
                    .map_err(|e| format!("解析 ASAR 原始清单失败: {e}"))?;
            let patched_str = patch_content(&file.raw_content, &file.format, file_units);
            let patched_manifest: crate::asar::AsarEntryManifest =
                serde_json::from_str(&patched_str)
                    .map_err(|e| format!("解析 ASAR 翻译清单失败: {e}"))?;
            if patched_manifest.raw_inner_content != orig_manifest.raw_inner_content {
                let target_norm = if patched_manifest.asar_rel_path.is_empty() {
                    file.target_rel_path.replace('\\', "/")
                } else {
                    patched_manifest.asar_rel_path.replace('\\', "/")
                };
                asar_groups.entry(target_norm).or_default().push((
                    file,
                    patched_manifest,
                    file_units.len(),
                ));
            }
            continue;
        }
        let bytes = render_output_bytes(project, file, file_units)?;
        let is_binary_conversion = (file.format == "ts"
            && file.target_rel_path.to_ascii_lowercase().ends_with(".qm"))
            || file.format == "pe_rsrc";
        if is_binary_conversion || bytes.as_slice() != file.raw_content.as_bytes() {
            let original_sha256 = if file.format == "pe_hook" {
                None
            } else if file.format == "pe_rsrc" {
                extract_pe_rsrc_binary_sha256(&file.raw_content)
            } else {
                Some(file.original_sha256.clone())
            };
            rendered.push(RenderedPatchFile {
                file,
                target_path: file.target_rel_path.replace('\\', "/"),
                original_sha256,
                bytes,
                unit_count: file_units.len(),
            });
        }
    }

    for (target_path, group) in asar_groups {
        let first_manifest = &group[0].1;
        let expected_hash = first_manifest.binary_sha256.clone();
        let src_asar = resolve_source_binary_path(
            project,
            &target_path,
            first_manifest.source_asar_path.as_deref(),
        )?;
        let src_bytes = fs::read(&src_asar)
            .map_err(|e| format!("读取原始 ASAR 文件 {} 失败: {e}", src_asar.display()))?;
        if !expected_hash.is_empty() && sha256_hex(&src_bytes) != expected_hash {
            return Err(format!(
                "原始 ASAR 文件 {} 校验和不匹配（可能已被修改），已阻止重打包。",
                target_path
            ));
        }
        let mut replacements = HashMap::with_capacity(group.len());
        let mut total_units = 0usize;
        for (_, manifest, ucount) in &group {
            replacements.insert(
                manifest.inner_path.clone(),
                manifest.raw_inner_content.as_bytes().to_vec(),
            );
            total_units += *ucount;
        }
        let repacked = crate::asar::repack_asar(&src_bytes, &replacements)?;
        rendered.push(RenderedPatchFile {
            file: group[0].0,
            target_path,
            original_sha256: if expected_hash.is_empty() {
                None
            } else {
                Some(expected_hash)
            },
            bytes: repacked,
            unit_count: total_units,
        });
    }

    if rendered.is_empty() {
        return Err("项目没有任何实际翻译变更，已阻止生成空补丁。".into());
    }
    Ok(rendered)
}

pub fn build_exe_patcher(
    app: &AppHandle,
    db: &DbState,
    project_id: &str,
    version: &str,
    author: &str,
    note: &str,
    output_path: &str,
) -> Result<PatchBuild, String> {
    build_exe_patcher_inner(Some(app), db, project_id, version, author, note, output_path)
}

pub fn build_exe_patcher_standalone(
    db: &DbState,
    project_id: &str,
    version: &str,
    author: &str,
    note: &str,
    output_path: &str,
) -> Result<PatchBuild, String> {
    build_exe_patcher_inner(None, db, project_id, version, author, note, output_path)
}

fn build_exe_patcher_inner(
    app: Option<&AppHandle>,
    db: &DbState,
    project_id: &str,
    version: &str,
    author: &str,
    note: &str,
    output_path: &str,
) -> Result<PatchBuild, String> {
    let project: Project = db
        .get_project(project_id)?
        .ok_or_else(|| "项目不存在".to_string())?;
    let files: Vec<ResourceFile> = db.list_files(project_id)?;
    if files.is_empty() {
        return Err("当前项目没有任何资源文件，无法生成补丁。".into());
    }
    let units = db.list_units(project_id, None)?;
    let by_file = group_units(&units);
    let rendered_files = render_effective_files(&project, &files, &by_file)?;
    let unit_count = rendered_files.iter().map(|f| f.unit_count).sum::<usize>() as i64;

    let stub_path = locate_patcher_stub(app)?;
    let stub_bytes = fs::read(&stub_path).map_err(|e| format!("读取补丁引导器失败: {e}"))?;

    let patch_id = format!("patch_{}", &Uuid::new_v4().simple().to_string()[..10]);
    let created_at_str = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();

    let mut zip_buf = Cursor::new(Vec::new());
    let mut manifest_files = Vec::new();
    {
        let mut zip = ZipWriter::new(&mut zip_buf);
        let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

        for rendered in &rendered_files {
            let file = rendered.file;
            let patched_bytes = rendered.bytes.as_slice();
            let patched_hash = sha256_hex(patched_bytes);

            let target_norm = rendered.target_path.clone();
            let zip_entry_name = format!("files/{}", target_norm);
            zip.start_file(&zip_entry_name, opts)
                .map_err(|e| e.to_string())?;
            zip.write_all(patched_bytes).map_err(|e| e.to_string())?;

            let is_pe_hook = file.format == "pe_hook";
            manifest_files.push(PatchFileEntry {
                target_path: target_norm.clone(),
                original_sha256: rendered.original_sha256.clone(),
                patched_sha256: patched_hash,
                unit_count: rendered.unit_count,
            });

            if is_pe_hook {
                let arch = extract_pe_hook_arch(&file.raw_content);
                let hook_dll_path = locate_hook_dll(app, &arch)?;
                let hook_bytes = fs::read(&hook_dll_path)
                    .map_err(|e| format!("读取运行时汉化代理库失败: {e}"))?;
                let proxy_name = extract_pe_hook_proxy_dll(&file.raw_content);
                let proxy_target = match target_norm.rsplit_once('/') {
                    Some((dir, _)) => format!("{}/{}", dir, proxy_name),
                    None => proxy_name,
                };
                let proxy_zip_name = format!("files/{}", proxy_target);
                zip.start_file(&proxy_zip_name, opts)
                    .map_err(|e| e.to_string())?;
                zip.write_all(&hook_bytes).map_err(|e| e.to_string())?;
                manifest_files.push(PatchFileEntry {
                    target_path: proxy_target,
                    original_sha256: None,
                    patched_sha256: sha256_hex(&hook_bytes),
                    unit_count: 0,
                });
            }
        }

        let manifest = PatchManifest {
            patch_id: patch_id.clone(),
            project_name: project.name.clone(),
            software_name: project.software.clone(),
            version: version.to_string(),
            author: author.to_string(),
            note: note.to_string(),
            exe_name: project.exe_name.clone(),
            default_paths: project.default_paths.clone(),
            created_at: created_at_str,
            files: manifest_files,
        };
        let manifest_json = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
        zip.start_file("patch_manifest.json", opts)
            .map_err(|e| e.to_string())?;
        zip.write_all(manifest_json.as_bytes())
            .map_err(|e| e.to_string())?;
        zip.finish().map_err(|e| e.to_string())?;
    }

    let payload = zip_buf.into_inner();
    let payload_len = payload.len() as u64;

    let out_p = Path::new(output_path);
    if let Some(parent) = out_p.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut out_file = fs::File::create(out_p).map_err(|e| format!("写入 .exe 失败: {e}"))?;
    out_file.write_all(&stub_bytes).map_err(|e| e.to_string())?;
    out_file.write_all(&payload).map_err(|e| e.to_string())?;
    out_file
        .write_all(&payload_len.to_le_bytes())
        .map_err(|e| e.to_string())?;
    out_file.write_all(MAGIC).map_err(|e| e.to_string())?;

    let build = PatchBuild {
        id: patch_id,
        project_id: project_id.to_string(),
        version: version.to_string(),
        build_type: "exe".into(),
        output_path: output_path.to_string(),
        file_count: rendered_files.len() as i64,
        unit_count,
        note: note.to_string(),
        created_at: chrono::Utc::now().timestamp_millis(),
    };
    db.record_patch_build(build.clone())?;
    Ok(build)
}

pub fn build_zip_package(
    db: &DbState,
    project_id: &str,
    version: &str,
    note: &str,
    output_path: &str,
) -> Result<PatchBuild, String> {
    let project: Project = db
        .get_project(project_id)?
        .ok_or_else(|| "项目不存在".to_string())?;
    let files = db.list_files(project_id)?;
    if files.is_empty() {
        return Err("当前项目没有任何资源文件，无法打包。".into());
    }
    let units = db.list_units(project_id, None)?;
    let by_file = group_units(&units);
    let rendered_files = render_effective_files(&project, &files, &by_file)?;
    let unit_count = rendered_files.iter().map(|f| f.unit_count).sum::<usize>() as i64;

    let out_p = Path::new(output_path);
    if let Some(parent) = out_p.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let f = fs::File::create(out_p).map_err(|e| format!("创建 ZIP 失败: {e}"))?;
    let mut zip = ZipWriter::new(f);
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    for rendered in &rendered_files {
        let file = rendered.file;
        let target_norm = rendered.target_path.clone();
        let entry_path = format!("localized/{}", target_norm);
        zip.start_file(&entry_path, opts).map_err(|e| e.to_string())?;
        zip.write_all(&rendered.bytes)
            .map_err(|e| e.to_string())?;

        if file.format == "pe_hook" {
            let arch = extract_pe_hook_arch(&file.raw_content);
            let hook_dll_path = locate_hook_dll(None, &arch)?;
            let hook_bytes = fs::read(&hook_dll_path)
                .map_err(|e| format!("读取运行时汉化代理库失败: {e}"))?;
            let proxy_name = extract_pe_hook_proxy_dll(&file.raw_content);
            let proxy_target = match target_norm.rsplit_once('/') {
                Some((dir, _)) => format!("{}/{}", dir, proxy_name),
                None => proxy_name,
            };
            let proxy_entry = format!("localized/{}", proxy_target);
            zip.start_file(&proxy_entry, opts)
                .map_err(|e| e.to_string())?;
            zip.write_all(&hook_bytes).map_err(|e| e.to_string())?;
        }
    }

    let translated = units.iter().filter(|u| !u.target.trim().is_empty()).count();
    let readme = format!(
        "{} ({}) 汉化包\n版本: {}\n文件数: {}\n词条数: {} (已翻译 {})\n说明: {}\n\n将 localized/ 目录内文件覆盖至软件安装目录即可。\n由 译铸 LexiPatch v2.0 生成。",
        project.name, project.software, version, rendered_files.len(), unit_count, translated, note
    );
    zip.start_file("README.txt", opts).map_err(|e| e.to_string())?;
    zip.write_all(readme.as_bytes()).map_err(|e| e.to_string())?;
    zip.finish().map_err(|e| e.to_string())?;

    let build = PatchBuild {
        id: format!("zip_{}", &Uuid::new_v4().simple().to_string()[..10]),
        project_id: project_id.to_string(),
        version: version.to_string(),
        build_type: "zip".into(),
        output_path: output_path.to_string(),
        file_count: rendered_files.len() as i64,
        unit_count,
        note: note.to_string(),
        created_at: chrono::Utc::now().timestamp_millis(),
    };
    db.record_patch_build(build.clone())?;
    Ok(build)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::init_db;

    struct TestProject {
        root: PathBuf,
        db: DbState,
        project_id: String,
    }

    impl TestProject {
        fn new(raw_content: &str) -> Self {
            let root = std::env::temp_dir().join(format!("lexipatch_packager_{}", Uuid::new_v4().simple()));
            fs::create_dir_all(&root).unwrap();
            let db = init_db(&root.join("test.db")).unwrap();
            let project = db
                .create_project(
                    "Fixture".into(),
                    "Fixture".into(),
                    "1.0.0".into(),
                    None,
                    None,
                    vec![],
                    String::new(),
                )
                .unwrap();
            db.add_resource_file(&project.id, "app.ini", "app.ini", "ini", raw_content)
                .unwrap();
            Self {
                root,
                db,
                project_id: project.id,
            }
        }

        fn output(&self) -> String {
            self.root.join("patch.zip").to_string_lossy().to_string()
        }
    }

    impl Drop for TestProject {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn zip_rejects_project_without_translation_units() {
        let case = TestProject::new("; no translatable values\n[empty]\nblank =\n");
        let result = build_zip_package(&case.db, &case.project_id, "1.0.0", "", &case.output());
        assert!(result.is_err(), "an empty project must not produce a patch");
        assert!(!case.root.join("patch.zip").exists());
    }

    #[test]
    fn zip_rejects_targets_that_do_not_change_source_content() {
        let case = TestProject::new("[menu]\nfile = File\n");
        let units = case.db.list_units(&case.project_id, None).unwrap();
        case.db.update_unit(&units[0].id, "File", "translated").unwrap();

        let result = build_zip_package(&case.db, &case.project_id, "1.0.0", "", &case.output());
        assert!(result.is_err(), "source-identical output must not produce a patch");
        assert!(!case.root.join("patch.zip").exists());
    }

    #[test]
    fn zip_accepts_a_real_translation_change() {
        let case = TestProject::new("; keep\n[menu]\nfile = File\n");
        let units = case.db.list_units(&case.project_id, None).unwrap();
        case.db.update_unit(&units[0].id, "文件", "translated").unwrap();

        let output = case.output();
        let result = build_zip_package(&case.db, &case.project_id, "1.0.0", "", &output);
        assert!(result.is_ok(), "real translation failed: {:?}", result.err());
        assert!(case.root.join("patch.zip").is_file());
    }

    #[test]
    fn zip_packages_pe_hook_with_proxy_dll_and_dictionary() {
        let root = std::env::temp_dir().join(format!("lexipatch_pehook_{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&root).unwrap();
        let db = init_db(&root.join("test.db")).unwrap();
        let project = db
            .create_project(
                "VESTA Hook".into(),
                "VESTA".into(),
                "3.5.8".into(),
                None,
                Some("VESTA.exe".into()),
                vec![],
                String::new(),
            )
            .unwrap();
        let raw = serde_json::json!({
            "version": 1,
            "mode": "translate",
            "capture_untranslated": false,
            "proxy_dll": "msimg32.dll",
            "entries": { "&File": "&File", "Properties...": "Properties..." }
        })
        .to_string();
        db.add_resource_file(&project.id, "VESTA.exe", "lexipatch_l10n.json", "pe_hook", &raw)
            .unwrap();
        let units = db.list_units(&project.id, None).unwrap();
        for u in &units {
            let tr = if u.key_path == "&File" { "文件(&F)" } else { "属性..." };
            db.update_unit(&u.id, tr, "translated").unwrap();
        }
        let output = root.join("vesta_patch.zip");
        let res = build_zip_package(&db, &project.id, "1.0.0", "pe_hook test", &output.to_string_lossy());
        assert!(res.is_ok(), "pe_hook zip packaging failed: {:?}", res.err());
        let file = fs::File::open(&output).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        assert!(archive.by_name("localized/lexipatch_l10n.json").is_ok());
        assert!(archive.by_name("localized/msimg32.dll").is_ok());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn zip_packages_x86_pe_hook_with_x86_proxy_dll() {
        let root = std::env::temp_dir().join(format!("lexipatch_pehook_x86_{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&root).unwrap();
        let db = init_db(&root.join("test.db")).unwrap();
        let project = db
            .create_project(
                "G16W Hook".into(),
                "G16W".into(),
                "A.03".into(),
                None,
                Some("g16w.exe".into()),
                vec![],
                String::new(),
            )
            .unwrap();
        let raw = serde_json::json!({
            "version": 1,
            "mode": "translate",
            "capture_untranslated": false,
            "arch": "x86",
            "proxy_dll": "version.dll",
            "entries": { "&File": "&File" }
        })
        .to_string();
        db.add_resource_file(&project.id, "g16w.exe", "lexipatch_l10n.json", "pe_hook", &raw)
            .unwrap();
        let units = db.list_units(&project.id, None).unwrap();
        db.update_unit(&units[0].id, "文件(&F)", "translated").unwrap();

        let output = root.join("g16w_patch.zip");
        let res = build_zip_package(&db, &project.id, "1.0.0", "x86 hook test", &output.to_string_lossy());
        assert!(res.is_ok(), "x86 pe_hook zip packaging failed: {:?}", res.err());
        let file = fs::File::open(&output).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        assert!(archive.by_name("localized/lexipatch_l10n.json").is_ok());
        let mut dll_entry = archive.by_name("localized/version.dll").unwrap();
        let mut dll_bytes = Vec::new();
        std::io::Read::read_to_end(&mut dll_entry, &mut dll_bytes).unwrap();
        let headers = crate::pe_scanner::parse_pe_headers(&dll_bytes).unwrap();
        assert_eq!(headers.arch, "x86", "bundled x86 proxy DLL must be 32-bit PE32");
        drop(dll_entry);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore = "requires local isolated build/sandbox_g16w copy"]
    fn e2e_sandbox_g16w_rsrc_and_x86_hook() {
        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
        let sandbox = repo_root.join("build/sandbox_g16w");
        assert!(sandbox.join("g16w.exe").is_file(), "missing build/sandbox_g16w/g16w.exe");

        let scanned = crate::scanner::scan_directory(&sandbox.to_string_lossy()).unwrap();
        let rsrc_info = scanned
            .iter()
            .find(|f| f.rel_path == "g16w.exe" && f.format == "pe_rsrc")
            .expect("g16w.exe should scan as pe_rsrc");
        let hook_info = scanned
            .iter()
            .find(|f| f.rel_path == "g16w.exe" && f.format == "pe_hook")
            .expect("g16w.exe should scan as pe_hook");
        println!(
            "G16W scanned: pe_rsrc={} units, pe_hook={} units",
            rsrc_info.preview_unit_count, hook_info.preview_unit_count
        );
        assert!(rsrc_info.preview_unit_count > 20);
        assert!(hook_info.preview_unit_count > 20);

        let orig_exe_hash = sha256_hex(&fs::read(sandbox.join("g16w.exe")).unwrap());

        let work = std::env::temp_dir().join(format!("lexipatch_g16w_e2e_{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&work).unwrap();
        let db = init_db(&work.join("test.db")).unwrap();
        let project = db
            .create_project(
                "G16W E2E".into(),
                "Gaussian 16W".into(),
                "A.03".into(),
                Some(sandbox.to_string_lossy().to_string()),
                Some("g16w.exe".into()),
                vec![],
                String::new(),
            )
            .unwrap();

        let mut rsrc_file_id = String::new();
        let mut hook_file_id = String::new();
        for info in [rsrc_info, hook_info] {
            let input = crate::commands::ImportFileInput {
                abs_path: Some(info.abs_path.clone()),
                rel_path: info.rel_path.clone(),
                target_rel_path: None,
                format: Some(info.format.clone()),
                raw_content: None,
            };
            let (fmt, content, target) = crate::commands::prepare_import_file(&input).unwrap();
            let rf = db
                .add_resource_file(&project.id, &input.rel_path, &target, &fmt, &content)
                .unwrap();
            if fmt == "pe_rsrc" {
                rsrc_file_id = rf.id;
            } else {
                hook_file_id = rf.id;
            }
        }

        let dict: HashMap<&str, &str> = HashMap::from([
            ("&File", "文件(&F)"),
            ("&New\tCtrl+N", "新建(&N)\tCtrl+N"),
            ("&Open...\tCtrl+O", "打开(&O)...\tCtrl+O"),
            ("&Save\tCtrl+S", "保存(&S)\tCtrl+S"),
            ("&Preferences...", "首选项(&P)..."),
            ("E&xit", "退出(&X)"),
            ("&Edit", "编辑(&E)"),
            ("&Utilities", "实用工具(&U)"),
            ("&Process", "运行计算(&P)"),
            ("&Batch...", "批处理(&B)..."),
            ("&View", "视图(&V)"),
            ("&Help", "帮助(&H)"),
            ("&About Gaussian...", "关于 Gaussian(&A)..."),
            ("Gaussian 16", "Gaussian 16 中文版"),
            ("Gaussian 16 Revision A.03 WIN64", "Gaussian 16 Revision A.03 中文测试版"),
            ("Gaussian 16 Revision A.03 WIN32", "Gaussian 16 Revision A.03 中文测试版"),
            ("About Gaussian 16", "关于 Gaussian 16"),
            ("About...", "关于 Gaussian 16..."),
            ("&Ok", "确定(&O)"),
            ("Registered To:", "注册用户:"),
            ("Version 1.1", "版本 1.1"),
            ("Single User License", "单用户授权许可"),
            ("Batch Data:", "批处理数据:"),
            ("Processing:", "正在处理:"),
            ("Active Job:", "当前任务:"),
            ("Output File:", "输出文件:"),
            ("Run Progress:", "运行进度:"),
            ("OK", "确定"),
            ("Cancel", "取消"),
            ("Ready", "就绪"),
            ("New", "新建"),
            ("Open", "打开"),
            ("Run", "运行"),
            ("Pause", "暂停"),
            ("Kill", "终止"),
            ("Processing Complete", "计算完成"),
            ("Processing Aborted", "计算已中止"),
        ]);

        let units = db.list_units(&project.id, None).unwrap();
        let mut rsrc_hits = 0usize;
        let mut hook_hits = 0usize;
        for u in &units {
            if let Some(&zh) = dict.get(u.source.as_str()) {
                db.update_unit(&u.id, zh, "translated").unwrap();
                if u.file_id == rsrc_file_id {
                    rsrc_hits += 1;
                } else if u.file_id == hook_file_id {
                    hook_hits += 1;
                }
            }
        }
        println!("Applied dictionary hits: rsrc={rsrc_hits}, hook={hook_hits}");
        assert!(rsrc_hits >= 10);
        assert!(hook_hits >= 1);

        let patcher_path = std::env::var("LEXIPATCH_SAVE_PATCHER")
            .map(PathBuf::from)
            .unwrap_or_else(|_| work.join("g16w_patcher.exe"));
        build_exe_patcher_standalone(
            &db,
            &project.id,
            "1.0.0-e2e",
            "LexiPatch",
            "G16W x86 + rsrc E2E",
            &patcher_path.to_string_lossy(),
        )
        .unwrap();
        assert!(patcher_path.is_file());

        let status = std::process::Command::new(&patcher_path)
            .arg("--install")
            .arg(&sandbox)
            .status()
            .unwrap();
        assert!(status.success(), "patcher --install failed: {:?}", status.code());

        // Verify .rsrc patched g16w.exe + x86 version.dll
        let patched_doc = crate::rsrc_editor::extract_rsrc_document(&sandbox.join("g16w.exe")).unwrap();
        assert!(
            patched_doc.items.iter().any(|it| it.text == "文件(&F)"),
            "RT_MENU should now contain translated 文件(&F)"
        );
        let dll_headers = crate::pe_scanner::parse_pe_headers(&fs::read(sandbox.join("version.dll")).unwrap()).unwrap();
        assert_eq!(dll_headers.arch, "x86");

        if std::env::var("LEXIPATCH_KEEP_PATCHED").as_deref() != Ok("1") {
            let restore_status = std::process::Command::new(&patcher_path)
                .arg("--restore")
                .arg(&sandbox)
                .status()
                .unwrap();
            assert!(restore_status.success(), "patcher --restore failed");
            assert_eq!(sha256_hex(&fs::read(sandbox.join("g16w.exe")).unwrap()), orig_exe_hash);
            assert!(!sandbox.join("version.dll").exists());
            assert!(!sandbox.join("lexipatch_l10n.json").exists());
        }
        let _ = fs::remove_dir_all(&work);
    }

    fn run_qt_pe_hook_sandbox(
        sandbox_rel: &str,
        exe_rel: &str,
        expected_proxy: &str,
        save_env_key: &str,
        dict: HashMap<&str, &str>,
    ) {
        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
        let sandbox = repo_root.join(sandbox_rel);
        assert!(sandbox.join(exe_rel).is_file(), "missing {}", sandbox.join(exe_rel).display());

        let scanned = crate::scanner::scan_directory(&sandbox.to_string_lossy()).unwrap();
        let hook_info = scanned
            .iter()
            .find(|f| f.rel_path == exe_rel && f.format == "pe_hook")
            .expect("target exe should scan as pe_hook");
        println!(
            "{exe_rel} scanned: pe_hook={} units",
            hook_info.preview_unit_count
        );
        assert!(hook_info.preview_unit_count > 50);

        let work = std::env::temp_dir().join(format!("lexipatch_qt_e2e_{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&work).unwrap();
        let db = init_db(&work.join("test.db")).unwrap();
        let project = db
            .create_project(
                format!("{exe_rel} Qt E2E"),
                exe_rel.to_string(),
                "1.0".into(),
                Some(sandbox.to_string_lossy().to_string()),
                Some(exe_rel.to_string()),
                vec![],
                String::new(),
            )
            .unwrap();

        let input = crate::commands::ImportFileInput {
            abs_path: Some(hook_info.abs_path.clone()),
            rel_path: hook_info.rel_path.clone(),
            target_rel_path: None,
            format: Some(hook_info.format.clone()),
            raw_content: None,
        };
        let (fmt, content, target) = crate::commands::prepare_import_file(&input).unwrap();
        assert_eq!(fmt, "pe_hook");
        assert!(content.contains(expected_proxy), "expected proxy {expected_proxy} in {exe_rel}");
        db.add_resource_file(&project.id, &input.rel_path, &target, &fmt, &content)
            .unwrap();

        let units = db.list_units(&project.id, None).unwrap();
        let mut hits = 0usize;
        for u in &units {
            if let Some(&zh) = dict.get(u.source.as_str()) {
                db.update_unit(&u.id, zh, "translated").unwrap();
                hits += 1;
            }
        }
        println!("{exe_rel} applied dictionary hits: {hits}");
        assert!(hits >= 5, "expected >= 5 dictionary hits on {exe_rel}, got {hits}");

        let patcher_path = std::env::var(save_env_key)
            .map(PathBuf::from)
            .unwrap_or_else(|_| work.join("qt_patcher.exe"));
        build_exe_patcher_standalone(
            &db,
            &project.id,
            "1.0.0-e2e",
            "LexiPatch",
            "Qt E2E",
            &patcher_path.to_string_lossy(),
        )
        .unwrap();

        let status = std::process::Command::new(&patcher_path)
            .arg("--install")
            .arg(&sandbox)
            .status()
            .unwrap();
        assert!(status.success(), "patcher --install failed for {exe_rel}");
        assert!(sandbox.join(expected_proxy).is_file());
        assert!(sandbox.join("lexipatch_l10n.json").is_file());

        if std::env::var("LEXIPATCH_KEEP_PATCHED").as_deref() != Ok("1") {
            let restore_status = std::process::Command::new(&patcher_path)
                .arg("--restore")
                .arg(&sandbox)
                .status()
                .unwrap();
            assert!(restore_status.success(), "patcher --restore failed for {exe_rel}");
            assert!(!sandbox.join(expected_proxy).exists());
            assert!(!sandbox.join("lexipatch_l10n.json").exists());
        }
        let _ = fs::remove_dir_all(&work);
    }

    #[test]
    #[ignore = "requires local isolated build/sandbox_qt5 copy"]
    fn e2e_sandbox_qt5_hook() {
        let dict = HashMap::from([
            ("&File", "文件(&F)"),
            ("&Edit", "编辑(&E)"),
            ("&Search", "查找(&S)"),
            ("&View", "视图(&V)"),
            ("&Language", "语言(&L)"),
            ("&Compare", "对比(&C)"),
            ("Compare", "对比"),
            ("Batch Convert", "批量转换"),
            ("Batch Find", "批量查找"),
            ("New Version Was Detected", "检测到新版本"),
            ("Close", "关闭"),
            ("Save", "保存"),
            ("Open", "打开"),
        ]);
        run_qt_pe_hook_sandbox(
            "build/sandbox_qt5",
            "Notepad--.exe",
            "winmm.dll",
            "LEXIPATCH_SAVE_QT5_PATCHER",
            dict,
        );
    }

    #[test]
    #[ignore = "requires local isolated build/sandbox_qt6/bin copy"]
    fn e2e_sandbox_qt6_hook() {
        let dict = HashMap::from([
            ("&File", "文件(&F)"),
            ("&Edit", "编辑(&E)"),
            ("&View", "视图(&V)"),
            ("&Build", "建模(&B)"),
            ("&Select", "选择(&S)"),
            ("&Analysis", "分析(&A)"),
            ("&Extensions", "扩展(&X)"),
            ("&Settings", "设置(&T)"),
            ("&Help", "帮助(&H)"),
            ("&New", "新建(&N)"),
            ("&Open", "打开(&O)"),
            ("&Save", "保存(&S)"),
            ("Save As...", "另存为..."),
            ("Export Molecule...", "导出分子..."),
            ("Export Graphics...", "导出图像..."),
            ("&Close", "关闭(&C)"),
            ("&Quit", "退出(&Q)"),
            ("Tool Settings", "工具设置"),
            ("Display Types", "显示类型"),
            ("Display Type Settings", "显示类型设置"),
            ("Navigate", "导航观察"),
            ("Draw", "绘制原子"),
            ("Template", "分子模板"),
            ("Selection", "选择工具"),
            ("Manipulate", "操作调整"),
            ("Bond-Centric Manipulation", "键角操纵"),
            ("Auto Optimize", "自动优化"),
            ("Measure", "测量距离角度"),
            ("Player", "轨迹播放"),
            ("Align", "对齐坐标"),
            ("Edit Labels", "编辑标签"),
            ("Element:", "元素:"),
            ("Bond Order:", "键级:"),
            ("Adjust Hydrogens", "自动加氢"),
            ("Properties", "属性"),
            ("Ball and Stick", "球棍模型"),
            ("Licorice", "甘草棒模型"),
            ("Wireframe", "线框模型"),
            ("Van der Waals", "范德华球"),
            ("Cartoons", "飘带模型"),
            ("Reference Axes", "参考坐标轴"),
            ("Surfaces", "分子表面"),
            ("Dipole Moment", "偶极矩"),
            ("Symmetry Elements", "对称元素"),
            ("&About", "关于(&A)"),
            ("About Avogadro", "关于 Avogadro"),
            ("About", "关于"),
        ]);
        run_qt_pe_hook_sandbox(
            "build/sandbox_qt6/bin",
            "avogadro2.exe",
            "winmm.dll",
            "LEXIPATCH_SAVE_QT6_PATCHER",
            dict,
        );
    }

    #[test]
    fn zip_packages_grouped_electron_asar_with_binary_sha256() {
        let root = std::env::temp_dir().join(format!("lexipatch_asar_zip_{}", Uuid::new_v4().simple()));
        let res_dir = root.join("resources");
        fs::create_dir_all(&res_dir).unwrap();

        let orig_json = b"{\n  \"file\": \"File\"\n}\n";
        let orig_html = b"<html><head><title>Draw Tool</title></head></html>";
        let asar_bytes =
            crate::asar::build_synthetic_asar(&[("locales/en.json", orig_json), ("index.html", orig_html)])
                .unwrap();
        let orig_asar_hash = sha256_hex(&asar_bytes);
        let asar_path = res_dir.join("app.asar");
        fs::write(&asar_path, &asar_bytes).unwrap();

        let db = init_db(&root.join("test.db")).unwrap();
        let project = db
            .create_project(
                "Electron Demo".into(),
                "Electron Demo".into(),
                "1.0.0".into(),
                Some(root.to_string_lossy().to_string()),
                Some("demo.exe".into()),
                vec![],
                String::new(),
            )
            .unwrap();

        let scanned = crate::scanner::scan_directory(&root.to_string_lossy()).unwrap();
        assert_eq!(scanned.len(), 2);
        for info in &scanned {
            let input = crate::commands::ImportFileInput {
                abs_path: Some(info.abs_path.clone()),
                rel_path: info.rel_path.clone(),
                target_rel_path: None,
                format: Some(info.format.clone()),
                raw_content: None,
            };
            let (fmt, content, target) = crate::commands::prepare_import_file(&input).unwrap();
            assert_eq!(fmt, "electron_asar");
            assert_eq!(target, "resources/app.asar");
            db.add_resource_file(&project.id, &input.rel_path, &target, &fmt, &content)
                .unwrap();
        }

        for u in db.list_units(&project.id, None).unwrap() {
            if u.source == "File" {
                db.update_unit(&u.id, "文件", "translated").unwrap();
            } else if u.source == "Draw Tool" {
                db.update_unit(&u.id, "绘图工具", "translated").unwrap();
            }
        }

        let patcher_exe = root.join("electron_patcher.exe");
        build_exe_patcher_standalone(
            &db,
            &project.id,
            "1.0.0",
            "LexiPatch",
            "asar test",
            &patcher_exe.to_string_lossy(),
        )
        .unwrap();

        let install = std::process::Command::new(&patcher_exe)
            .arg("--install")
            .arg(&root)
            .status()
            .unwrap();
        assert!(install.success());

        let patched_asar = fs::read(&asar_path).unwrap();
        assert_ne!(sha256_hex(&patched_asar), orig_asar_hash);
        let parsed = crate::asar::parse_asar_header(&patched_asar).unwrap();
        let json_node = &parsed.tree["files"]["locales"]["files"]["en.json"];
        let joff = json_node["offset"].as_str().unwrap().parse::<usize>().unwrap();
        let jsz = json_node["size"].as_u64().unwrap() as usize;
        assert!(String::from_utf8_lossy(&patched_asar[parsed.data_offset + joff..parsed.data_offset + joff + jsz]).contains("文件"));

        let restore = std::process::Command::new(&patcher_exe)
            .arg("--restore")
            .arg(&root)
            .status()
            .unwrap();
        assert!(restore.success());
        assert_eq!(sha256_hex(&fs::read(&asar_path).unwrap()), orig_asar_hash);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore = "requires local isolated build/sandbox_drawio copy"]
    fn e2e_sandbox_drawio_asar() {
        let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
        let sandbox = repo_root.join("build/sandbox_drawio");
        let asar_path = sandbox.join("resources/app.asar");
        assert!(asar_path.is_file(), "missing build/sandbox_drawio/resources/app.asar");
        let orig_asar_hash = sha256_hex(&fs::read(&asar_path).unwrap());

        let scanned = crate::scanner::scan_directory(&sandbox.to_string_lossy()).unwrap();
        let asar_items: Vec<_> = scanned
            .iter()
            .filter(|f| f.format == "electron_asar")
            .collect();
        println!("Draw.io scanned electron_asar entries: {}", asar_items.len());
        assert!(asar_items.len() >= 3);

        let html_item = asar_items
            .iter()
            .find(|f| f.rel_path.ends_with("#drawio/src/main/webapp/index.html"))
            .expect("index.html should be scanned inside app.asar");
        let dia_item = asar_items
            .iter()
            .find(|f| f.rel_path.ends_with("#drawio/src/main/webapp/resources/dia.txt"))
            .expect("dia.txt should be scanned inside app.asar");

        let work = std::env::temp_dir().join(format!("lexipatch_drawio_e2e_{}", Uuid::new_v4().simple()));
        fs::create_dir_all(&work).unwrap();
        let db = init_db(&work.join("test.db")).unwrap();
        let project = db
            .create_project(
                "Draw.io E2E".into(),
                "draw.io".into(),
                "32.5.5".into(),
                Some(sandbox.to_string_lossy().to_string()),
                Some("draw.io.exe".into()),
                vec![],
                String::new(),
            )
            .unwrap();

        for item in [html_item, dia_item] {
            let input = crate::commands::ImportFileInput {
                abs_path: Some(item.abs_path.clone()),
                rel_path: item.rel_path.clone(),
                target_rel_path: None,
                format: Some(item.format.clone()),
                raw_content: None,
            };
            let (fmt, content, target) = crate::commands::prepare_import_file(&input).unwrap();
            db.add_resource_file(&project.id, &input.rel_path, &target, &fmt, &content)
                .unwrap();
        }

        let mut hits = 0usize;
        for u in db.list_units(&project.id, None).unwrap() {
            if u.key_path == "html.title" {
                db.update_unit(&u.id, "draw.io 中文测试流程图编辑器", "translated")
                    .unwrap();
                hits += 1;
            } else if u.key_path == "about" {
                db.update_unit(&u.id, "关于 draw.io", "translated").unwrap();
                hits += 1;
            } else if u.key_path == "file" {
                db.update_unit(&u.id, "文件", "translated").unwrap();
                hits += 1;
            }
        }
        println!("Draw.io applied hits: {hits}");
        assert!(hits >= 2);

        let patcher_path = std::env::var("LEXIPATCH_SAVE_DRAWIO_PATCHER")
            .map(PathBuf::from)
            .unwrap_or_else(|_| work.join("drawio_patcher.exe"));
        build_exe_patcher_standalone(
            &db,
            &project.id,
            "1.0.0-e2e",
            "LexiPatch",
            "Draw.io ASAR E2E",
            &patcher_path.to_string_lossy(),
        )
        .unwrap();

        let status = std::process::Command::new(&patcher_path)
            .arg("--install")
            .arg(&sandbox)
            .status()
            .unwrap();
        assert!(status.success(), "patcher --install failed for draw.io");

        let repacked = fs::read(&asar_path).unwrap();
        assert_ne!(sha256_hex(&repacked), orig_asar_hash);
        let parsed = crate::asar::parse_asar_header(&repacked).unwrap();
        let idx_node = &parsed.tree["files"]["drawio"]["files"]["src"]["files"]["main"]["files"]["webapp"]["files"]["index.html"];
        let ioff = idx_node["offset"].as_str().unwrap().parse::<usize>().unwrap();
        let isz = idx_node["size"].as_u64().unwrap() as usize;
        let patched_html = String::from_utf8_lossy(&repacked[parsed.data_offset + ioff..parsed.data_offset + ioff + isz]);
        assert!(patched_html.contains("draw.io 中文测试流程图编辑器"));

        if std::env::var("LEXIPATCH_KEEP_PATCHED").as_deref() != Ok("1") {
            let restore = std::process::Command::new(&patcher_path)
                .arg("--restore")
                .arg(&sandbox)
                .status()
                .unwrap();
            assert!(restore.success(), "patcher --restore failed for draw.io");
            assert_eq!(sha256_hex(&fs::read(&asar_path).unwrap()), orig_asar_hash);
        }
        let _ = fs::remove_dir_all(&work);
    }
}
