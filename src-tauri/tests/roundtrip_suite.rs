use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use transcore_app_lib::models::TranslationUnit;
use transcore_app_lib::parsers::{infer_format, parse_content, patch_content, validate_content};
use transcore_app_lib::qa::validate_translation;

fn fixture_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("tests/roundtrip")
        .join(name)
}

fn read_fixture(name: &str) -> String {
    fs::read_to_string(fixture_path(name)).expect("read roundtrip fixture")
}

fn mk_unit(key_path: &str, source: &str, target: &str) -> TranslationUnit {
    TranslationUnit {
        id: key_path.into(),
        file_id: "f".into(),
        project_id: "p".into(),
        key_path: key_path.into(),
        source: source.into(),
        target: target.into(),
        status: "translated".into(),
        qa_warning: None,
        term_hits: vec![],
        fuzzy_score: 100,
        updated_at: 0,
    }
}

#[test]
fn roundtrip_01_json_preserves_bom_crlf_4space_order_escapes_and_non_strings() {
    let raw = read_fixture("sample.json");
    assert_eq!(infer_format("sample.json"), "json");
    assert!(validate_content(&raw, "json").is_ok());

    let parsed = parse_content(&raw, "json");
    let keys: Vec<&str> = parsed.iter().map(|e| e.key_path.as_str()).collect();
    assert_eq!(keys, vec!["z_first", "a_second.escaped", "items[0]", "items[1]"]);

    let units = vec![
        mk_unit("z_first", "First {0}", "第一项 {0}"),
        mk_unit("a_second.escaped", "Line1\n\"Quoted\"\t%s", "第一行\n\"引用\"\t%s"),
        mk_unit("items[0]", "Item {{name}}", "项目 {{name}}"),
    ];
    for u in &units {
        assert_eq!(validate_translation(&u.source, &u.target), None);
    }

    let patched = patch_content(&raw, "json", &units);
    assert!(patched.starts_with('\u{FEFF}'), "UTF-8 BOM lost");
    assert!(patched.contains("\r\n"), "CRLF lost");
    assert!(!patched.replace("\r\n", "").contains('\n'), "Stray LF found");
    assert!(patched.ends_with("\r\n"));
    assert!(patched.contains("    \"z_first\": \"第一项 {0}\""));
    assert!(patched.contains("\"count\": 42"));
    assert!(patched.contains("\"enabled\": true"));
    assert!(patched.contains("\"empty\": null"));
    assert!(patched.contains("\"KeepUntouched\""));

    // Key order preserved: z_first appears before a_second
    assert!(patched.find("\"z_first\"").unwrap() < patched.find("\"a_second\"").unwrap());

    // Re-parse patched output cleanly
    let stripped = patched.trim_start_matches('\u{FEFF}');
    assert!(validate_content(stripped, "json").is_ok());
    let reparsed = parse_content(&patched, "json");
    let map: HashMap<_, _> = reparsed.iter().map(|e| (e.key_path.as_str(), e.source.as_str())).collect();
    assert_eq!(map.get("z_first"), Some(&"第一项 {0}"));
    assert_eq!(map.get("a_second.escaped"), Some(&"第一行\n\"引用\"\t%s"));
    assert_eq!(map.get("items[1]"), Some(&"KeepUntouched"));
}

#[test]
fn roundtrip_02_arb_preserves_metadata_and_icu_plural() {
    let raw = read_fixture("sample.arb");
    assert_eq!(infer_format("sample.arb"), "arb");
    assert!(validate_content(&raw, "arb").is_ok());

    let parsed = parse_content(&raw, "arb");
    let keys: Vec<&str> = parsed.iter().map(|e| e.key_path.as_str()).collect();
    assert_eq!(keys, vec!["appTitle", "filePlural"]);

    let units = vec![
        mk_unit("appTitle", "LexiPatch {version}", "译铸 {version}"),
        mk_unit(
            "filePlural",
            "{count, plural, =0{No files} =1{1 file} other{{count} files}}",
            "{count, plural, =0{无文件} =1{1 个文件} other{{count} 个文件}}",
        ),
    ];
    let patched = patch_content(&raw, "arb", &units);
    assert!(!patched.contains("\r\n"), "LF-only fixture must stay LF");
    assert!(patched.contains("\"@@locale\": \"en\""));
    assert!(patched.contains("\"@appTitle\""));
    assert!(patched.contains("\"@filePlural\""));
    assert!(patched.contains("\"appTitle\": \"译铸 {version}\""));
    assert!(patched.contains("1 个文件"));
}

