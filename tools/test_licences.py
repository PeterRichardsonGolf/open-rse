#!/usr/bin/env python3
"""Tests of tools/licences.py: python3 -I tools/test_licences.py"""
import pathlib
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import licences  # noqa: E402


class Licences(unittest.TestCase):
    def setUp(self):
        t = tempfile.TemporaryDirectory()
        self.addCleanup(t.cleanup)
        self.dir = pathlib.Path(t.name)
        self.packages, self.nodes = [], []
        self.add("app", "0BSD", {"LICENSE": "ours"})

    def add(self, name, licence, files=(), kind="lib", needs=(), version="1.0.0"):
        folder = self.dir / f"{name}-{version}"
        for path, text in dict(files).items():
            (folder / path).parent.mkdir(parents=True, exist_ok=True)
            (folder / path).write_text(text)
        folder.mkdir(exist_ok=True)
        self.packages.append({"id": name, "name": name, "version": version, "license": licence, "repository": f"https://example.org/{name}", "manifest_path": str(folder / "Cargo.toml"), "targets": [{"kind": [kind]}]})
        self.nodes.append({"id": name, "deps": [{"pkg": n, "dep_kinds": [{"kind": k}]} for n, k in needs]})

    def needs(self, *needs):
        self.nodes[0]["deps"] = [{"pkg": n, "dep_kinds": [{"kind": k}]} for n, k in needs]

    def text(self):
        return licences.text({"packages": self.packages, "resolve": {"root": "app", "nodes": self.nodes}})

    def test_every_linked_library_is_named_with_its_text_once(self):
        self.add("one", "MIT", {"LICENSE-MIT": "MIT text, by One\n"}, needs=[("two", None)])
        self.add("two", "MIT", {"LICENSE": "MIT text, by One"})
        self.needs(("one", None))
        text = self.text()
        self.assertEqual(text.count("MIT text, by One"), 1)
        self.assertIn("one 1.0.0", text)
        self.assertIn("two 1.0.0", text)
        self.assertNotIn("app 1.0.0", text)

    def test_what_only_builds_or_tests_is_left_out(self):
        for name, kind, target in (("builds", "build", "lib"), ("tests", "dev", "lib"), ("macro", None, "proc-macro")):
            self.add(name, "MIT", {"LICENSE": name}, kind=target)
        self.needs(("builds", "build"), ("tests", "dev"), ("macro", None))
        for name in ("builds", "tests", "macro"):
            self.assertNotIn(name + " 1.0.0", self.text())

    def test_sdl_is_linked_though_it_comes_by_a_build_dependency(self):
        self.add("sdl3-src", "Zlib", {"SDL/LICENSE.txt": "zlib text", "SDL/src/hidapi/LICENSE-bsd.txt": "bsd text", "SDL/src/hidapi/LICENSE-gpl3.txt": "gpl text"})
        self.needs(("sdl3-src", "build"))
        text = self.text()
        self.assertIn("zlib text", text)
        self.assertIn("bsd text", text)
        self.assertNotIn("gpl text", text)

    def test_a_library_without_a_file_gets_the_licences_own_words(self):
        for name, licence, words in (("a", "MIT OR Apache-2.0", "Apache License"), ("b", "MIT/Apache-2.0", "Apache License"), ("c", "MPL-2.0", "Mozilla Public License"), ("d", "BSL-1.0", "Boost Software License")):
            self.add(name, licence)
            self.needs((name, None))
            text = self.text()
            self.assertIn(name + " 1.0.0", text)
            self.assertIn(words, text)

    def test_a_library_nobody_can_answer_for_stops_the_package(self):
        self.add("odd", "MIT")
        self.needs(("odd", None))
        with self.assertRaises(SystemExit):
            self.text()

    def test_a_joined_licence_needs_every_part(self):
        self.add("fonts", "(MIT OR Apache-2.0) AND OFL-1.1")
        self.needs(("fonts", None))
        with self.assertRaises(SystemExit):
            self.text()
        (self.dir / "fonts-1.0.0/fonts").mkdir()
        (self.dir / "fonts-1.0.0/fonts/OFL.txt").write_text("font text")
        text = self.text()
        self.assertIn("font text", text)
        self.assertIn("Apache License", text)

    def test_one_parts_own_file_does_not_answer_for_the_others(self):
        self.add("fonts", "MIT AND OFL-1.1", {"LICENSE-MIT": "MIT text"})
        self.needs(("fonts", None))
        with self.assertRaises(SystemExit):
            self.text()
        (self.dir / "fonts-1.0.0/OFL.txt").write_text("font text")
        text = self.text()
        self.assertIn("MIT text", text)
        self.assertIn("font text", text)

    def test_a_fonts_own_file_at_the_top_does_not_answer_for_the_code(self):
        self.add("font", "MIT AND OFL-1.1", {"LICENSE-OFL": "font text"})
        self.needs(("font", None))
        with self.assertRaises(SystemExit):
            self.text()

    def test_one_plain_file_answers_for_all_its_parts(self):
        self.add("both", "MIT AND OFL-1.1", {"LICENSE": "both texts"})
        self.needs(("both", None))
        self.assertIn("both texts", self.text())

    def test_a_folder_without_a_licence_stops_the_package(self):
        (self.dir / "compiler").mkdir()
        with self.assertRaises(SystemExit):
            licences.text({"packages": self.packages, "resolve": {"root": "app", "nodes": self.nodes}}, [self.dir / "compiler"])

    def test_the_source_of_a_mozilla_library_is_named(self):
        self.add("m", "MPL-2.0")
        self.needs(("m", None))
        self.assertIn("https://crates.io/crates/m/1.0.0", self.text())

    def test_no_folder_of_the_build_machine_is_in_it(self):
        self.add("one", "MIT", {"LICENSE": "words"})
        self.needs(("one", None))
        self.assertNotIn(str(self.dir), self.text())


if __name__ == "__main__":
    unittest.main()
