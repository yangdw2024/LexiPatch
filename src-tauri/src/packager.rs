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

fn locate_patcher_stub(app: &AppHandle) -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    if let Ok(res_dir) = app.path().resource_dir() {
        candidates.push(res_dir.join("patcher-stub.exe"));
        candidates.push(res_dir.join("resources").join("patcher-stub.exe"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("patcher-stub.exe"));
            candidates.push(dir.join("resources").join("patcher-stub.exe"));
            // Dev mode: target/debug/transcore-app.exe -> target/release/transcore-patcher.exe
            if let Some(target_dir) = dir.parent() {
                candidates.push(target_dir.join("release").join("transcore-patcher.exe"));
                candidates.push(target_dir.join("debug").join("transcore-patcher.exe"));
            }
        }
    }
    // Workspace relative fallback
    candidates.push(PathBuf::from("src-tauri/resources/patcher-stub.exe"));
    candidates.push(PathBuf::from("target/release/transcore-patcher.exe"));

    for c in candidates {
        if c.is_file() {
            return Ok(c);
        }
    }
    Err("未找到独立补丁引导器 (patcher-stub.exe)，请先编译 patcher-stub。".into())
}

fn locate_hook_dll(app: Option<&AppHandle>) -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    if let Some(app) = app {
        if let Ok(res_dir) = app.path().resource_dir() {
            candidates.push(res_dir.join("lexipatch_hook.dll"));
            candidates.push(res_dir.join("resources").join("lexipatch_hook.dll"));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("lexipatch_hook.dll"));
            candidates.push(dir.join("resources").join("lexipatch_hook.dll"));
            if let Some(target_dir) = dir.parent() {
                candidates.push(target_dir.join("release").join("lexipatch_hook.dll"));
                candidates.push(target_dir.join("debug").join("lexipatch_hook.dll"));
            }
        }
    }
    candidates.push(PathBuf::from("src-tauri/resources/lexipatch_hook.dll"));
    candidates.push(PathBuf::from("target/release/lexipatch_hook.dll"));
    candidates.push(PathBuf::from("../target/release/lexipatch_hook.dll"));

    for c in candidates {
        if c.is_file() {
            return Ok(c);
        }
    }
    Err("未找到运行时汉化代理库 (lexipatch_hook.dll)，请先编译 lexipatch-hook。".into())
}

fn extract_pe_hook_proxy_dll(raw_content: &str) -> String {
    serde_json::from_str::<serde_json::Value>(raw_content)
        .ok()
        .and_then(|v| v.get("proxy_dll")?.as_str().map(|s| s.to_string()))
        .unwrap_or_else(|| "msimg32.dll".to_string())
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

fn render_output_bytes(file: &ResourceFile, units: &[TranslationUnit]) -> Result<Vec<u8>, String> {
    let patched_str = patch_content(&file.raw_content, &file.format, units);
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
    bytes: Vec<u8>,
    unit_count: usize,
}

fn render_effective_files<'a>(
    files: &'a [ResourceFile],
    by_file: &HashMap<String, Vec<TranslationUnit>>,
) -> Result<Vec<RenderedPatchFile<'a>>, String> {
    let mut rendered = Vec::new();
    for file in files {
        let file_units = by_file.get(&file.id).map(|v| v.as_slice()).unwrap_or(&[]);
        let has_effective_translation = file_units
            .iter()
            .any(|u| !u.target.trim().is_empty() && u.target != u.source);
        if !has_effective_translation {
            continue;
        }
        let bytes = render_output_bytes(file, file_units)?;
        let is_binary_conversion = file.format == "ts"
            && file.target_rel_path.to_ascii_lowercase().ends_with(".qm");
        if is_binary_conversion || bytes.as_slice() != file.raw_content.as_bytes() {
            rendered.push(RenderedPatchFile {
                file,
                bytes,
                unit_count: file_units.len(),
            });
        }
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
    let project: Project = db
        .get_project(project_id)?
        .ok_or_else(|| "项目不存在".to_string())?;
    let files: Vec<ResourceFile> = db.list_files(project_id)?;
    if files.is_empty() {
        return Err("当前项目没有任何资源文件，无法生成补丁。".into());
    }
    let units = db.list_units(project_id, None)?;
    let by_file = group_units(&units);
    let rendered_files = render_effective_files(&files, &by_file)?;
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

            let target_norm = file.target_rel_path.replace('\\', "/");
            let zip_entry_name = format!("files/{}", target_norm);
            zip.start_file(&zip_entry_name, opts)
                .map_err(|e| e.to_string())?;
            zip.write_all(patched_bytes).map_err(|e| e.to_string())?;

            let is_pe_hook = file.format == "pe_hook";
            manifest_files.push(PatchFileEntry {
                target_path: target_norm.clone(),
                original_sha256: if is_pe_hook {
                    None
                } else {
                    Some(file.original_sha256.clone())
                },
                patched_sha256: patched_hash,
                unit_count: rendered.unit_count,
            });

            if is_pe_hook {
                let hook_dll_path = locate_hook_dll(Some(app))?;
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
    let rendered_files = render_effective_files(&files, &by_file)?;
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
        let target_norm = file.target_rel_path.replace('\\', "/");
        let entry_path = format!("localized/{}", target_norm);
        zip.start_file(&entry_path, opts).map_err(|e| e.to_string())?;
        zip.write_all(&rendered.bytes)
            .map_err(|e| e.to_string())?;

        if file.format == "pe_hook" {
            let hook_dll_path = locate_hook_dll(None)?;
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
}