#[test]
fn roundtrip_03_yaml_preserves_comments_quotes_indent_and_sequences() {
    let raw = read_fixture("sample.yaml");
    assert_eq!(infer_format("sample.yaml"), "yaml");
    assert!(validate_content(&raw, "yaml").is_ok());

    let parsed = parse_content(&raw, "yaml");
    let keys: Vec<&str> = parsed.iter().map(|e| e.key_path.as_str()).collect();
    assert_eq!(keys, vec!["app.title", "app.subtitle", "menu[0]", "menu[1]"]);

    let units = vec![
        mk_unit("app.title", "Welcome {name}", "欢迎 {name}"),
        mk_unit("app.subtitle", "Press %s to continue", "按 %s 继续"),
        mk_unit("menu[0]", "File", "文件"),
    ];
    let patched = patch_content(&raw, "yaml", &units);
    assert!(!patched.contains("\r\n"));
    assert!(patched.contains("# Header comment - must stay intact"));
    assert!(patched.contains("  title: \"欢迎 {name}\" # inline title comment"));
    assert!(patched.contains("  subtitle: '按 %s 继续'"));
    assert!(patched.contains("  port: 8080 # numeric stays untouched"));
    assert!(patched.contains("  debug: false"));
    assert!(patched.contains("  - \"文件\""));
    assert!(patched.contains("  - \"Untouched\""));
}

#[test]
fn roundtrip_04_toml_preserves_crlf_comments_and_escapes() {
    let raw = read_fixture("sample.toml");
    assert_eq!(infer_format("sample.toml"), "toml");
    assert!(validate_content(&raw, "toml").is_ok());

    let parsed = parse_content(&raw, "toml");
    let keys: Vec<&str> = parsed.iter().map(|e| e.key_path.as_str()).collect();
    assert_eq!(keys, vec!["window.title", "messages.warn"]);

    let units = vec![
        mk_unit("window.title", "App {0}", "应用 {0}"),
        mk_unit("messages.warn", "Check \"%s\"\nNext line", "检查 \"%s\"\n下一行"),
    ];
    let patched = patch_content(&raw, "toml", &units);
    assert!(patched.contains("\r\n"));
    assert!(patched.contains("# Top TOML comment\r\n"));
    assert!(patched.contains("title = \"应用 {0}\" # keep inline\r\n"));
    assert!(patched.contains("width = 1280\r\n"));
    assert!(patched.contains("fullscreen = false\r\n"));

    let reparsed = parse_content(&patched, "toml");
    assert_eq!(reparsed[1].source, "检查 \"%s\"\n下一行");
}

#[test]
fn roundtrip_05_properties_preserves_bom_crlf_comments_separators_and_escapes() {
    let raw = read_fixture("sample.properties");
    assert_eq!(infer_format("sample.properties"), "properties");

    let parsed = parse_content(&raw, "properties");
    let keys: Vec<&str> = parsed.iter().map(|e| e.key_path.as_str()).collect();
    assert_eq!(keys, vec!["menu.file", "menu.help", "host\\:port", "untouched.key"]);

    let units = vec![
        mk_unit("menu.file", "Open {0}", "打开 {0}"),
        mk_unit("menu.help", "Help %s", "帮助 %s"),
    ];
    let patched = patch_content(&raw, "properties", &units);
    assert!(patched.starts_with('\u{FEFF}'));
    assert!(patched.contains("\r\n"));
    assert!(patched.contains("# Java properties header\r\n"));
    assert!(patched.contains("! Exclamation comment\r\n"));
    assert!(patched.contains("menu.file = 打开 {0}\r\n"));
    assert!(patched.contains("menu.help : 帮助 %s\r\n"));
    assert!(patched.contains("host\\:port = localhost:8045\r\n"));
    assert!(patched.contains("untouched.key = Keep Me\r\n"));
}

