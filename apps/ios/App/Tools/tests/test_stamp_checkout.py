from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest


sys.path.insert(0, str(Path(__file__).parents[1]))
import stamp_checkout


class StampCheckoutTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        self.git("init", "-q")
        (self.root / "Sources").mkdir()
        (self.root / "Sources/A.swift").write_text("let a = 1\n")
        (self.root / "Sources/B.swift").write_text("let b = 2\n")
        (self.root / "Link.swift").symlink_to("Sources/A.swift")
        self.commit()

    def git(self, *arguments):
        return subprocess.run(["git", "-C", str(self.root), *arguments], check=True, capture_output=True, text=True).stdout

    def commit(self):
        self.git("add", "-A")
        self.git("-c", "user.name=CI", "-c", "user.email=ci@example.invalid", "commit", "-q", "-m", "files")

    def mtime(self, path):
        return (self.root / path).stat().st_mtime_ns

    def test_each_file_takes_the_time_of_its_content_and_a_change_moves_it(self):
        self.assertEqual(2, stamp_checkout.stamp(self.root))
        blob = self.git("rev-parse", "HEAD:Sources/A.swift").strip()
        self.assertEqual(stamp_checkout.moment(blob), self.mtime("Sources/A.swift"))
        before = {path: self.mtime(path) for path in ("Sources/A.swift", "Sources/B.swift")}
        link = (self.root / "Link.swift").lstat().st_mtime_ns
        (self.root / "Sources/B.swift").write_text("let b = 2\n")
        (self.root / "Sources/A.swift").write_text("let a = 9\n")
        self.commit()
        stamp_checkout.stamp(self.root)
        self.assertEqual(before["Sources/B.swift"], self.mtime("Sources/B.swift"))
        self.assertNotEqual(before["Sources/A.swift"], self.mtime("Sources/A.swift"))
        self.assertEqual(link, (self.root / "Link.swift").lstat().st_mtime_ns)

    def test_headers_and_module_maps_keep_a_time_no_older_than_the_stamp(self):
        for name in ("Shim.h", "Shim.hpp", "module.modulemap", "Table.inc"):
            (self.root / "Sources" / name).write_text("int shim(void);\n")
        self.commit()
        started = time.time_ns()
        stamp_checkout.stamp(self.root)
        for name in ("Shim.h", "Shim.hpp", "module.modulemap", "Table.inc"):
            self.assertGreaterEqual(self.mtime(f"Sources/{name}"), started)
        blob = self.git("rev-parse", "HEAD:Sources/B.swift").strip()
        self.assertEqual(stamp_checkout.moment(blob), self.mtime("Sources/B.swift"))

    def test_a_checkout_with_changes_is_refused(self):
        (self.root / "Sources/A.swift").write_text("let a = 3\n")
        with self.assertRaises(SystemExit):
            stamp_checkout.stamp(self.root)


if __name__ == "__main__":
    unittest.main()
