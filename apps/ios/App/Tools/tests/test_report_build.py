from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


sys.path.insert(0, str(Path(__file__).parents[1]))
import report_build


class ReportBuildTests(unittest.TestCase):
    def test_each_swift_file_counts_once_and_a_busy_cached_build_warns(self):
        lines = [
            "SwiftCompile normal arm64 (in target 'Windmill' from project 'Windmill')\n",
            "SwiftCompile normal arm64 Compiling\\ ChangeBlock.swift /src/App/ChangeBlock.swift (in target 'Windmill')\n",
            "SwiftCompile normal arm64 /src/App/ChangeBlock.swift (in target 'Windmill' from project 'Windmill')\n",
            "SwiftCompile normal arm64 /src/App/Room.swift (in target 'Windmill' from project 'Windmill')\n",
            "Ld /build/Windmill.debug.dylib normal\n",
        ]
        self.assertEqual(2, report_build.compiled(lines))
        line, notes = report_build.report("App tests build", "ios-app-build-27A-2026-12-01", 2, 75.4)
        self.assertEqual("App tests build: cache ios-app-build-27A-2026-12-01, 2 Swift files compiled, 1 min 15 s", line)
        self.assertEqual([f"::notice title=App tests build::{line}"], notes)
        _, notes = report_build.report("App tests build", "ios-app-build-27A-2026-12-01", 301, 75)
        self.assertEqual("::warning title=App tests build::301 Swift files compiled over the cached build "
                         "ios-app-build-27A-2026-12-01", notes[1])
        line, notes = report_build.report("App tests build", "", 865, 587)
        self.assertEqual(("App tests build: cache miss, 865 Swift files compiled, 9 min 47 s", 1), (line, len(notes)))

    def test_the_build_s_output_passes_through_and_its_status_is_kept(self):
        with tempfile.NamedTemporaryFile("r") as summary:
            script = "print('SwiftCompile normal arm64 /src/A.swift (in target)'); raise SystemExit(65)"
            result = subprocess.run([sys.executable, str(Path(__file__).parents[1] / "report_build.py"), "--label", "Build",
                                     "--cache", "", "--", sys.executable, "-c", script], capture_output=True, text=True,
                                    env={"GITHUB_STEP_SUMMARY": summary.name, "PATH": "/usr/bin:/bin"})
            self.assertEqual(65, result.returncode)
            self.assertIn("SwiftCompile normal arm64 /src/A.swift (in target)\n", result.stdout)
            self.assertIn("::notice title=Build::Build: cache miss, 1 Swift files compiled, 0 min 0 s", result.stdout)
            self.assertEqual("Build: cache miss, 1 Swift files compiled, 0 min 0 s\n\n", summary.read())


if __name__ == "__main__":
    unittest.main()
