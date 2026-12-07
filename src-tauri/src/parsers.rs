use crate::models::TranslationUnit;
use quick_xml::events::{BytesEnd, BytesStart, BytesText, Event};
use quick_xml::{Reader, Writer};
use std::collections::HashMap;
use std::io::Cursor;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedEntry {
    pub key_path: String,
    pub source: String,
    pub existing_target: String,
}

const UTF8_BOM: &str = "\u{FEFF}";

fn strip_bom(raw: &str) -> (&str, bool) {
    if let Some(stripped) = raw.strip_prefix(UTF8_BOM) {
        (stripped, true)
    } else {
        (raw, false)
    }
}

fn detect_eol(raw: &str) -> &'static str {
    if raw.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

fn split_lines_preserve(s: &str) -> Vec<&str> {
    if s.is_empty() {
        return Vec::new();
    }
    let body = s.strip_suffix('\n').unwrap_or(s);
    let body = body.strip_suffix('\r').unwrap_or(body);
    body.split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect()
}

fn finish_lines(lines: &[String], has_bom: bool, eol: &str, had_trailing_nl: bool) -> String {
    let mut out = lines.join(eol);
    if had_trailing_nl && !lines.is_empty() {
        out.push_str(eol);
    }
    if has_bom {
        format!("{UTF8_BOM}{out}")
    } else {
        out
    }
}

fn normalize_eol_and_bom(out: String, has_bom: bool, eol: &str, had_trailing_nl: bool) -> String {
    let mut normalized = if eol == "\r\n" {
        out.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        out.replace("\r\n", "\n")
    };
    if !had_trailing_nl {
        if normalized.ends_with("\r\n") {
            normalized.truncate(normalized.len() - 2);
        } else if normalized.ends_with('\n') {
            normalized.pop();
        }
    } else if !normalized.ends_with('\n') {
        normalized.push_str(eol);
    }
    if has_bom {
        format!("{UTF8_BOM}{normalized}")
    } else {
        normalized
    }
}

pub fn infer_format(filename: &str) -> String {
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".json") {
        "json".into()
    } else if lower.ends_with(".arb") {
        "arb".into()
    } else if lower.ends_with(".yaml") || lower.ends_with(".yml") {
        "yaml".into()
    } else if lower.ends_with(".toml") {
        "toml".into()
    } else if lower.ends_with(".properties") {
        "properties".into()
    } else if lower.ends_with(".ini") || lower.ends_with(".cfg") || lower.ends_with(".conf") {
        "ini".into()
    } else if lower.ends_with(".po") || lower.ends_with(".pot") {
        "po".into()
    } else if lower.ends_with(".resx") {
        "resx".into()
    } else if lower.ends_with(".ts") {
        "ts".into()
    } else if lower.ends_with(".xml") {
        "xml".into()
    } else if lower.ends_with(".html") || lower.ends_with(".htm") {
        "html".into()
    } else {
        "txt".into()
    }
}

pub fn is_supported_extension(filename: &str) -> bool {
    infer_format(filename) != "txt"
}

pub fn parse_content(content: &str, format: &str) -> Vec<ParsedEntry> {
    let (body, _) = strip_bom(content);
    match format {
        "json" | "arb" => parse_json(body, format == "arb"),
        "pe_hook" => parse_pe_hook(body),
        "pe_rsrc" => parse_pe_rsrc(body),
        "electron_asar" => parse_electron_asar(body),
        "html" => parse_html_ui(body),
        "yaml" => parse_yaml(body),
        "toml" => parse_toml(body),
        "properties" => parse_properties(body),
        "ini" => parse_ini(body),
        "po" => parse_po(body),
        "xml" | "resx" | "ts" => parse_xml_like(body),
        _ => Vec::new(),
    }
}

pub fn validate_content(content: &str, format: &str) -> Result<(), String> {
    let (body, _) = strip_bom(content);
    match format {
        "json" | "arb" | "pe_hook" => serde_json::from_str::<serde_json::Value>(body)
            .map(|_| ())
            .map_err(|e| format!("JSON 语法无效: {e}")),
        "pe_rsrc" => serde_json::from_str::<crate::rsrc_editor::PeRsrcDocument>(body)
            .map(|_| ())
            .map_err(|e| format!("PE .rsrc 资源清单 JSON 无效: {e}")),
        "electron_asar" => validate_electron_asar(body),
        "yaml" => serde_yml::from_str::<serde_yml::Value>(body)
            .map(|_| ())
            .map_err(|e| format!("YAML 语法无效: {e}")),
        "toml" => body
            .parse::<toml_edit::DocumentMut>()
            .map(|_| ())
            .map_err(|e| format!("TOML 语法无效: {e}")),
        "xml" | "resx" | "ts" => {
            let mut reader = Reader::from_str(body);
            let mut has_root = false;
            loop {
                match reader.read_event() {
                    Ok(Event::Start(_)) | Ok(Event::Empty(_)) => has_root = true,
                    Ok(Event::Eof) => {
                        return if has_root {
                            Ok(())
                        } else {
                            Err("XML 语法无效: 缺少根元素".into())
                        };
                    }
                    Ok(_) => {}
                    Err(e) => return Err(format!("XML 语法无效: {e}")),
                }
            }
        }
        _ => Ok(()),
    }
}

/// Format-preserving patch: applies translated `units` onto `raw_content`.
pub fn patch_content(raw_content: &str, format: &str, units: &[TranslationUnit]) -> String {
    let (body, has_bom) = strip_bom(raw_content);
    let eol = detect_eol(body);
    let had_trailing_nl = body.ends_with('\n');

    let map: HashMap<&str, &str> = units
        .iter()
        .map(|u| {
            let val = if u.target.trim().is_empty() {
                u.source.as_str()
            } else {
                u.target.as_str()
            };
            (u.key_path.as_str(), val)
        })
        .collect();

    let patched = match format {
        "json" | "arb" => patch_json(body, &map, eol, had_trailing_nl),
        "pe_hook" => patch_pe_hook(body, &map),
        "pe_rsrc" => patch_pe_rsrc(body, &map),
        "electron_asar" => patch_electron_asar(body, &map),
        "html" => patch_html_ui(body, &map, eol, had_trailing_nl),
        "yaml" => patch_yaml(body, &map, eol, had_trailing_nl),
        "toml" => patch_toml(body, &map, eol, had_trailing_nl),
        "properties" => patch_properties(body, &map, eol, had_trailing_nl),
        "ini" => patch_ini(body, &map, eol, had_trailing_nl),
        "po" => patch_po(body, &map, eol, had_trailing_nl),
        "xml" | "resx" | "ts" => patch_xml_like(body, &map, eol, had_trailing_nl),
        _ => body.to_string(),
    };

    if has_bom {
        format!("{UTF8_BOM}{patched}")
    } else {
        patched
    }
}

// ==================== PE_HOOK (Runtime Hook JSON) ====================

