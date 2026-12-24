# Which built apps the release drive starts. No program runs, so CI runs this.
from pathlib import Path
import plistlib
import tempfile
import unittest

from drive_stack import built_in_port


class BuiltInPortTest(unittest.TestCase):
    def app(self, info, extension):
        folder = tempfile.TemporaryDirectory(prefix="built-app-")
        self.addCleanup(folder.cleanup)
        app = Path(folder.name) / "Windmill.app"
        (app / "PlugIns/WorkoutActivity.appex").mkdir(parents=True)
        (app / "Info.plist").write_bytes(plistlib.dumps(info))
        (app / "PlugIns/WorkoutActivity.appex/Info.plist").write_bytes(plistlib.dumps(extension))
        return app

    def refusal(self, app):
        with self.assertRaises(SystemExit) as refused:
            built_in_port(app)
        return str(refused.exception).removeprefix(str(app) + " would leave this machine when it starts without arguments: ")

    def test_an_app_with_an_address_beyond_this_machine_in_it_is_refused(self):
        here = {"WMServerBaseURL": "http://127.0.0.1:18590", "WMSentryDSN": "https://nonproduction@127.0.0.1:1/1", "CFBundleName": "Windmill"}
        shipped = {"WMServerBaseURL": "https://windmill.example", "WMSentryDSN": "https://public@reports.example/1"}

        port = built_in_port(self.app(here, {}))
        as_shipped = self.refusal(self.app(shipped, {}))
        by_its_extension = self.refusal(self.app(here, {"Hosts": [{"Live": "wss://windmill.example/live"}]}))
        without_a_server = self.refusal(self.app({"WMServerBaseURL": ""}, {}))

        told = ". Build it with WM_SERVER_BASE_URL and IOS_SENTRY_DSN on 127.0.0.1."
        self.assertEqual(port, 18590)
        self.assertEqual(as_shipped, "WMSentryDSN https://public@reports.example/1, WMServerBaseURL https://windmill.example" + told)
        self.assertEqual(by_its_extension, "Live wss://windmill.example/live" + told)
        self.assertEqual(without_a_server, "no WMServerBaseURL" + told)


if __name__ == "__main__":
    unittest.main()
