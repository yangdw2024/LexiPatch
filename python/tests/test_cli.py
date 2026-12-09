import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from lexipatch.cli import extract_file, patch_dir, restore_dir, scan_directory, validate_placeholders


class TestLexiPatchCli(unittest.TestCase):
    def test_qa_placeholders(self):
        self.assertIsNone(validate_placeholders("Hello {name} %d", "你好 {name} %d"))
        warn = validate_placeholders("Hello {name} %d", "你好 %d")
        self.assertIsNotNone(warn)
        self.assertIn("{name}", warn)

    def test_scan_extract_patch_and_restore(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cfg = root / "locales" / "en.json"
            cfg.parent.mkdir(parents=True)
            original = '{"menu": {"file": "File"}}\n'
            cfg.write_text(original, encoding="utf-8")

            scanned = scan_directory(str(root))
            self.assertEqual(len(scanned), 1)
            self.assertEqual(scanned[0]["relPath"], "locales/en.json")

            units = extract_file(str(cfg))
            self.assertEqual(units, [{"key": "menu.file", "source": "File"}])

            patched = '{"menu": {"file": "文件"}}\n'
            self.assertEqual(patch_dir(str(root), {"locales/en.json": patched}, "t1"), 1)
            self.assertEqual(cfg.read_text(encoding="utf-8"), patched)

            self.assertEqual(restore_dir(str(root), "t1"), 1)
            self.assertEqual(cfg.read_text(encoding="utf-8"), original)


if __name__ == "__main__":
    unittest.main()


def test_patch_and_restore_reject_traversal(tmp_path):
    from lexipatch.cli import patch_dir, restore_dir
    import pytest
    with pytest.raises(ValueError):
        patch_dir(str(tmp_path), {"../evil.json": "{}"}, "p1")
    with pytest.raises(ValueError):
        patch_dir(str(tmp_path), {"ok.json": "{}"}, "../evil_id")
    with pytest.raises(ValueError):
        restore_dir(str(tmp_path), "../evil_id")