fn parse_pe_hook(body: &str) -> Vec<ParsedEntry> {
    let mut out = Vec::new();
    let Ok(val) = serde_json::from_str::<serde_json::Value>(body) else {
        return out;
    };
    if let Some(entries) = val.get("entries").and_then(|v| v.as_object()) {
        for (k, v) in entries {
            let val_str = v.as_str().unwrap_or("");
            if !k.trim().is_empty() {
                let existing_target = if !val_str.trim().is_empty() && val_str != k {
                    val_str.to_string()
                } else {
                    String::new()
                };
                out.push(ParsedEntry {
                    key_path: k.clone(),
                    source: k.clone(),
                    existing_target,
                });
            }
        }
    }
    out
}

fn patch_pe_hook(body: &str, map: &HashMap<&str, &str>) -> String {
    let Ok(mut val) = serde_json::from_str::<serde_json::Value>(body) else {
        return body.to_string();
    };
    if let Some(entries) = val.get_mut("entries").and_then(|v| v.as_object_mut()) {
        for (k, v) in entries.iter_mut() {
            if let Some(&translated) = map.get(k.as_str()) {
                *v = serde_json::Value::String(translated.to_string());
            }
        }
    }
    serde_json::to_string_pretty(&val).unwrap_or_else(|_| body.to_string())
}

// ==================== PE_RSRC (Windows .rsrc Resource Manifest) ====================

fn parse_pe_rsrc(body: &str) -> Vec<ParsedEntry> {
    let Ok(doc) = serde_json::from_str::<crate::rsrc_editor::PeRsrcDocument>(body) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in doc.items {
        if item.text.trim().is_empty() {
            continue;
        }
        let existing_target = doc
            .entries
            .get(&item.key_path)
            .filter(|t| !t.trim().is_empty() && t.as_str() != item.text)
            .cloned()
            .unwrap_or_default();
        out.push(ParsedEntry {
            key_path: item.key_path,
            source: item.text,
            existing_target,
        });
    }
    out
}

fn patch_pe_rsrc(body: &str, map: &HashMap<&str, &str>) -> String {
    let Ok(mut doc) = serde_json::from_str::<crate::rsrc_editor::PeRsrcDocument>(body) else {
        return body.to_string();
    };
    for item in &doc.items {
        if let Some(&translated) = map.get(item.key_path.as_str()) {
            if translated.trim().is_empty() || translated == item.text {
                doc.entries.remove(&item.key_path);
            } else {
                doc.entries
                    .insert(item.key_path.clone(), translated.to_string());
            }
        }
    }
    serde_json::to_string_pretty(&doc).unwrap_or_else(|_| body.to_string())
}

// ==================== ELECTRON_ASAR (Virtual Embedded Archive Entry) ====================

fn parse_electron_asar(body: &str) -> Vec<ParsedEntry> {
    let Ok(manifest) = serde_json::from_str::<crate::asar::AsarEntryManifest>(body) else {
        return Vec::new();
    };
    parse_content(&manifest.raw_inner_content, &manifest.inner_format)
}

fn validate_electron_asar(body: &str) -> Result<(), String> {
    let manifest = serde_json::from_str::<crate::asar::AsarEntryManifest>(body)
        .map_err(|e| format!("ASAR 条目清单 JSON 无效: {e}"))?;
    validate_content(&manifest.raw_inner_content, &manifest.inner_format)
}

fn patch_electron_asar(body: &str, map: &HashMap<&str, &str>) -> String {
    let Ok(mut manifest) = serde_json::from_str::<crate::asar::AsarEntryManifest>(body) else {
        return body.to_string();
    };
    let units: Vec<TranslationUnit> = parse_content(&manifest.raw_inner_content, &manifest.inner_format)
        .into_iter()
        .filter_map(|e| {
            map.get(e.key_path.as_str()).map(|&target| TranslationUnit {
                id: String::new(),
                file_id: String::new(),
                project_id: String::new(),
                key_path: e.key_path,
                source: e.source,
                target: target.to_string(),
                status: "translated".into(),
                qa_warning: None,
                term_hits: Vec::new(),
                fuzzy_score: 100,
                updated_at: 0,
            })
        })
        .collect();
    manifest.raw_inner_content =
        patch_content(&manifest.raw_inner_content, &manifest.inner_format, &units);
    serde_json::to_string_pretty(&manifest).unwrap_or_else(|_| body.to_string())
}

// ==================== HTML (Lossless Tag/Attribute UI Patching) ====================

struct HtmlSpan {
    start: usize,
    end: usize,
    key: String,
    text: String,
    is_attr: bool,
}

fn collect_html_spans(body: &str) -> Vec<HtmlSpan> {
    let lower = body.to_ascii_lowercase();
    let mut spans = Vec::new();
    let mut tag_idx = 0usize;
    let mut attr_idx = 0usize;

    for tag in ["title", "h1", "h2", "h3", "h4", "button", "label"] {
        let open_pat = format!("<{tag}");
        let close_pat = format!("</{tag}>");
        let mut cursor = 0usize;
        while let Some(rel) = lower[cursor..].find(&open_pat) {
            let start_tag = cursor + rel;
            let after_name = start_tag + open_pat.len();
            let next_ch = lower.as_bytes().get(after_name).copied().unwrap_or(0);
            if next_ch != b'>' && !next_ch.is_ascii_whitespace() {
                cursor = after_name;
                continue;
            }
            let Some(gt_rel) = lower[after_name..].find('>') else {
                break;
            };
            let content_start = after_name + gt_rel + 1;
            let Some(end_rel) = lower[content_start..].find(&close_pat) else {
                cursor = content_start;
                continue;
            };
            let content_end = content_start + end_rel;
            let inner = &body[content_start..content_end];
            let trimmed = inner.trim();
            if !inner.contains('<')
                && !trimmed.is_empty()
                && !trimmed.contains("{{")
                && !trimmed.contains("${")
                && trimmed.chars().any(|c| c.is_alphabetic())
            {
                let key = if tag == "title" {
                    "html.title".to_string()
                } else {
                    let k = format!("html.{tag}[{tag_idx}]");
                    tag_idx += 1;
                    k
                };
                spans.push(HtmlSpan {
                    start: content_start,
                    end: content_end,
                    key,
                    text: trimmed.to_string(),
                    is_attr: false,
                });
            }
            cursor = content_end + close_pat.len();
        }
    }

    // Also inspect <input type="button|submit|reset" value="...">
    let mut cursor = 0usize;
    while let Some(rel) = lower[cursor..].find("<input") {
        let start_tag = cursor + rel;
        let Some(gt_rel) = lower[start_tag..].find('>') else {
            break;
        };
        let end_tag = start_tag + gt_rel + 1;
        let tag_lower = &lower[start_tag..end_tag];
        let is_btn = tag_lower.contains("type=\"button\"")
            || tag_lower.contains("type=\"submit\"")
            || tag_lower.contains("type=\"reset\"")
            || tag_lower.contains("type='button'")
            || tag_lower.contains("type='submit'");
        if is_btn {
            if let Some(vrel) = tag_lower.find("value=\"") {
                let vs = start_tag + vrel + 7;
                if let Some(qrel) = body[vs..end_tag].find('"') {
                    let ve = vs + qrel;
                    let val = body[vs..ve].trim();
                    if !val.is_empty() && val.chars().any(|c| c.is_alphabetic()) {
                        spans.push(HtmlSpan {
                            start: vs,
                            end: ve,
                            key: format!("html.input[{attr_idx}]"),
                            text: val.to_string(),
                            is_attr: true,
                        });
                        attr_idx += 1;
                    }
                }
            }
        }
        cursor = end_tag;
    }

    spans.sort_by_key(|s| s.start);
    let mut deduped: Vec<HtmlSpan> = Vec::with_capacity(spans.len());
    let mut last_end = 0usize;
    for s in spans {
        if s.start >= last_end {
            last_end = s.end;
            deduped.push(s);
        }
    }
    deduped
}

