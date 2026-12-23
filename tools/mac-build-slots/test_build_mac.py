import os
import subprocess
import tempfile
import unittest
from pathlib import Path

BUILD_MAC = Path(__file__).with_name("build_mac.py").resolve()

# Stands in for the other Mac: ssh runs its command here, in a session of its own as sshd gives it, and in a folder that plays
# the builder's home.
SSH = """#!/bin/bash
[ "$1" = -o ] && shift 2
shift
cd "$REMOTE_HOME" && HOME=$REMOTE_HOME exec perl -MPOSIX -e 'POSIX::setsid() > 0 or die; exec @ARGV' bash -c "$*"
"""
CAFFEINATE = '#!/bin/bash\nshift\nexec "$@"\n'


class BuildMacTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name).resolve()

        programs = self.folder / "programs"
        programs.mkdir()
        for name, text in {"ssh": SSH, "caffeinate": CAFFEINATE}.items():
            (programs / name).write_text(text)
            (programs / name).chmod(0o755)

        self.remote = self.folder / "remote"
        (self.remote / "windmill").mkdir(parents=True)
        self.environment = os.environ | {
            "PATH": f"{programs}:{os.environ['PATH']}",
            "REMOTE_HOME": str(self.remote),
            "BUILD_MAC_HOME": str(self.folder / "line"),
        }
        self.git(self.remote, "init", "--quiet", "--bare", "windmill/repo.git")

        self.checkout = self.folder / "checkout"
        (self.checkout / "apps").mkdir(parents=True)
        self.git(self.checkout, "init", "--quiet")
        for name in ["user.name=John Doe", "user.email=john@example.com"]:
            self.git(self.checkout, "config", *name.split("="))
        (self.checkout / ".gitignore").write_text("build-*/\nsecret\n")
        (self.checkout / "apps/original").write_text("original\n")
        self.git(self.checkout, "add", "--all")
        self.git(self.checkout, "commit", "--quiet", "-m", "Original")

    def git(self, folder: Path, *args: str) -> str:
        return subprocess.run(["git", *args], cwd=folder, check=True, stdout=subprocess.PIPE, text=True).stdout

    def build_mac(self, *args: str, **options) -> subprocess.CompletedProcess:
        return subprocess.run(
            ["python3", str(BUILD_MAC), *args],
            cwd=self.checkout / "apps", env=self.environment, capture_output=True, text=True, timeout=30, **options,
        )

    @unittest.skipUnless(Path("/usr/bin/lockf").exists(), "lockf comes with macOS")
    def test_a_job_sees_the_files_as_they_are_and_its_results_come_back(self):
        (self.checkout / "apps/original").write_text("changed\n")
        (self.checkout / "apps/added").write_text("added\n")
        (self.checkout / "secret").write_text("secret\n")
        status = self.git(self.checkout, "status", "--short")

        first = self.build_mac("run", "bash", "-c", 'cat original added; ls ..; echo "two  words" > "$BUILD_MAC_OUT/result"; exit 3')
        self.assertEqual(first.returncode, 3, first.stderr)
        self.assertEqual(first.stdout.splitlines()[1:], ["changed", "added", "apps"])
        self.assertEqual((self.checkout / "build-mac-out/run/result").read_text(), "two  words\n")
        self.assertEqual(self.git(self.checkout, "status", "--short"), status)

        (self.checkout / "apps/added").unlink()
        second = self.build_mac("run", "ls")
        self.assertEqual(second.stdout.splitlines()[1:], ["original"])

    @unittest.skipUnless(Path("/usr/bin/lockf").exists(), "lockf comes with macOS")
    def test_a_job_ends_with_the_command_that_asked_for_it(self):
        job = subprocess.Popen(
            ["python3", str(BUILD_MAC), "run", "bash", "-c", "echo $$; exec sleep 60"],
            cwd=self.checkout, env=self.environment, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True,
        )
        job.stdout.readline()
        remote_pid = int(job.stdout.readline())

        job.terminate()
        job.stdout.read()
        job.wait(timeout=20)
        job.stdout.close()

        with self.assertRaises(ProcessLookupError):
            os.kill(remote_pid, 0)

    def test_a_mac_that_cannot_be_reached_is_refused_before_the_wait(self):
        (self.folder / "programs/ssh").write_text("#!/bin/bash\nexit 255\n")

        refused = self.build_mac("build")

        self.assertEqual(refused.returncode, 75)
        self.assertEqual(
            refused.stderr.splitlines()[-1],
            "build-mac: the build Mac did not take the files; if it cannot be reached, ask the owner to wake it",
        )
        self.assertFalse((self.folder / "line").exists())


if __name__ == "__main__":
    unittest.main()
