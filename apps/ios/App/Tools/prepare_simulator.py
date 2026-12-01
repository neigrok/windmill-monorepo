import argparse
from concurrent.futures import ThreadPoolExecutor
from datetime import datetime, timezone
from pathlib import Path
import plistlib
import subprocess
import sys

APP = "works.windmill.app"
AUTOMATION = ("ApplicationAccessibilityEnabled", "AutomationEnabled")
STATUS_BAR = ("--time", "9:41", "--dataNetwork", "wifi", "--wifiMode", "active", "--wifiBars", "3",
              "--cellularMode", "active", "--cellularBars", "4", "--batteryState", "charged", "--batteryLevel", "100")
# iOS 27.0 is the newest runtime Xcode 27.1 runs that carries an iPhone 17: its own iOS 27.1 runtime carries only the iPhone Duo,
# and the image's iOS 27.2 runtime needs Xcode 27.2.
DEVICE_TYPE = "com.apple.CoreSimulator.SimDeviceType.iPhone-17"
RUNTIME = "com.apple.CoreSimulator.SimRuntime.iOS-27-0"
# A first boot takes 2 to 6 minutes on a runner. A device that fails or outlasts a limit is deleted and a fresh one made once
# more. An attempt lasts at most a create, a boot, the writes, the reads and a delete at a minute each, and the boot's wait;
# the workflow's step limit holds every attempt.
SIMCTL_SECONDS = 60
BOOT_SECONDS = 7 * 60
ATTEMPTS = 2
ATTEMPT_SECONDS = 5 * SIMCTL_SECONDS + BOOT_SECONDS


def first_boot_preferences(now):
    return {
        ".GlobalPreferences": {
            "AppleLanguages": ["en"], "AppleLocale": "en_US",
            "KeyboardAutocorrection": False, "KeyboardPrediction": False, "KeyboardContinuousPathEnabled": False,
        },
        "com.apple.Accessibility": {setting: True for setting in AUTOMATION},
        # The simulator keeps Live Activity consent outside simctl privacy's services.
        "com.apple.liveactivitiesd": {
            "AppAuthorizationRecords": {APP: True}, "FirstResponseRecords": [APP], "SecondResponseRecords": [APP],
        },
        # The first-boot Settings notifications count as delivered, so no banner takes a test's tap.
        "com.apple.generativeexperiences.corefollowup": {
            "DateOfLastAppleIntelligenceReadinessCFU": now.replace(tzinfo=None),
            "DateOfLastNotificationAutoEnablement": (now - datetime(2001, 1, 1, tzinfo=timezone.utc)).total_seconds(),
        },
    }


def seed(preferences, policies):
    preferences.mkdir(parents=True, exist_ok=True)
    for domain, settings in policies.items():
        path = preferences / f"{domain}.plist"
        current = plistlib.loads(path.read_bytes()) if path.exists() else {}
        path.write_bytes(plistlib.dumps(current | settings))


def simctl(*arguments, timeout=SIMCTL_SECONDS):
    return subprocess.run(["xcrun", "simctl", *arguments], check=True, capture_output=True, text=True,
                          timeout=timeout).stdout.strip()


def side_by_side(commands):
    with ThreadPoolExecutor(len(commands)) as pool:
        return list(pool.map(lambda arguments: simctl(*arguments), commands))


def prepare(device, devices):
    seed(devices / device / "data/Library/Preferences", first_boot_preferences(datetime.now(timezone.utc)))
    subprocess.run(["defaults", "write", "com.apple.iphonesimulator", "ConnectHardwareKeyboard", "-bool", "false"], check=True)
    simctl("boot", device)
    simctl("bootstatus", device, "-b", timeout=BOOT_SECONDS)
    # The first boot rewrites some seeded domains, so what the tests rely on is written again and read back. A spawn mostly
    # waits on the freshly booted device, so the writes run side by side, and then the reads.
    side_by_side([
        ("spawn", device, "launchctl", "setenv", "TZ", "UTC"),
        ("spawn", device, "defaults", "write", "NSGlobalDomain", "AppleLanguages", "-array", "en"),
        ("spawn", device, "defaults", "write", "NSGlobalDomain", "AppleLocale", "-string", "en_US"),
        *[("spawn", device, "defaults", "write", "com.apple.Accessibility", setting, "-bool", "true") for setting in AUTOMATION],
        ("ui", device, "appearance", "light"),
        ("ui", device, "content_size", "large"),
        ("status_bar", device, "override", *STATUS_BAR),
    ])
    kept = dict(zip(["TZ", "AppleLocale", *AUTOMATION], side_by_side([
        ("getenv", device, "TZ"),
        ("spawn", device, "defaults", "read", "NSGlobalDomain", "AppleLocale"),
        *[("spawn", device, "defaults", "read", "com.apple.Accessibility", setting) for setting in AUTOMATION],
    ])))
    expected = {"TZ": "UTC", "AppleLocale": "en_US", **{setting: "1" for setting in AUTOMATION}}
    if kept != expected:
        raise SystemExit(f"The simulator kept {kept}; UI tests need {expected}.")
    print(f"Prepared {device}: {kept}", file=sys.stderr)


def made(name, devices):
    device = simctl("create", name, DEVICE_TYPE, RUNTIME)
    try:
        prepare(device, devices)
        return device
    except BaseException:
        subprocess.run(["xcrun", "simctl", "delete", device], capture_output=True, timeout=SIMCTL_SECONDS)
        raise


def create(name, devices):
    for attempt in range(1, ATTEMPTS + 1):
        try:
            return made(name, devices)
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
            detail = error.stderr.decode(errors="replace") if isinstance(error.stderr, bytes) else error.stderr or ""
            print(f"Attempt {attempt} at {name!r} failed: {error}\n{detail.strip()[-2000:]}", file=sys.stderr)
    raise SystemExit(f"No simulator named {name!r} booted in {ATTEMPTS} attempts.")


def main():
    parser = argparse.ArgumentParser(description="Create an iPhone 17 on iOS 27.0 and prepare it the way the iOS UI tests run on; "
                                                 "print its UDID.")
    parser.add_argument("name", help="The new simulator's name.")
    print(create(parser.parse_args().name, Path.home() / "Library/Developer/CoreSimulator/Devices"))


if __name__ == "__main__":
    main()