fn escape_html_text(s: &str, is_attr: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if is_attr => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

fn parse_html_ui(body: &str) -> Vec<ParsedEntry> {
    collect_html_spans(body)
        .into_iter()
        .map(|s| ParsedEntry {
            key_path: s.key,
            source: s.text,
            existing_target: String::new(),
        })
        .collect()
}

fn patch_html_ui(body: &str, map: &HashMap<&str, &str>, eol: &str, had_trailing_nl: bool) -> String {
    let spans = collect_html_spans(body);
    let mut out = body.to_string();
    for s in spans.into_iter().rev() {
        if let Some(&tr) = map.get(s.key.as_str()) {
            if !tr.trim().is_empty() && tr != s.text {
                let escaped = escape_html_text(tr, s.is_attr);
                out.replace_range(s.start..s.end, &escaped);
            }
        }
    }
    normalize_eol_and_bom(out, false, eol, had_trailing_nl)
}

// ==================== JSON / ARB ====================

fn detect_json_indent(body: &str) -> String {
    for line in body.lines().skip(1) {
        let trimmed = line.trim_start();
        if !trimmed.is_empty() && line.len() > trimmed.len() {
            let ws = &line[..line.len() - trimmed.len()];
            if ws.chars().all(|c| c == ' ' || c == '\t') {
                return ws.to_string();
            }
        }
    }
    "  ".to_string()
}

fn parse_json(content: &str, is_arb: bool) -> Vec<ParsedEntry> {
    let mut out = Vec::new();
    let Ok(val) = serde_json::from_str::<serde_json::Value>(content) else {
        return out;
    };
    fn walk(node: &serde_json::Value, prefix: &str, is_arb: bool, out: &mut Vec<ParsedEntry>) {
        match node {
            serde_json::Value::String(s) => {
                if !prefix.is_empty() && !s.trim().is_empty() {
                    if is_arb && (prefix.starts_with('@') || prefix == "@@locale") {
                        return;
                    }
                    out.push(ParsedEntry {
                        key_path: prefix.to_string(),
                        source: s.clone(),
                        existing_target: String::new(),
                    });
                }
            }
            serde_json::Value::Array(arr) => {
                for (i, item) in arr.iter().enumerate() {
                    let next = format!("{}[{}]", prefix, i);
                    walk(item, &next, is_arb, out);
                }
            }
            serde_json::Value::Object(obj) => {
                for (k, v) in obj {
                    if is_arb && k.starts_with('@') {
                        continue;
                    }
                    let next = if prefix.is_empty() {
                        k.clone()
                    } else {
                        format!("{}.{}", prefix, k)
                    };
                    walk(v, &next, is_arb, out);
                }
            }
            _ => {}
        }
    }
    walk(&val, "", is_arb, &mut out);
    out
}

fn patch_json(raw: &str, map: &HashMap<&str, &str>, eol: &str, had_trailing_nl: bool) -> String {
    let Ok(mut root) = serde_json::from_str::<serde_json::Value>(raw) else {
        return raw.to_string();
    };
    fn walk_mut(node: &mut serde_json::Value, prefix: &str, map: &HashMap<&str, &str>) {
        match node {
            serde_json::Value::String(s) => {
                if let Some(new_val) = map.get(prefix) {
                    *s = (*new_val).to_string();
                }
            }
            serde_json::Value::Array(arr) => {
                for (i, item) in arr.iter_mut().enumerate() {
                    let next = format!("{}[{}]", prefix, i);
                    walk_mut(item, &next, map);
                }
            }
            serde_json::Value::Object(obj) => {
                for (k, v) in obj.iter_mut() {
                    let next = if prefix.is_empty() {
                        k.clone()
                    } else {
                        format!("{}.{}", prefix, k)
                    };
                    walk_mut(v, &next, map);
                }
            }
            _ => {}
        }
    }
    walk_mut(&mut root, "", map);

    let indent = detect_json_indent(raw);
    let mut buf = Vec::new();
    let fmt = serde_json::ser::PrettyFormatter::with_indent(indent.as_bytes());
    let mut ser = serde_json::Serializer::with_formatter(&mut buf, fmt);
    let Ok(()) = serde::Serialize::serialize(&root, &mut ser) else {
        return raw.to_string();
    };
    let rendered = String::from_utf8(buf).unwrap_or_else(|_| raw.to_string());
    normalize_eol_and_bom(rendered, false, eol, had_trailing_nl)
}

// ==================== YAML (comment & indent preserving) ====================

fn parse_yaml(content: &str) -> Vec<ParsedEntry> {
    let mut out = Vec::new();
    let Ok(val) = serde_yml::from_str::<serde_yml::Value>(content) else {
        return out;
    };
    fn walk(node: &serde_yml::Value, prefix: &str, out: &mut Vec<ParsedEntry>) {
        match node {
            serde_yml::Value::String(s) => {
                if !prefix.is_empty() && !s.trim().is_empty() {
                    out.push(ParsedEntry {
                        key_path: prefix.to_string(),
                        source: s.clone(),
                        existing_target: String::new(),
                    });
                }
            }
            serde_yml::Value::Sequence(seq) => {
                for (i, item) in seq.iter().enumerate() {
                    let next = format!("{}[{}]", prefix, i);
                    walk(item, &next, out);
                }
            }
            serde_yml::Value::Mapping(m) => {
                for (k, v) in m {
                    if let Some(ks) = k.as_str() {
                        let next = if prefix.is_empty() {
                            ks.to_string()
                        } else {
                            format!("{}.{}", prefix, ks)
                        };
                        walk(v, &next, out);
                    }
                }
            }
            _ => {}
        }
    }
    walk(&val, "", &mut out);
    out
}

fn split_yaml_value_and_comment(rhs: &str) -> (&str, &str) {
    let bytes = rhs.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\\' && in_double {
            i += 2;
            continue;
        }
        if b == b'\'' && !in_double {
            in_single = !in_single;
        } else if b == b'"' && !in_single {
            in_double = !in_double;
        } else if b == b'#'
            && !in_single
            && !in_double
            && (i == 0 || bytes[i - 1].is_ascii_whitespace())
        {
            let val_part = rhs[..i].trim_end();
            let ws_start = val_part.len();
            return (val_part, &rhs[ws_start..]);
        }
        i += 1;
    }
    (rhs.trim_end(), "")
}

