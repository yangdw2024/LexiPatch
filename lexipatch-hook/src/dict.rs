use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HookDictionaryFile {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default = "default_mode")]
    pub mode: String,
    #[serde(default)]
    pub capture_untranslated: bool,
    #[serde(default)]
    pub entries: HashMap<String, String>,
}

fn default_version() -> u32 {
    1
}

fn default_mode() -> String {
    "translate".to_string()
}

pub struct DictEngine {
    exact: HashMap<String, String>,
    stripped_amp: HashMap<String, String>,
    capture_enabled: bool,
    capture_path: Option<PathBuf>,
    captured: Mutex<BTreeSet<String>>,
    capture_counter: Mutex<usize>,
}

static GLOBAL_ENGINE: OnceLock<DictEngine> = OnceLock::new();

impl DictEngine {
    pub fn from_file(dir: &Path) -> Self {
        let dict_path = dir.join("lexipatch_l10n.json");
        let capture_path = dir.join("lexipatch_captured.json");
        if let Ok(raw) = fs::read_to_string(&dict_path) {
            let trimmed = raw.trim_start_matches('\u{FEFF}');
            if let Ok(parsed) = serde_json::from_str::<HookDictionaryFile>(trimmed) {
                return Self::from_parsed(parsed, Some(capture_path));
            }
            if let Ok(flat) = serde_json::from_str::<HashMap<String, String>>(trimmed) {
                return Self::from_parsed(
                    HookDictionaryFile {
                        version: 1,
                        mode: "translate".to_string(),
                        capture_untranslated: false,
                        entries: flat,
                    },
                    Some(capture_path),
                );
            }
        }
        Self {
            exact: HashMap::new(),
            stripped_amp: HashMap::new(),
            capture_enabled: false,
            capture_path: Some(capture_path),
            captured: Mutex::new(BTreeSet::new()),
            capture_counter: Mutex::new(0),
        }
    }

    pub fn from_parsed(parsed: HookDictionaryFile, capture_path: Option<PathBuf>) -> Self {
        let mut exact = HashMap::with_capacity(parsed.entries.len());
        let mut stripped_amp = HashMap::with_capacity(parsed.entries.len());
        for (k, v) in parsed.entries {
            if k.is_empty() || v.is_empty() || k == v {
                continue;
            }
            let norm_k = strip_mnemonic(&k);
            if !norm_k.is_empty() && norm_k != k {
                stripped_amp.entry(norm_k).or_insert_with(|| v.clone());
            }
            exact.insert(k, v);
        }
        let capture_enabled = parsed.capture_untranslated || parsed.mode.eq_ignore_ascii_case("capture");
        Self {
            exact,
            stripped_amp,
            capture_enabled,
            capture_path,
            captured: Mutex::new(BTreeSet::new()),
            capture_counter: Mutex::new(0),
        }
    }

    pub fn translate(&self, input: &str) -> Option<String> {
        if let Some(hit) = self.lookup_only(input) {
            return Some(hit);
        }
        if self.capture_enabled {
            let trimmed = input.trim();
            if !trimmed.is_empty() && contains_ascii_letter(trimmed) {
                self.record_capture(trimmed);
            }
        }
        None
    }

    /// Look up a translation without mutating the untranslated capture log.
    pub fn lookup_only(&self, input: &str) -> Option<String> {
        if input.is_empty() || !contains_ascii_letter(input) {
            return None;
        }
        if let Some(hit) = self.lookup_core(input) {
            return Some(hit);
        }

        // Preserve leading/trailing spaces
        let trimmed = input.trim();
        if trimmed.len() != input.len() && !trimmed.is_empty() {
            let lead_len = input.len() - input.trim_start().len();
            let trail_start = lead_len + trimmed.len();
            if let Some(hit) = self.lookup_core(trimmed) {
                return Some(format!("{}{}{}", &input[..lead_len], hit, &input[trail_start..]));
            }
        }
        None
    }

    fn lookup_core(&self, s: &str) -> Option<String> {
        if let Some(v) = self.exact.get(s) {
            return Some(v.clone());
        }
        // Normalize CRLF multi-line labels like "Relative\r\nintensity" -> "Relative\nintensity"
        if s.contains("\r\n") {
            let lf = s.replace("\r\n", "\n");
            if let Some(v) = self.exact.get(&lf) {
                return Some(v.clone());
            }
        }
        // Handle menu shortcut suffix: "&Open...\tCtrl+O"
        if let Some((left, right)) = s.split_once('\t') {
            if let Some(v) = self.lookup_without_tab(left) {
                return Some(format!("{}\t{}", v, right));
            }
        }
        // Handle dynamic document titles like "Properties - NaCl.cif" or "NaCl.cif - VESTA"
        if let Some((left, right)) = s.split_once(" - ") {
            let tr_left = self.lookup_without_tab(left);
            let tr_right = self.lookup_without_tab(right);
            if tr_left.is_some() || tr_right.is_some() {
                return Some(format!(
                    "{} - {}",
                    tr_left.as_deref().unwrap_or(left),
                    tr_right.as_deref().unwrap_or(right)
                ));
            }
        }
        self.lookup_without_tab(s)
    }

