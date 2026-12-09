import argparse
import json
import os
import re
import shutil
import sys
import xml.etree.ElementTree as ET
from collections import Counter
from pathlib import Path
from typing import Any, Dict, List, Optional

import yaml

try:
    import tomllib
except ModuleNotFoundError:
    import tomli as tomllib

SUPPORTED_EXTS = {
    ".json", ".arb", ".yaml", ".yml", ".toml",
    ".properties", ".ini", ".cfg", ".conf",
    ".po", ".pot", ".xml", ".resx", ".ts",
}

FORMAT_BY_EXT = {
    ".json": "json",
    ".arb": "arb",
    ".yaml": "yaml",
    ".yml": "yaml",
    ".toml": "toml",
    ".properties": "properties",
    ".ini": "ini",
    ".cfg": "ini",
    ".conf": "ini",
    ".po": "po",
    ".pot": "po",
    ".xml": "xml",
    ".resx": "resx",
    ".ts": "ts",
}

SKIP_DIRS = {
    "node_modules", ".git", ".transcore_backup", ".lexipatch_backup",
    "target", "__pycache__", ".venv", "dist", "build",
}

PLACEHOLDER_RE = re.compile(
    r"(\{\{[^{}]+\}\})"
    r"|(\$\{[^{}]+\})"
    r"|(\{[0-9a-zA-Z_.:-]+\})"
    r"|(%(?:\d+\$)?[+#0\- ]*(?:\d+)?(?:\.\d+)?[hlLzjt]*[diuoxXfFeEgGaAcspn%])"
    r"|(</?[a-zA-Z][a-zA-Z0-9-]*(?:\s+[^>]*)?/?>)"
    r"|(\\[ntr])"
)


def extract_placeholders(text: str) -> List[str]:
    return [m.group(0) for m in PLACEHOLDER_RE.finditer(text)]


def validate_placeholders(source: str, target: str) -> Optional[str]:
    t = target.strip()
    if not t:
        return None
    src_c = Counter(extract_placeholders(source))
    tgt_c = Counter(extract_placeholders(t))
    missing = [k for k, v in src_c.items() if tgt_c.get(k, 0) < v]
    if missing:
        return f"缺少占位符或标签: {', '.join(missing)}"
    extra = [k for k, v in tgt_c.items() if v > src_c.get(k, 0)]
    if extra:
        return f"多余占位符或标签: {', '.join(extra)}"
    return None


def scan_directory(root_dir: str) -> List[Dict[str, Any]]:
    root = Path(root_dir)
    if not root.is_dir():
        raise FileNotFoundError(f"Directory not found: {root_dir}")
    results: List[Dict[str, Any]] = []
    for cur, dirs, files in os.walk(root):
        dirs[:] = [d for d in dirs if d.lower() not in SKIP_DIRS]
        for fname in files:
            ext = Path(fname).suffix.lower()
            if ext not in SUPPORTED_EXTS:
                continue
            fpath = Path(cur) / fname
            size = fpath.stat().st_size
            if size > 8 * 1024 * 1024:
                continue
            rel = fpath.relative_to(root).as_posix()
            error = None
            try:
                units = extract_file(str(fpath))
            except (OSError, UnicodeError, ValueError, ET.ParseError, yaml.YAMLError) as exc:
                units = []
                error = str(exc)
            status = "invalid" if error else ("translatable" if units else "empty")
            results.append({
                "relPath": rel,
                "absPath": str(fpath),
                "format": FORMAT_BY_EXT[ext],
                "sizeBytes": size,
                "previewUnitCount": len(units),
                "status": status,
                "error": error,
            })
    results.sort(key=lambda x: x["relPath"])
    return results


def _walk_structured(node: Any, prefix: str, units: List[Dict[str, str]], is_arb: bool = False) -> None:
    if isinstance(node, str) and prefix and node.strip():
        if is_arb and prefix.startswith("@"):
            return
        units.append({"key": prefix, "source": node})
    elif isinstance(node, list):
        for index, value in enumerate(node):
            _walk_structured(value, f"{prefix}[{index}]", units, is_arb)
    elif isinstance(node, dict):
        for key, value in node.items():
            if is_arb and str(key).startswith("@"):
                continue
            next_key = f"{prefix}.{key}" if prefix else str(key)
            _walk_structured(value, next_key, units, is_arb)