fn format_yaml_scalar_like(orig_token: &str, new_val: &str) -> String {
    let trimmed = orig_token.trim();
    if trimmed.starts_with('"') && trimmed.ends_with('"') {
        let escaped = new_val
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\t', "\\t");
        format!("\"{escaped}\"")
    } else if trimmed.starts_with('\'') && trimmed.ends_with('\'') {
        let escaped = new_val.replace('\'', "''");
        format!("'{escaped}'")
    } else if new_val.contains(':')
        || new_val.contains('#')
        || new_val.contains('\n')
        || new_val.starts_with('{')
        || new_val.starts_with('[')
    {
        let escaped = new_val
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n");
        format!("\"{escaped}\"")
    } else {
        new_val.to_string()
    }
}

fn find_yaml_colon(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'\'' && !in_double {
            in_single = !in_single;
        } else if b == b'"' && !in_single {
            in_double = !in_double;
        } else if b == b':' && !in_single && !in_double {
            let next_is_sep = i + 1 == bytes.len() || bytes[i + 1].is_ascii_whitespace();
            if next_is_sep {
                return Some(i);
            }
        }
    }
    None
}

fn patch_yaml(raw: &str, map: &HashMap<&str, &str>, eol: &str, had_trailing_nl: bool) -> String {
    let lines = split_lines_preserve(raw);
    let mut out_lines = Vec::with_capacity(lines.len());
    // Stack of (indent, key_segment)
    let mut stack: Vec<(usize, String)> = Vec::new();
    // Map indent -> next sequence index for sequence under current parent
    let mut seq_counters: HashMap<(usize, String), usize> = HashMap::new();

    for line in &lines {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed == "---" || trimmed == "..." {
            out_lines.push((*line).to_string());
            continue;
        }

        let indent = line.len() - line.trim_start().len();
        while let Some((top_indent, _)) = stack.last() {
            if *top_indent >= indent {
                stack.pop();
            } else {
                break;
            }
        }
        seq_counters.retain(|(ind, _), _| *ind <= indent);

        let content = line.trim_start();
        if let Some(rest_after_dash) = content.strip_prefix("- ") {
            let parent_path = stack
                .iter()
                .map(|(_, k)| k.as_str())
                .collect::<Vec<_>>()
                .join(".");
            let counter = seq_counters
                .entry((indent, parent_path.clone()))
                .or_insert(0);
            let idx = *counter;
            *counter += 1;

            let seq_key = format!("{parent_path}[{idx}]");
            if let Some(colon_pos) = find_yaml_colon(rest_after_dash) {
                let k_raw = rest_after_dash[..colon_pos].trim().trim_matches('"').trim_matches('\'');
                let after_colon = &rest_after_dash[colon_pos + 1..];
                let leading_ws: String = after_colon.chars().take_while(|c| c.is_whitespace()).collect();
                let (val_tok, comment_tail) = split_yaml_value_and_comment(after_colon.trim_start());
                let full_key = format!("{seq_key}.{k_raw}");
                if let Some(new_val) = map.get(full_key.as_str()) {
                    if !val_tok.is_empty() && !matches!(val_tok, "|" | ">" | "|-" | ">-") {
                        let replaced = format_yaml_scalar_like(val_tok, new_val);
                        out_lines.push(format!(
                            "{}- {}:{}{}{}",
                            &line[..indent],
                            &rest_after_dash[..colon_pos],
                            leading_ws,
                            replaced,
                            comment_tail
                        ));
                        stack.push((indent + 2, format!("[{idx}]")));
                        continue;
                    }
                }
                stack.push((indent, format!("[{idx}]")));
                stack.push((indent + 2, k_raw.to_string()));
                out_lines.push((*line).to_string());
                continue;
            } else {
                let (val_tok, comment_tail) = split_yaml_value_and_comment(rest_after_dash);
                if let Some(new_val) = map.get(seq_key.as_str()) {
                    if !val_tok.is_empty() && !matches!(val_tok, "|" | ">" | "|-" | ">-") {
                        let replaced = format_yaml_scalar_like(val_tok, new_val);
                        out_lines.push(format!("{}- {}{}", &line[..indent], replaced, comment_tail));
                        continue;
                    }
                }
                out_lines.push((*line).to_string());
                continue;
            }
        }

        if let Some(colon_pos) = find_yaml_colon(content) {
            let k_raw = content[..colon_pos].trim().trim_matches('"').trim_matches('\'');
            let after_colon = &content[colon_pos + 1..];
            let leading_ws: String = after_colon.chars().take_while(|c| c.is_whitespace()).collect();
            let (val_tok, comment_tail) = split_yaml_value_and_comment(after_colon.trim_start());

            let full_key = if stack.is_empty() {
                k_raw.to_string()
            } else {
                let mut parts: Vec<&str> = stack.iter().map(|(_, k)| k.as_str()).collect();
                parts.push(k_raw);
                parts.join(".")
            };

            if val_tok.is_empty() {
                stack.push((indent, k_raw.to_string()));
                out_lines.push((*line).to_string());
                continue;
            }

            if let Some(new_val) = map.get(full_key.as_str()) {
                if !matches!(val_tok, "|" | ">" | "|-" | ">-")
                    && !val_tok.starts_with('[')
                    && !val_tok.starts_with('{')
                {
                    let replaced = format_yaml_scalar_like(val_tok, new_val);
                    out_lines.push(format!(
                        "{}{}:{}{}{}",
                        &line[..indent],
                        &content[..colon_pos],
                        leading_ws,
                        replaced,
                        comment_tail
                    ));
                    continue;
                }
            }
        }

        out_lines.push((*line).to_string());
    }

    finish_lines(&out_lines, false, eol, had_trailing_nl)
}

// ==================== TOML (100% comment/format preserving) ====================

fn parse_toml(content: &str) -> Vec<ParsedEntry> {
    let mut out = Vec::new();
    let Ok(doc) = content.parse::<toml_edit::DocumentMut>() else {
        return out;
    };
    fn walk_table(table: &toml_edit::Table, prefix: &str, out: &mut Vec<ParsedEntry>) {
        for (k, item) in table.iter() {
            let next = if prefix.is_empty() {
                k.to_string()
            } else {
                format!("{}.{}", prefix, k)
            };
            match item {
                toml_edit::Item::Value(toml_edit::Value::String(s)) => {
                    if !s.value().trim().is_empty() {
                        out.push(ParsedEntry {
                            key_path: next,
                            source: s.value().clone(),
                            existing_target: String::new(),
                        });
                    }
                }
                toml_edit::Item::Table(sub) => walk_table(sub, &next, out),
                _ => {}
            }
        }
    }
    walk_table(doc.as_table(), "", &mut out);
    out
}