#[test]
fn roundtrip_06_ini_preserves_crlf_comments_sections_and_non_targets() {
    let raw = read_fixture("sample.ini");
    assert_eq!(infer_format("sample.ini"), "ini");

    let parsed = parse_content(&raw, "ini");
    let keys: Vec<&str> = parsed.iter().map(|e| e.key_path.as_str()).collect();
    assert_eq!(keys, vec!["General.Title", "General.Timeout", "Alerts.Warn"]);

    let units = vec![
        mk_unit("General.Title", "Sample {0}", "示例 {0}"),
        mk_unit("Alerts.Warn", "Found %d errors", "发现 %d 个错误"),
    ];
    let patched = patch_content(&raw, "ini", &units);
    assert!(patched.contains("\r\n"));
    assert!(patched.contains("; INI header comment\r\n"));
    assert!(patched.contains("# Secondary comment\r\n"));
    assert!(patched.contains("Title = 示例 {0}\r\n"));
    assert!(patched.contains("Timeout = 30\r\n"));
    assert!(patched.contains("Warn = 发现 %d 个错误\r\n"));
}

#[test]
fn roundtrip_07_po_preserves_comments_msgctxt_multiline_escapes_and_plurals() {
    let raw = read_fixture("sample.po");
    assert_eq!(infer_format("sample.po"), "po");

    let parsed = parse_content(&raw, "po");
    let keys: Vec<&str> = parsed.iter().map(|e| e.key_path.as_str()).collect();
    assert_eq!(keys, vec!["msg_0", "msg_1[0]", "msg_1[1]"]);
    assert_eq!(parsed[0].source, "Open \"%s\"\nNow");
    assert_eq!(parsed[1].source, "%d file selected");
    assert_eq!(parsed[2].source, "%d files selected");

    let units = vec![
        mk_unit("msg_0", "Open \"%s\"\nNow", "立即打开\n\"%s\""),
        mk_unit("msg_1[0]", "%d file selected", "已选择 %d 个文件"),
        mk_unit("msg_1[1]", "%d files selected", "已选择 %d 个文件（复数）"),
    ];
    let patched = patch_content(&raw, "po", &units);
    assert!(patched.contains("# Translator comment\n"));
    assert!(patched.contains("#. Extracted comment\n"));
    assert!(patched.contains("#: src/main.c:42\n"));
    assert!(patched.contains("#, c-format\n"));
    assert!(patched.contains("msgctxt \"menu\"\n"));
    assert!(patched.contains("msgstr \"立即打开\\n\\\"%s\\\"\""));
    assert!(patched.contains("msgid_plural \"%d files selected\""));
    assert!(patched.contains("msgstr[0] \"已选择 %d 个文件\""));
    assert!(patched.contains("msgstr[1] \"已选择 %d 个文件（复数）\""));

    let reparsed = parse_content(&patched, "po");
    assert_eq!(reparsed[0].existing_target, "立即打开\n\"%s\"");
    assert_eq!(reparsed[1].existing_target, "已选择 %d 个文件");
    assert_eq!(reparsed[2].existing_target, "已选择 %d 个文件（复数）");
}