def _po_unquote(token: str) -> str:
    try:
        return json.loads(token.strip())
    except (json.JSONDecodeError, TypeError):
        return token.strip().strip('"')


def _extract_po(raw: str, units: List[Dict[str, str]]) -> None:
    lines = raw.splitlines()
    index = 0
    unit_index = 0
    while index < len(lines):
        line = lines[index].strip()
        if not line.startswith("msgid "):
            index += 1
            continue
        msgid = _po_unquote(line[6:])
        index += 1
        while index < len(lines) and lines[index].strip().startswith('"'):
            msgid += _po_unquote(lines[index])
            index += 1
        msgstr = ""
        if index < len(lines) and lines[index].strip().startswith("msgstr "):
            msgstr = _po_unquote(lines[index].strip()[7:])
            index += 1
            while index < len(lines) and lines[index].strip().startswith('"'):
                msgstr += _po_unquote(lines[index])
                index += 1
        if msgid:
            units.append({"key": f"msg_{unit_index}", "source": msgid, "target": msgstr})
            unit_index += 1


def _extract_xml(raw: str, ext: str, units: List[Dict[str, str]]) -> None:
    root = ET.fromstring(raw)
    if ext == ".ts":
        for index, message in enumerate(root.iter("message")):
            source = message.findtext("source") or ""
            if source.strip():
                units.append({
                    "key": f"ts_{index}",
                    "source": source,
                    "target": message.findtext("translation") or "",
                })
    elif ext == ".resx":
        for data in root.iter("data"):
            source = data.findtext("value") or ""
            key = data.attrib.get("name", "")
            if key and source.strip():
                units.append({"key": key, "source": source})
    else:
        for element in root.iter("string"):
            source = element.text or ""
            key = element.attrib.get("name", "")
            if key and source.strip():
                units.append({"key": key, "source": source})


def extract_file(file_path: str) -> List[Dict[str, str]]:
    p = Path(file_path)
    ext = p.suffix.lower()
    raw = p.read_text(encoding="utf-8")
    units: List[Dict[str, str]] = []
    if ext in {".json", ".arb"}:
        _walk_structured(json.loads(raw), "", units, ext == ".arb")
    elif ext in {".yaml", ".yml"}:
        _walk_structured(yaml.safe_load(raw), "", units)
    elif ext == ".toml":
        _walk_structured(tomllib.loads(raw), "", units)
    elif ext in {".po", ".pot"}:
        _extract_po(raw, units)
    elif ext in {".xml", ".resx", ".ts"}:
        _extract_xml(raw, ext, units)
    elif ext in {".ini", ".cfg", ".conf", ".properties"}:
        section = ""
        is_properties = ext == ".properties"
        for line in raw.splitlines():
            stripped = line.strip()
            comment = stripped.startswith("#") or (not is_properties and stripped.startswith(";")) or (is_properties and stripped.startswith("!"))
            if not stripped or comment:
                continue
            if not is_properties and stripped.startswith("[") and stripped.endswith("]"):
                section = stripped[1:-1].strip()
                continue
            separators = [pos for pos in (line.find("="), line.find(":") if is_properties else -1) if pos >= 0]
            if separators:
                pos = min(separators)
                key = line[:pos].strip()
                value = line[pos + 1:].strip()
                full_key = f"{section}.{key}" if section else key
                if full_key and value:
                    units.append({"key": full_key, "source": value})
    return units


def _safe_patch_id(patch_id: str) -> str:
    s = patch_id.strip()
    if not s or s in (".", "..") or any(c in s for c in ("/", "\\", ":")):
        raise ValueError(f"Unsafe patch_id: {patch_id}")
    return s

def _safe_rel_dest(root: Path, rel: str) -> Path:
    if not rel or os.path.isabs(rel) or ":" in rel:
        raise ValueError(f"Unsafe relative path: {rel}")
    real_root = os.path.realpath(root)
    real_dest = os.path.realpath(os.path.join(real_root, rel))
    if os.path.commonpath([real_root, real_dest]) != real_root or real_dest == real_root:
        raise ValueError(f"Path escapes target_dir: {rel}")
    return Path(real_dest)