fn patch_toml(raw: &str, map: &HashMap<&str, &str>, eol: &str, had_trailing_nl: bool) -> String {
    let Ok(mut doc) = raw.parse::<toml_edit::DocumentMut>() else {
        return raw.to_string();
    };
    fn walk_mut(table: &mut toml_edit::Table, prefix: &str, map: &HashMap<&str, &str>) {
        for (k, item) in table.iter_mut() {
            let next = if prefix.is_empty() {
                k.to_string()
            } else {
                format!("{}.{}", prefix, k)
            };
            match item {
                toml_edit::Item::Value(v) => {
                    if v.is_str() {
                        if let Some(new_val) = map.get(next.as_str()) {
                            let decor = v.decor().clone();
                            let mut new_v = toml_edit::Value::from(*new_val);
                            *new_v.decor_mut() = decor;
                            *v = new_v;
                        }
                    }
                }
                toml_edit::Item::Table(sub) => walk_mut(sub, &next, map),
                _ => {}
            }
        }
    }
    walk_mut(doc.as_table_mut(), "", map);
    normalize_eol_and_bom(doc.to_string(), false, eol, had_trailing_nl)
}

// ==================== Properties (comment/format preserving) ====================

fn parse_properties(content: &str) -> Vec<ParsedEntry> {
    let mut out = Vec::new();
    for line in split_lines_preserve(content) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
            continue;
        }
        if let Some((k, v)) = split_prop_line(line) {
            let key = k.trim();
            let val = v.trim();
            if !key.is_empty() && !val.is_empty() {
                out.push(ParsedEntry {
                    key_path: key.to_string(),
                    source: val.to_string(),
                    existing_target: String::new(),
                });
            }
        }
    }
    out
}

fn split_prop_line(line: &str) -> Option<(&str, &str)> {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i] == b'=' || bytes[i] == b':' {
            return Some((&line[..i], &line[i + 1..]));
        }
        i += 1;
    }
    None
}

fn patch_properties(raw: &str, map: &HashMap<&str, &str>, eol: &str, had_trailing_nl: bool) -> String {
    let mut lines = Vec::new();
    for line in split_lines_preserve(raw) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
            lines.push(line.to_string());
            continue;
        }
        if let Some((left, right)) = split_prop_line(line) {
            let key = left.trim();
            if let Some(new_val) = map.get(key) {
                let sep_char = line.as_bytes().get(left.len()).copied().unwrap_or(b'=') as char;
                let leading_ws: String = right.chars().take_while(|c| c.is_whitespace()).collect();
                lines.push(format!("{}{}{}{}", left, sep_char, leading_ws, new_val));
                continue;
            }
        }
        lines.push(line.to_string());
    }
    finish_lines(&lines, false, eol, had_trailing_nl)
}

// ==================== INI / CFG / CONF ====================

fn parse_ini(content: &str) -> Vec<ParsedEntry> {
    let mut out = Vec::new();
    let mut section = String::new();
    for line in split_lines_preserve(content) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() >= 2 {
            section = trimmed[1..trimmed.len() - 1].trim().to_string();
            continue;
        }
        if let Some(eq) = line.find('=') {
            let key = line[..eq].trim();
            let val = line[eq + 1..].trim();
            if !key.is_empty() && !val.is_empty() {
                let full_key = if section.is_empty() {
                    key.to_string()
                } else {
                    format!("{}.{}", section, key)
                };
                out.push(ParsedEntry {
                    key_path: full_key,
                    source: val.to_string(),
                    existing_target: String::new(),
                });
            }
        }
    }
    out
}

fn patch_ini(raw: &str, map: &HashMap<&str, &str>, eol: &str, had_trailing_nl: bool) -> String {
    let mut section = String::new();
    let mut out_lines = Vec::new();

    for line in split_lines_preserve(raw) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with(';') {
            out_lines.push(line.to_string());
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() >= 2 {
            section = trimmed[1..trimmed.len() - 1].trim().to_string();
            out_lines.push(line.to_string());
            continue;
        }
        if let Some(eq) = line.find('=') {
            let left = &line[..eq];
            let right = &line[eq + 1..];
            let key = left.trim();
            let full_key = if section.is_empty() {
                key.to_string()
            } else {
                format!("{}.{}", section, key)
            };
            if let Some(new_val) = map.get(full_key.as_str()) {
                let leading_ws: String = right.chars().take_while(|c| c.is_whitespace()).collect();
                out_lines.push(format!("{}={}{}", left, leading_ws, new_val));
                continue;
            }
        }
        out_lines.push(line.to_string());
    }
    finish_lines(&out_lines, false, eol, had_trailing_nl)
}

// ==================== Gettext PO / POT (with plurals & msgctxt) ====================

fn unquote_po(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
        t[1..t.len() - 1]
            .replace("\\\"", "\"")
            .replace("\\n", "\n")
            .replace("\\t", "\t")
            .replace("\\\\", "\\")
    } else {
        t.to_string()
    }
}

fn escape_po(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
}

fn parse_po(content: &str) -> Vec<ParsedEntry> {
    let mut out = Vec::new();
    let lines = split_lines_preserve(content);
    let mut i = 0usize;
    let mut idx = 0usize;

    while i < lines.len() {
        let line = lines[i].trim();
        if line.starts_with("msgid ") {
            let mut msgid = unquote_po(line.trim_start_matches("msgid "));
            i += 1;
            while i < lines.len() && lines[i].trim().starts_with('"') {
                msgid.push_str(&unquote_po(lines[i]));
                i += 1;
            }

            let mut msgid_plural = String::new();
            let mut has_plural = false;
            if i < lines.len() && lines[i].trim().starts_with("msgid_plural ") {
                has_plural = true;
                msgid_plural = unquote_po(lines[i].trim().trim_start_matches("msgid_plural "));
                i += 1;
                while i < lines.len() && lines[i].trim().starts_with('"') {
                    msgid_plural.push_str(&unquote_po(lines[i]));
                    i += 1;
                }
            }

            if has_plural {
                let mut forms: Vec<(usize, String)> = Vec::new();
                while i < lines.len() && lines[i].trim().starts_with("msgstr[") {
                    let tline = lines[i].trim();
                    if let Some(rest) = tline.strip_prefix("msgstr[") {
                        if let Some((num_s, val_s)) = rest.split_once(']') {
                            let form_idx = num_s.trim().parse::<usize>().unwrap_or(forms.len());
                            let mut txt = unquote_po(val_s.trim());
                            i += 1;
                            while i < lines.len() && lines[i].trim().starts_with('"') {
                                txt.push_str(&unquote_po(lines[i]));
                                i += 1;
                            }
                            forms.push((form_idx, txt));
                            continue;
                        }
                    }
                    break;
                }
                if !msgid.is_empty() {
                    if forms.is_empty() {
                        forms.push((0, String::new()));
                        forms.push((1, String::new()));
                    }
                    for (form_idx, existing) in forms {
                        let src = if form_idx == 0 {
                            msgid.clone()
                        } else {
                            msgid_plural.clone()
                        };
                        out.push(ParsedEntry {
                            key_path: format!("msg_{idx}[{form_idx}]"),
                            source: src,
                            existing_target: existing,
                        });
                    }
                    idx += 1;
                }
            } else {
                let mut msgstr = String::new();
                if i < lines.len() && lines[i].trim().starts_with("msgstr ") {
                    msgstr = unquote_po(lines[i].trim().trim_start_matches("msgstr "));
                    i += 1;
                    while i < lines.len() && lines[i].trim().starts_with('"') {
                        msgstr.push_str(&unquote_po(lines[i]));
                        i += 1;
                    }
                }
                if !msgid.is_empty() {
                    out.push(ParsedEntry {
                        key_path: format!("msg_{}", idx),
                        source: msgid,
                        existing_target: msgstr,
                    });
                    idx += 1;
                }
            }
        } else {
            i += 1;
        }
    }
    out
}