#[test]
fn roundtrip_08_xml_preserves_comments_attributes_escapes_and_plurals() {
    let raw = read_fixture("sample.xml");
    assert_eq!(infer_format("sample.xml"), "xml");
    assert!(validate_content(&raw, "xml").is_ok());

    let parsed = parse_content(&raw, "xml");
    let keys: Vec<&str> = parsed.iter().map(|e| e.key_path.as_str()).collect();
    assert_eq!(
        keys,
        vec!["app_name", "greeting", "items_count[one]", "items_count[other]"]
    );
    assert_eq!(parsed[1].source, "Hello %1$s & <User> {0}");

    let units = vec![
        mk_unit("greeting", "Hello %1$s & <User> {0}", "你好 %1$s & <用户> {0}"),
        mk_unit("items_count[one]", "%d item", "%d 项"),
        mk_unit("items_count[other]", "%d items", "%d 项（复数）"),
    ];
    let patched = patch_content(&raw, "xml", &units);
    assert!(patched.contains("<!-- Keep XML comment -->"));
    assert!(patched.contains("<string name=\"app_name\" translatable=\"false\">LexiPatch</string>"));
    assert!(patched.contains("你好 %1$s &amp; &lt;用户&gt; {0}"));
    assert!(patched.contains("<item quantity=\"one\">%d 项</item>"));
    assert!(patched.contains("<item quantity=\"other\">%d 项（复数）</item>"));
}

#[test]
fn roundtrip_09_resx_preserves_bom_crlf_binary_data_and_comments() {
    let raw = read_fixture("sample.resx");
    assert_eq!(infer_format("sample.resx"), "resx");
    assert!(validate_content(&raw, "resx").is_ok());

    let parsed = parse_content(&raw, "resx");
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].key_path, "SavePrompt");

    let units = vec![mk_unit("SavePrompt", "Save {0} changes?", "是否保存 {0} 项更改？")];
    let patched = patch_content(&raw, "resx", &units);
    assert!(patched.starts_with('\u{FEFF}'));
    assert!(patched.contains("\r\n"));
    assert!(patched.contains("<!-- Keep RESX comment -->"));
    assert!(patched.contains("<value>AAEAAAD/////</value>"));
    assert!(patched.contains("<value>是否保存 {0} 项更改？</value>"));
    assert!(patched.contains("<comment>Shown on close</comment>"));
}

#[test]
fn roundtrip_10_qt_ts_preserves_doctype_context_and_numerus_plurals() {
    let raw = read_fixture("sample.ts");
    assert_eq!(infer_format("sample.ts"), "ts");
    assert!(validate_content(&raw, "ts").is_ok());

    let parsed = parse_content(&raw, "ts");
    let keys: Vec<&str> = parsed.iter().map(|e| e.key_path.as_str()).collect();
    assert_eq!(keys, vec!["ts_0", "ts_1", "ts_2[0]", "ts_2[1]"]);

    let units = vec![
        mk_unit("ts_0", "Open %1", "打开 %1"),
        mk_unit("ts_1", "Quit", "退出"),
        mk_unit("ts_2[0]", "%n file(s) copied", "已复制 %n 个文件"),
        mk_unit("ts_2[1]", "%n file(s) copied", "已复制 %n 个文件（复数）"),
    ];
    let patched = patch_content(&raw, "ts", &units);
    assert!(patched.contains("<!DOCTYPE TS>"));
    assert!(patched.contains("<location filename=\"main.cpp\" line=\"12\"/>"));
    assert!(patched.contains("<translation>打开 %1</translation>"));
    assert!(patched.contains("<translation>退出</translation>"));
    assert!(patched.contains("<numerusform>已复制 %n 个文件</numerusform>"));
    assert!(patched.contains("<numerusform>已复制 %n 个文件（复数）</numerusform>"));
    assert!(!patched.contains("unfinished"));

    let reparsed = parse_content(&patched, "ts");
    assert_eq!(reparsed[0].existing_target, "打开 %1");
    assert_eq!(reparsed[1].existing_target, "退出");
    assert_eq!(reparsed[2].existing_target, "已复制 %n 个文件");
    assert_eq!(reparsed[3].existing_target, "已复制 %n 个文件（复数）");
}
