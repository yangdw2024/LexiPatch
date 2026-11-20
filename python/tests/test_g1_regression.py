import re
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "python"))

from lexipatch.cli import (  # noqa: E402
    patch_dir,
    restore_dir,
    scan_directory,
    validate_placeholders,
)

FIXTURES = ROOT / "tests" / "fixtures"


class ScanContractTests(unittest.TestCase):
    def test_scan_reports_supported_empty_invalid_and_nested_files(self):
        expected = {
            "empty.ini": ("empty", 0),
            "empty.xml": ("invalid", 0),
            "invalid.json": ("invalid", 0),
            "nested/deep/placeholders.json": ("translatable", 3),
            "nested/normal.ini": ("translatable", 3),
            "qt_states.ts": ("translatable", 3),
            "sample.po": ("translatable", 1),
            "sample.properties": ("translatable", 2),
            "sample.resx": ("translatable", 1),
            "sample.toml": ("translatable", 1),
            "sample.yaml": ("translatable", 2),
        }
        results = {item["relPath"]: item for item in scan_directory(str(FIXTURES))}
        self.assertNotIn("unsupported.txt", results)
        self.assertEqual(set(results), set(expected))
        for rel, (status, count) in expected.items():
            with self.subTest(file=rel):
                self.assertEqual(results[rel].get("status"), status)
                self.assertEqual(results[rel].get("previewUnitCount"), count)
        self.assertTrue(results["invalid.json"].get("error"))


class QaContractTests(unittest.TestCase):
    def test_placeholders_and_special_characters_match_rust_behavior(self):
        source = "Hello {name}: %d <b>items</b>\\nNext\\t{{token}}"
        target = "{name}，你好：%d <b>个项目</b>\\n下一行\\t{{token}}"
        self.assertIsNone(validate_placeholders(source, target))
        self.assertIn("{name}", validate_placeholders("Hello {name}, %d", "你好，%d"))
        self.assertIn("%s", validate_placeholders("Hello {name}", "你好 {name} %s"))
        self.assertIsNotNone(validate_placeholders("Hello %d", "你好 %s"))
        self.assertIsNotNone(validate_placeholders("%s / %s", "值 %s"))
        self.assertIsNone(validate_placeholders("Hello {name}", "  "))


class PatchRestoreTests(unittest.TestCase):
    def test_existing_and_new_files_restore_exactly(self):
        with tempfile.TemporaryDirectory(prefix="lexipatch_python_") as tmp:
            root = Path(tmp)
            original = b"; original\r\nfile = File\r\n"
            target = root / "nested" / "app.ini"
            target.parent.mkdir()
            target.write_bytes(original)
            unrelated = root / "unrelated.bin"
            unrelated.write_bytes(bytes([0, 255, 1, 128]))

            files_map = {
                "nested/app.ini": "; patched\r\nfile = 文件\r\n",
                "new.ini": "new = file\n",
            }
            self.assertEqual(patch_dir(str(root), files_map, "test"), 2)
            self.assertEqual(target.read_bytes(), files_map["nested/app.ini"].encode("utf-8"))
            self.assertTrue((root / "new.ini").is_file())

            self.assertEqual(restore_dir(str(root), "test"), 2)
            self.assertEqual(target.read_bytes(), original)
            self.assertFalse((root / "new.ini").exists())
            self.assertEqual(unrelated.read_bytes(), bytes([0, 255, 1, 128]))


class RepositoryContractTests(unittest.TestCase):
    def test_no_machine_specific_build_or_bootstrap_paths(self):
        build_files = [
            ROOT / ".cargo" / "config.toml",
            ROOT / ".cargo" / "config",
            ROOT / "Cargo.toml",
            ROOT / "src-tauri" / "Cargo.toml",
            ROOT / "patcher-stub" / "Cargo.toml",
            ROOT / ".github" / "workflows" / "release.yml",
            ROOT / ".trae" / "install-node.ps1",
        ]
        for path in build_files:
            if path.exists():
                text = path.read_text(encoding="utf-8")
                with self.subTest(path=path.relative_to(ROOT).as_posix()):
                    self.assertIsNone(re.search(r"\b[A-Za-z]:[\\/]", text))
        cargo_config = ROOT / ".cargo" / "config.toml"
        if cargo_config.exists():
            self.assertNotIn("link.exe", cargo_config.read_text(encoding="utf-8").lower())

    def test_lockfile_matches_application_manifest(self):
        lock = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))
        manifest = tomllib.loads((ROOT / "src-tauri" / "Cargo.toml").read_text(encoding="utf-8"))
        versions = {p["name"]: p["version"] for p in lock["package"]}
        self.assertEqual(versions["transcore-app"], manifest["package"]["version"])

    def test_python_caches_are_not_tracked_and_are_ignored(self):
        tracked = subprocess.run(
            ["git", "ls-files", "*__pycache__*", "*.pyc"],
            cwd=ROOT,
            check=True,
            capture_output=True,
            text=True,
        ).stdout.splitlines()
        self.assertEqual(tracked, [])
        gitignore = (ROOT / ".gitignore").read_text(encoding="utf-8")
        self.assertIn("__pycache__/", gitignore)
        self.assertIn("*.py[cod]", gitignore)


if __name__ == "__main__":
    unittest.main()