fn patch_po(raw: &str, map: &HashMap<&str, &str>, eol: &str, had_trailing_nl: bool) -> String {
    let lines = split_lines_preserve(raw);
    let mut out = Vec::new();
    let mut i = 0usize;
    let mut idx = 0usize;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.starts_with("msgid ") {
            let mut msgid = unquote_po(trimmed.trim_start_matches("msgid "));
            out.push(line.to_string());
            i += 1;
            while i < lines.len() && lines[i].trim().starts_with('"') {
                msgid.push_str(&unquote_po(lines[i]));
                out.push(lines[i].to_string());
                i += 1;
            }

            let mut has_plural = false;
            if i < lines.len() && lines[i].trim().starts_with("msgid_plural ") {
                has_plural = true;
                out.push(lines[i].to_string());
                i += 1;
                while i < lines.len() && lines[i].trim().starts_with('"') {
                    out.push(lines[i].to_string());
                    i += 1;
                }
            }

            if !msgid.is_empty() {
                if has_plural {
                    let cur_idx = idx;
                    idx += 1;
                    while i < lines.len() && lines[i].trim().starts_with("msgstr[") {
                        let tline = lines[i].trim();
                        if let Some(rest) = tline.strip_prefix("msgstr[") {
                            if let Some((num_s, _)) = rest.split_once(']') {
                                let form_idx = num_s.trim().parse::<usize>().unwrap_or(0);
                                let key = format!("msg_{cur_idx}[{form_idx}]");
                                if let Some(new_val) = map.get(key.as_str()) {
                                    out.push(format!("msgstr[{form_idx}] \"{}\"", escape_po(new_val)));
                                    i += 1;
                                    while i < lines.len() && lines[i].trim().starts_with('"') {
                                        i += 1;
                                    }
                                    continue;
                                }
                            }
                        }
                        out.push(lines[i].to_string());
                        i += 1;
                    }
                    continue;
                } else {
                    let key = format!("msg_{}", idx);
                    idx += 1;
                    if i < lines.len() && lines[i].trim().starts_with("msgstr ") {
                        if let Some(new_val) = map.get(key.as_str()) {
                            out.push(format!("msgstr \"{}\"", escape_po(new_val)));
                            i += 1;
                            while i < lines.len() && lines[i].trim().starts_with('"') {
                                i += 1;
                            }
                            continue;
                        }
                    }
                }
            }
        } else {
            out.push(line.to_string());
            i += 1;
        }
    }
    finish_lines(&out, false, eol, had_trailing_nl)
}

// ==================== XML / RESX / Qt .ts ====================

