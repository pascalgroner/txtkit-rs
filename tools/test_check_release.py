"""Tests for tools/check_release.py: python -m unittest discover -s tools"""
import hashlib
import io
import pathlib
import tempfile
import unittest
import zipfile
from contextlib import redirect_stdout

import check_release as cr


class Parts(unittest.TestCase):
    def test_newest_glibc_wins(self):
        self.assertEqual(cr.glibc_needed(b"x GLIBC_2.4\0GLIBC_2.35\0GLIBC_2.2.5"), (2, 35))
        self.assertIsNone(cr.glibc_needed(b"no versions here"))

    def test_missing_entries(self):
        names = ["p/txtkit.exe", "p/LICENSE", "p/VERSION.txt", "p/help/a.chm"]
        self.assertEqual(cr.missing_entries(names, "windows", "p/"), ["p/THIRD-PARTY-NOTICES.md"])
        self.assertIn("p/help/*", cr.missing_entries(names[:3], "windows", "p/"))

    def test_folder_with_a_wrong_checksum_and_missing_packages(self):
        d = pathlib.Path(tempfile.mkdtemp())
        name = "txtkit-9.9.9-windows-x64.zip"
        with zipfile.ZipFile(d / name, "w") as z:
            z.writestr("txtkit-9.9.9-windows-x64/VERSION.txt", "txtkit 9.9.8 (windows x64)\n")
        (d / "SHA256SUMS").write_text(f"{hashlib.sha256(b'other').hexdigest()}  {name}\n", encoding="utf-8")
        with redirect_stdout(io.StringIO()):
            problems = cr.check(d, "9.9.9")
        self.assertIn(f"{name}: checksum does not match SHA256SUMS", problems)
        self.assertIn(f"{name}: VERSION.txt does not name 9.9.9", problems)
        self.assertIn("missing package: txtkit-9.9.9-macos-universal.dmg", problems)


if __name__ == "__main__":
    unittest.main()
