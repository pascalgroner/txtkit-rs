"""Tests for tools/release_notes.py: python -m unittest discover -s tools"""
import tempfile
import unittest
from pathlib import Path

import release_notes as rn

LOG = "# Changelog\n\nintro\n\n## [0.9.2] - 2026-01-02\n\n### Fixed\n- b\n\n## [0.9.1] - 2026-01-01\n\n### Added\n- a\n"


class Fragments(unittest.TestCase):
    def make(self, files):
        d = Path(tempfile.mkdtemp())
        for name, text in files.items():
            (d / name).write_text(text, encoding="utf-8")
        return d

    def test_read_sorted_and_readme_skipped(self):
        d = self.make({"b.md": "Fixed\n- x\n", "a.md": "Added\n- y\n- z\n", "README.md": "# not one\n"})
        got = rn.read_fragments(d)
        self.assertEqual([(n, c) for n, c, _ in got], [("a.md", "Added"), ("b.md", "Fixed")])
        self.assertEqual(got[0][2], ["- y", "- z"])

    def test_bad_fragment_is_refused(self):
        with self.assertRaises(ValueError):
            rn.read_fragments(self.make({"a.md": "- no category\n"}))

    def test_one_fragment_with_several_categories(self):
        d = self.make({"a.md": "Added\n- y\n\n### Changed\n- x\n  more\n"})
        got = rn.read_fragments(d)
        self.assertEqual([(c, b) for _, c, b in got], [("Added", ["- y"]), ("Changed", ["- x", "  more"])])

    def test_stray_lines_are_refused(self):
        for text in ("Added\n- y\nChangd\n- x\n", "Added\n- y\nChanged\n", "Added\nplain text\n", ""):
            with self.assertRaises(ValueError, msg=repr(text)):
                rn.read_fragments(self.make({"a.md": text}))

    def test_render_orders_categories(self):
        frags = [("1", "Fixed", ["- f"]), ("2", "Added", ["- a"]), ("3", "Zeta", ["- z"]), ("4", "Added", ["- a2"])]
        text = rn.render("0.9.3", "2026-01-03", frags)
        self.assertEqual(text, "## [0.9.3] - 2026-01-03\n\n### Added\n- a\n- a2\n\n### Fixed\n- f\n\n### Zeta\n- z\n")

    def test_collect_puts_section_on_top_and_notes_find_it(self):
        out = rn.collect(LOG, "0.9.3", "2026-01-03", [("1", "Added", ["- n"])])
        self.assertLess(out.index("## [0.9.3]"), out.index("## [0.9.2]"))
        self.assertTrue(out.startswith("# Changelog\n\nintro\n\n## [0.9.3]"))
        self.assertIn("- n", rn.notes(out, "0.9.3", "0.9.2"))
        self.assertNotIn("- b", rn.notes(out, "0.9.3", "0.9.2"))

    def test_collect_refuses_duplicate_version_and_empty(self):
        with self.assertRaises(ValueError):
            rn.collect(LOG, "0.9.2", "d", [("1", "Added", ["- n"])])
        with self.assertRaises(ValueError):
            rn.collect(LOG, "0.9.3", "d", [])

    def test_release_needs_changelog_and_readme(self):
        readme = "# app\n\n## What's new in 0.9.2\n"
        self.assertEqual(rn.problems(LOG, readme, "0.9.2"), [])
        self.assertEqual(len(rn.problems(LOG, readme, "0.9.1")), 1)
        self.assertEqual(len(rn.problems(LOG, readme, "0.9.3")), 2)
        self.assertEqual(len(rn.problems(LOG, readme.replace("0.9.2", "0.9.21"), "0.9.2")), 1)
        self.assertEqual(len(rn.problems("## [0.9.2] - d\n", readme, "0.9.2")), 1)


if __name__ == "__main__":
    unittest.main()
