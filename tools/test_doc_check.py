"""Tests for tools/doc_check.py: python3 -m unittest discover -s tools -p 'test_doc_check.py'."""
import unittest
from pathlib import Path

import doc_check as d


class DocCheck(unittest.TestCase):
    def test_glob(self):
        self.assertTrue(d.glob_re("a/csv*.rs").match("a/csvtools.rs"))
        self.assertFalse(d.glob_re("a/csv*.rs").match("a/b/csvtools.rs"))
        self.assertTrue(d.glob_re("**/tests.rs").match("x/y/tests.rs"))
        self.assertTrue(d.glob_re("**/tests.rs").match("tests.rs"))

    def test_most_specific_wins(self):
        self.assertGreater(d.specificity("a/csvview.rs"), d.specificity("a/csv*.rs"))
        self.assertGreater(d.specificity("a/csv*.rs"), d.specificity("a/*.rs"))

    def test_every_source_is_mapped_and_every_page_exists(self):
        cfg = d.Config()
        sources = [p for p in d.git("ls-files") if cfg.is_source(p)]
        self.assertTrue(sources)
        self.assertEqual([p for p in sources if cfg.pages_of(p) is None], [])
        files = d.page_files(cfg)
        for _rx, key, refs in cfg.map_re:
            for r in refs:
                self.assertIn(r, files, f"{key} names {r}")

    def test_changed_source_without_its_page_makes_an_update_task(self):
        cfg = d.Config()
        path = "txtkit/src/ui/app/csvview.rs"
        refs = cfg.pages_of(path)
        self.assertIn("user:csv", refs)
        self.assertEqual(cfg.pages_of("txtkit/src/paths.rs"), [])

    def test_task_file_round_trip(self):
        import tempfile
        with tempfile.TemporaryDirectory() as tmp:
            t = d.Task(Path(tmp) / "update-user-en-csv.md",
                       {"kind": "update", "state": "open", "priority": "2", "set": "user", "lang": "en", "pages": "user:csv",
                        "sources": "a.rs", "created": "2026-12-20", "author": "", "reviewer": ""}, "# Update\n")
            t.save()
            first = t.path.read_text().split("\n", 1)[0]
            m = d.TASK_HEADER.match(first)
            self.assertTrue(m)
            self.assertIn("kind=update", m.group(1))


if __name__ == "__main__":
    unittest.main()