def patch_dir(target_dir: str, files_map: Dict[str, str], patch_id: str = "default") -> int:
    root = Path(target_dir)
    if not root.is_dir():
        raise FileNotFoundError(f"Target directory not found: {target_dir}")
    patch_id = _safe_patch_id(patch_id)
    bdir = root / ".lexipatch_backup" / patch_id
    bdir.mkdir(parents=True, exist_ok=True)
    record_path = bdir / "backup_manifest.json"
    entries: Dict[str, bool] = {}
    if record_path.exists():
        entries = json.loads(record_path.read_text(encoding="utf-8")).get("entries", {})

    count = 0
    for rel, content in files_map.items():
        dest = _safe_rel_dest(root, rel)
        if rel not in entries:
            if dest.exists():
                bak = _safe_rel_dest(bdir, rel)
                bak.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(dest, bak)
                entries[rel] = True
            else:
                entries[rel] = False
        dest.parent.mkdir(parents=True, exist_ok=True)
        with dest.open("w", encoding="utf-8", newline="") as stream:
            stream.write(content)
        count += 1

    record_path.write_text(json.dumps({"patch_id": patch_id, "entries": entries}, indent=2), encoding="utf-8")
    return count


def restore_dir(target_dir: str, patch_id: str = "default") -> int:
    root = Path(target_dir)
    patch_id = _safe_patch_id(patch_id)
    bdir = root / ".lexipatch_backup" / patch_id
    record_path = bdir / "backup_manifest.json"
    if not record_path.exists():
        raise FileNotFoundError("Backup manifest not found")
    entries: Dict[str, bool] = json.loads(record_path.read_text(encoding="utf-8")).get("entries", {})
    restored = 0
    for rel, existed in entries.items():
        dest = _safe_rel_dest(root, rel)
        if existed:
            bak = _safe_rel_dest(bdir, rel)
            if bak.exists():
                dest.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(bak, dest)
                restored += 1
        elif dest.exists():
            dest.unlink()
            restored += 1
    shutil.rmtree(bdir, ignore_errors=True)
    return restored


def main() -> int:
    if sys.platform == "win32":
        for _s in (sys.stdout, sys.stderr):
            if hasattr(_s, "reconfigure"):
                try: _s.reconfigure(encoding="utf-8", errors="replace")
                except Exception: pass
    parser = argparse.ArgumentParser(prog="lexipatch", description="译铸 LexiPatch CLI v2.0.2")
    parser.add_argument("-V", "--version", action="version", version="lexipatch 2.0.2")
    sub = parser.add_subparsers(dest="cmd")

    p_scan = sub.add_parser("scan", help="扫描目录内可汉化资源文件")
    p_scan.add_argument("dir", help="目标软件目录")

    p_ext = sub.add_parser("extract", help="提取单个资源文件中的词条")
    p_ext.add_argument("file", help="资源文件路径")

    p_qa = sub.add_parser("qa", help="校验原文与译文的占位符一致性")
    p_qa.add_argument("source", help="原文")
    p_qa.add_argument("target", help="译文")

    p_restore = sub.add_parser("restore", help="还原 .lexipatch_backup 备份")
    p_restore.add_argument("dir", help="目标软件目录")
    p_restore.add_argument("--id", default="default", help="补丁 ID")

    args = parser.parse_args()
    if args.cmd == "scan":
        print(json.dumps(scan_directory(args.dir), ensure_ascii=False, indent=2))
        return 0
    if args.cmd == "extract":
        print(json.dumps(extract_file(args.file), ensure_ascii=False, indent=2))
        return 0
    if args.cmd == "qa":
        warn = validate_placeholders(args.source, args.target)
        print(json.dumps({"ok": warn is None, "warning": warn}, ensure_ascii=False))
        return 0 if warn is None else 2
    if args.cmd == "restore":
        n = restore_dir(args.dir, args.id)
        print(f"Restored {n} files.")
        return 0
    parser.print_help()
    return 0


if __name__ == "__main__":
    sys.exit(main())