fn parse_xml_like(content: &str) -> Vec<ParsedEntry> {
    let mut out = Vec::new();
    let mut reader = Reader::from_str(content);
    reader.config_mut().trim_text(false);

    let mut current_data_name: Option<String> = None;
    let mut current_data_is_non_text = false;
    let mut in_value = false;
    let mut current_string_name: Option<String> = None;
    let mut current_plurals_name: Option<String> = None;
    let mut current_plural_qty: Option<String> = None;

    let mut in_ts_message = false;
    let mut ts_is_numerus = false;
    let mut in_ts_source = false;
    let mut in_ts_translation = false;
    let mut in_ts_numerusform = false;
    let mut ts_source = String::new();
    let mut ts_trans = String::new();
    let mut ts_numerus_forms: Vec<String> = Vec::new();
    let mut ts_cur_form = String::new();
    let mut ts_idx = 0usize;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                match name.as_str() {
                    "data" => {
                        current_data_name = None;
                        current_data_is_non_text = false;
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"name" {
                                current_data_name =
                                    Some(String::from_utf8_lossy(&attr.value).to_string());
                            } else if attr.key.as_ref() == b"type" || attr.key.as_ref() == b"mimetype" {
                                current_data_is_non_text = true;
                            }
                        }
                    }
                    "value" if current_data_name.is_some() && !current_data_is_non_text => {
                        in_value = true;
                    }
                    "string" => {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"name" {
                                current_string_name =
                                    Some(String::from_utf8_lossy(&attr.value).to_string());
                            }
                        }
                    }
                    "plurals" => {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"name" {
                                current_plurals_name =
                                    Some(String::from_utf8_lossy(&attr.value).to_string());
                            }
                        }
                    }
                    "item" if current_plurals_name.is_some() => {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"quantity" {
                                current_plural_qty =
                                    Some(String::from_utf8_lossy(&attr.value).to_string());
                            }
                        }
                    }
                    "message" => {
                        in_ts_message = true;
                        ts_is_numerus = false;
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"numerus" && attr.value.as_ref() == b"yes" {
                                ts_is_numerus = true;
                            }
                        }
                        ts_source.clear();
                        ts_trans.clear();
                        ts_numerus_forms.clear();
                    }
                    "source" if in_ts_message => in_ts_source = true,
                    "translation" if in_ts_message => in_ts_translation = true,
                    "numerusform" if in_ts_translation => {
                        in_ts_numerusform = true;
                        ts_cur_form.clear();
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if name == "numerusform" && in_ts_translation {
                    ts_numerus_forms.push(String::new());
                }
            }
            Ok(Event::Text(e)) => {
                let txt = e.unescape().map(|s| s.to_string()).unwrap_or_default();
                if in_value {
                    if let Some(ref key) = current_data_name {
                        if !txt.trim().is_empty() {
                            out.push(ParsedEntry {
                                key_path: key.clone(),
                                source: txt,
                                existing_target: String::new(),
                            });
                        }
                    }
                } else if let Some(ref key) = current_string_name {
                    if !txt.trim().is_empty() {
                        out.push(ParsedEntry {
                            key_path: key.clone(),
                            source: txt,
                            existing_target: String::new(),
                        });
                    }
                } else if let (Some(ref pkey), Some(ref qty)) = (&current_plurals_name, &current_plural_qty) {
                    if !txt.trim().is_empty() {
                        out.push(ParsedEntry {
                            key_path: format!("{pkey}[{qty}]"),
                            source: txt,
                            existing_target: String::new(),
                        });
                    }
                } else if in_ts_source {
                    ts_source.push_str(&txt);
                } else if in_ts_numerusform {
                    ts_cur_form.push_str(&txt);
                } else if in_ts_translation {
                    ts_trans.push_str(&txt);
                }
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                match name.as_str() {
                    "data" => {
                        current_data_name = None;
                        current_data_is_non_text = false;
                    }
                    "value" => in_value = false,
                    "string" => current_string_name = None,
                    "item" => current_plural_qty = None,
                    "plurals" => current_plurals_name = None,
                    "source" => in_ts_source = false,
                    "numerusform" => {
                        if in_ts_numerusform {
                            ts_numerus_forms.push(ts_cur_form.clone());
                            in_ts_numerusform = false;
                        }
                    }
                    "translation" => in_ts_translation = false,
                    "message" => {
                        if in_ts_message && !ts_source.trim().is_empty() {
                            if ts_is_numerus {
                                if ts_numerus_forms.is_empty() {
                                    ts_numerus_forms.push(String::new());
                                }
                                for (fi, existing) in ts_numerus_forms.iter().enumerate() {
                                    out.push(ParsedEntry {
                                        key_path: format!("ts_{}[{}]", ts_idx, fi),
                                        source: ts_source.clone(),
                                        existing_target: existing.clone(),
                                    });
                                }
                            } else {
                                out.push(ParsedEntry {
                                    key_path: format!("ts_{}", ts_idx),
                                    source: ts_source.clone(),
                                    existing_target: ts_trans.clone(),
                                });
                            }
                            ts_idx += 1;
                        }
                        in_ts_message = false;
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

fn patch_xml_like(raw: &str, map: &HashMap<&str, &str>, eol: &str, had_trailing_nl: bool) -> String {
    let mut reader = Reader::from_str(raw);
    reader.config_mut().trim_text(false);
    let mut writer = Writer::new(Cursor::new(Vec::new()));

    let mut current_data_name: Option<String> = None;
    let mut current_data_is_non_text = false;
    let mut in_value = false;
    let mut current_string_name: Option<String> = None;
    let mut current_plurals_name: Option<String> = None;
    let mut current_plural_qty: Option<String> = None;

    let mut in_ts_message = false;
    let mut ts_is_numerus = false;
    let mut in_ts_translation = false;
    let mut in_ts_numerusform = false;
    let mut ts_numerus_idx = 0usize;
    let mut ts_idx = 0usize;
    let mut replaced_current_node = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                let mut elem_to_write = e.clone();
                match name.as_str() {
                    "data" => {
                        current_data_name = None;
                        current_data_is_non_text = false;
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"name" {
                                current_data_name =
                                    Some(String::from_utf8_lossy(&attr.value).to_string());
                            } else if attr.key.as_ref() == b"type" || attr.key.as_ref() == b"mimetype" {
                                current_data_is_non_text = true;
                            }
                        }
                    }
                    "value" if current_data_name.is_some() && !current_data_is_non_text => {
                        in_value = true;
                        replaced_current_node = false;
                    }
                    "string" => {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"name" {
                                current_string_name =
                                    Some(String::from_utf8_lossy(&attr.value).to_string());
                                replaced_current_node = false;
                            }
                        }
                    }
                    "plurals" => {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"name" {
                                current_plurals_name =
                                    Some(String::from_utf8_lossy(&attr.value).to_string());
                            }
                        }
                    }
                    "item" if current_plurals_name.is_some() => {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"quantity" {
                                current_plural_qty =
                                    Some(String::from_utf8_lossy(&attr.value).to_string());
                                replaced_current_node = false;
                            }
                        }
                    }
                    "message" => {
                        in_ts_message = true;
                        ts_is_numerus = false;
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == b"numerus" && attr.value.as_ref() == b"yes" {
                                ts_is_numerus = true;
                            }
                        }
                    }
                    "translation" if in_ts_message => {
                        in_ts_translation = true;
                        ts_numerus_idx = 0;
                        replaced_current_node = false;
                        let has_translation = if ts_is_numerus {
                            map.contains_key(format!("ts_{}[0]", ts_idx).as_str())
                        } else {
                            map.contains_key(format!("ts_{}", ts_idx).as_str())
                        };
                        if has_translation {
                            let mut cleaned = BytesStart::new("translation");
                            for attr in e.attributes().flatten() {
                                if attr.key.as_ref() != b"type" {
                                    cleaned.push_attribute(attr);
                                }
                            }
                            elem_to_write = cleaned;
                        }
                    }
                    "numerusform" if in_ts_translation => {
                        in_ts_numerusform = true;
                        replaced_current_node = false;
                    }
                    _ => {}
                }
                let _ = writer.write_event(Event::Start(elem_to_write));
            }
            Ok(Event::Empty(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                if name == "translation" && in_ts_message {
                    let key = format!("ts_{}", ts_idx);
                    if let Some(new_val) = map.get(key.as_str()) {
                        let start = BytesStart::new("translation");
                        let end = BytesEnd::new("translation");
                        let _ = writer.write_event(Event::Start(start));
                        let _ = writer.write_event(Event::Text(BytesText::new(new_val)));
                        let _ = writer.write_event(Event::End(end));
                        continue;
                    }
                } else if name == "numerusform" && in_ts_translation {
                    let key = format!("ts_{}[{}]", ts_idx, ts_numerus_idx);
                    ts_numerus_idx += 1;
                    if let Some(new_val) = map.get(key.as_str()) {
                        let start = BytesStart::new("numerusform");
                        let end = BytesEnd::new("numerusform");
                        let _ = writer.write_event(Event::Start(start));
                        let _ = writer.write_event(Event::Text(BytesText::new(new_val)));
                        let _ = writer.write_event(Event::End(end));
                        continue;
                    }
                }
                let _ = writer.write_event(Event::Empty(e));
            }
            Ok(Event::Text(e)) => {
                if in_value {
                    if let Some(ref key) = current_data_name {
                        if let Some(new_val) = map.get(key.as_str()) {
                            if !replaced_current_node {
                                let _ = writer.write_event(Event::Text(BytesText::new(new_val)));
                                replaced_current_node = true;
                            }
                            continue;
                        }
                    }
                } else if let Some(ref key) = current_string_name {
                    if let Some(new_val) = map.get(key.as_str()) {
                        if !replaced_current_node {
                            let _ = writer.write_event(Event::Text(BytesText::new(new_val)));
                            replaced_current_node = true;
                        }
                        continue;
                    }
                } else if let (Some(ref pkey), Some(ref qty)) = (&current_plurals_name, &current_plural_qty) {
                    let key = format!("{pkey}[{qty}]");
                    if let Some(new_val) = map.get(key.as_str()) {
                        if !replaced_current_node {
                            let _ = writer.write_event(Event::Text(BytesText::new(new_val)));
                            replaced_current_node = true;
                        }
                        continue;
                    }
                } else if in_ts_numerusform {
                    let key = format!("ts_{}[{}]", ts_idx, ts_numerus_idx);
                    if let Some(new_val) = map.get(key.as_str()) {
                        if !replaced_current_node {
                            let _ = writer.write_event(Event::Text(BytesText::new(new_val)));
                            replaced_current_node = true;
                        }
                        continue;
                    }
                } else if in_ts_translation && !ts_is_numerus {
                    let key = format!("ts_{}", ts_idx);
                    if let Some(new_val) = map.get(key.as_str()) {
                        if !replaced_current_node {
                            let _ = writer.write_event(Event::Text(BytesText::new(new_val)));
                            replaced_current_node = true;
                        }
                        continue;
                    }
                }
                let _ = writer.write_event(Event::Text(e));
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                match name.as_str() {
                    "data" => {
                        current_data_name = None;
                        current_data_is_non_text = false;
                    }
                    "value" => {
                        if in_value && !replaced_current_node {
                            if let Some(ref key) = current_data_name {
                                if let Some(new_val) = map.get(key.as_str()) {
                                    let _ = writer.write_event(Event::Text(BytesText::new(new_val)));
                                }
                            }
                        }
                        in_value = false;
                    }
                    "string" => current_string_name = None,
                    "item" => current_plural_qty = None,
                    "plurals" => current_plurals_name = None,
                    "numerusform" => {
                        if in_ts_numerusform && !replaced_current_node {
                            let key = format!("ts_{}[{}]", ts_idx, ts_numerus_idx);
                            if let Some(new_val) = map.get(key.as_str()) {
                                let _ = writer.write_event(Event::Text(BytesText::new(new_val)));
                            }
                        }
                        in_ts_numerusform = false;
                        ts_numerus_idx += 1;
                    }
                    "translation" => {
                        if in_ts_translation && !ts_is_numerus && !replaced_current_node {
                            let key = format!("ts_{}", ts_idx);
                            if let Some(new_val) = map.get(key.as_str()) {
                                let _ = writer.write_event(Event::Text(BytesText::new(new_val)));
                            }
                        }
                        in_ts_translation = false;
                    }
                    "message" => {
                        if in_ts_message {
                            ts_idx += 1;
                        }
                        in_ts_message = false;
                    }
                    _ => {}
                }
                let _ = writer.write_event(Event::End(e));
            }
            Ok(Event::Eof) => break,
            Ok(ev) => {
                let _ = writer.write_event(ev);
            }
            Err(_) => return raw.to_string(),
        }
    }

    let rendered = String::from_utf8(writer.into_inner().into_inner()).unwrap_or_else(|_| raw.to_string());
    normalize_eol_and_bom(rendered, false, eol, had_trailing_nl)
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn test_ini_preserves_comments() {
        let raw = "; Header comment\n[Menu]\nFile = File\n; keep me\nPort = 8080\n";
        let entries = parse_content(raw, "ini");
        assert_eq!(entries.len(), 2);
        let units = vec![mk_unit("Menu.File", "File", "文件")];
        let patched = patch_content(raw, "ini", &units);
        assert!(patched.contains("; Header comment"));
        assert!(patched.contains("; keep me"));
        assert!(patched.contains("File = 文件"));
        assert!(patched.contains("Port = 8080"));
    }

    #[test]
    fn test_toml_preserves_comments() {
        let raw = "# App config\n[ui]\ntitle = \"My App\" # inline\ncount = 5\n";
        let entries = parse_content(raw, "toml");
        assert_eq!(entries.len(), 1);
        let units = vec![mk_unit("ui.title", "My App", "我的应用")];
        let patched = patch_content(raw, "toml", &units);
        assert!(patched.contains("# App config"));
        assert!(patched.contains("title = \"我的应用\" # inline"));
        assert!(patched.contains("count = 5"));
    }

    #[test]
    fn test_qt_ts_patches_all_forms() {
        let raw = r#"<?xml version="1.0" encoding="utf-8"?>
<TS version="2.1" language="zh_CN">
<context><name>QObject</name>
  <message><source>Both</source><translation>Both</translation></message>
  <message><source>Save</source><translation type="unfinished"></translation></message>
  <message><source>Quit</source><translation type="unfinished"/></message>
</context>
</TS>"#;
        let entries = parse_content(raw, "ts");
        assert_eq!(entries.len(), 3);
        let units = vec![
            mk_unit("ts_0", "Both", "双向"),
            mk_unit("ts_1", "Save", "保存"),
            mk_unit("ts_2", "Quit", "退出"),
        ];
        let patched = patch_content(raw, "ts", &units);
        assert!(patched.contains("<translation>双向</translation>"));
        assert!(patched.contains("<translation>保存</translation>"));
        assert!(patched.contains("<translation>退出</translation>"));
        assert!(!patched.contains("unfinished"));
    }

    #[test]
    fn xml_validation_requires_a_root_but_allows_an_empty_root() {
        assert!(validate_content("", "xml").is_err());
        assert!(validate_content("<?xml version=\"1.0\"?>", "xml").is_err());
        assert!(validate_content("<root/>", "xml").is_ok());
    }

    #[test]
    fn test_pe_rsrc_parse_validate_and_patch() {
        let doc = crate::rsrc_editor::PeRsrcDocument {
            version: 1,
            binary_sha256: "abc123".into(),
            source_exe_path: None,
            has_authenticode: false,
            menu_count: 1,
            dialog_count: 0,
            string_table_count: 0,
            entries: std::collections::BTreeMap::new(),
            items: vec![
                crate::rsrc_editor::PeRsrcEntry {
                    key_path: "menu:#1:1033:0".into(),
                    rsrc_type: crate::rsrc_editor::RT_MENU,
                    resource_id: "#1".into(),
                    lang_id: 1033,
                    text: "&File".into(),
                },
                crate::rsrc_editor::PeRsrcEntry {
                    key_path: "menu:#1:1033:1".into(),
                    rsrc_type: crate::rsrc_editor::RT_MENU,
                    resource_id: "#1".into(),
                    lang_id: 1033,
                    text: "   ".into(),
                },
            ],
        };
        let raw = serde_json::to_string_pretty(&doc).unwrap();
        assert!(validate_content(&raw, "pe_rsrc").is_ok());
        assert!(validate_content("{\"bad\": 1}", "pe_rsrc").is_err());

        let parsed = parse_content(&raw, "pe_rsrc");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].key_path, "menu:#1:1033:0");
        assert_eq!(parsed[0].source, "&File");

        let patched = patch_content(&raw, "pe_rsrc", &[mk_unit("menu:#1:1033:0", "&File", "文件(&F)")]);
        let parsed_after = parse_content(&patched, "pe_rsrc");
        assert_eq!(parsed_after[0].existing_target, "文件(&F)");
    }
}