    fn lookup_without_tab(&self, s: &str) -> Option<String> {
        if let Some(v) = self.exact.get(s) {
            return Some(v.clone());
        }
        let no_amp = strip_mnemonic(s);
        if no_amp != s {
            if let Some(v) = self.exact.get(&no_amp) {
                return Some(v.clone());
            }
            if let Some(v) = self.stripped_amp.get(&no_amp) {
                return Some(v.clone());
            }
        } else if let Some(v) = self.stripped_amp.get(s) {
            return Some(v.clone());
        }

        // Handle trailing ellipsis "..." or colon ":"
        for suffix in ["...", " :", ":"] {
            if let Some(stem) = s.strip_suffix(suffix) {
                if !stem.is_empty() {
                    if let Some(v) = self.exact.get(stem) {
                        return Some(format!("{}{}", v, suffix));
                    }
                    let stem_no_amp = strip_mnemonic(stem);
                    if let Some(v) = self.exact.get(&stem_no_amp).or_else(|| self.stripped_amp.get(&stem_no_amp)) {
                        return Some(format!("{}{}", v, suffix));
                    }
                }
            }
        }
        None
    }

    fn record_capture(&self, s: &str) {
        if s.len() < 2 || s.len() > 240 || !contains_ascii_letter(s) || contains_cjk(s) {
            return;
        }
        if s.starts_with("http://") || s.starts_with("https://") || s.contains(":\\") {
            return;
        }
        let should_flush = {
            let Ok(mut set) = self.captured.lock() else { return };
            if !set.insert(s.to_string()) {
                return;
            }
            let Ok(mut cnt) = self.capture_counter.lock() else { return };
            *cnt += 1;
            (*cnt).is_multiple_of(5)
        };
        if should_flush {
            self.flush_captures();
        }
    }

    pub fn flush_captures(&self) {
        if !self.capture_enabled {
            return;
        }
        let Some(path) = &self.capture_path else { return };
        let Ok(set) = self.captured.lock() else { return };
        if set.is_empty() {
            return;
        }
        let items: Vec<&String> = set.iter().collect();
        if let Ok(json) = serde_json::to_string_pretty(&items) {
            let _ = fs::write(path, json);
        }
    }
}

pub fn init_global_engine(dir: &Path) {
    let _ = GLOBAL_ENGINE.set(DictEngine::from_file(dir));
}

pub fn global_engine() -> Option<&'static DictEngine> {
    GLOBAL_ENGINE.get()
}

pub fn flush_global_captures() {
    if let Some(engine) = GLOBAL_ENGINE.get() {
        engine.flush_captures();
    }
}

fn contains_ascii_letter(s: &str) -> bool {
    s.bytes().any(|b| b.is_ascii_alphabetic())
}

fn contains_cjk(s: &str) -> bool {
    s.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c))
}

pub fn strip_mnemonic(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' {
            if let Some(&next) = chars.peek() {
                if next == '&' {
                    out.push('&');
                    chars.next();
                    continue;
                }
                if next.is_ascii_alphanumeric() {
                    continue;
                }
            }
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_engine() -> DictEngine {
        let mut entries = HashMap::new();
        entries.insert("&File".to_string(), "文件(&F)".to_string());
        entries.insert("Open".to_string(), "打开".to_string());
        entries.insert("Properties".to_string(), "属性".to_string());
        entries.insert("Style".to_string(), "样式".to_string());
        entries.insert("Graphical Representations".to_string(), "图形表示".to_string());
        DictEngine::from_parsed(
            HookDictionaryFile {
                version: 1,
                mode: "translate".to_string(),
                capture_untranslated: false,
                entries,
            },
            None,
        )
    }

    #[test]
    fn translates_exact_and_shortcuts_and_suffixes() {
        let engine = sample_engine();
        assert_eq!(engine.translate("&File").as_deref(), Some("文件(&F)"));
        assert_eq!(engine.translate("File").as_deref(), Some("文件(&F)"));
        assert_eq!(engine.translate("&Open...\tCtrl+O").as_deref(), Some("打开...\tCtrl+O"));
        assert_eq!(engine.translate("Properties...").as_deref(), Some("属性..."));
        assert_eq!(engine.translate("Style:").as_deref(), Some("样式:"));
        assert_eq!(engine.translate("  Graphical Representations  ").as_deref(), Some("  图形表示  "));
        assert_eq!(engine.translate("Properties - test_nacl.cif").as_deref(), Some("属性 - test_nacl.cif"));
        assert_eq!(engine.translate("123.45"), None);
    }
}
