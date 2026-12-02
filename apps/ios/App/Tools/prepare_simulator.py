import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
import time

APP = "works.windmill.app"
AUTOMATION = ("ApplicationAccessibilityEnabled", "AutomationEnabled")
STATUS_BAR = ("--time", "9:41", "--dataNetwork", "wifi", "--wifiMode", "active", "--wifiBars", "3",
              "--cellularMode", "active", "--cellularBars", "4", "--batteryState", "charged", "--batteryLevel", "100")
# iOS 27.0 is the newest runtime Xcode 27.1 runs that carries an iPhone 17: its own iOS 27.1 runtime carries only the iPhone Duo,
# and the image's iOS 27.2 runtime needs Xcode 27.2.
DEVICE_TYPE = "com.apple.CoreSimulator.SimDeviceType.iPhone-17"
RUNTIME = "com.apple.CoreSimulator.SimRuntime.iOS-27-0"
# A first boot takes 2 to 6 minutes on a runner, and a fresh runner's first simctl call, the cache key's or a create or
# delete, starts CoreSimulator and the runtime, which can take minutes. A device that fails or outlasts a limit is
# deleted and a fresh one made once more, under a new name when the failed one could not be deleted. An attempt lasts at
# most its create and delete, its boot and the boot's wait, and the writes and reads that share one limit; unpacking a
# settled device has a limit of its own, and the workflow's step limit holds every attempt.
DEVICE_SECONDS = 5 * 60
SIMCTL_SECONDS = 2 * 60
BOOT_SECONDS = 7 * 60
SETTINGS_SECONDS = 4 * 60
UNPACK_SECONDS = 2 * 60
ATTEMPTS = 2
ATTEMPT_SECONDS = 2 * DEVICE_SECONDS + SIMCTL_SECONDS + BOOT_SECONDS + SETTINGS_SECONDS
# A first boot keeps a runner's cores busy for some 20 minutes with work no test needs: poster and widget snapshots,
# Spotlight and Screen Time extraction, Siri and Shortcuts setup. Main keeps a device that finished that work; a copy of
# it skips the work a device does once, though every boot draws its posters and widgets again. A device has settled once
# its own processes, each a child of its launchd_sim, used under a fifth of a core in each of three straight minutes;
# one still busy after 40 minutes is kept as it is. The archive leaves out the models mobileassetd downloads, some
# 1.2 GB that a copy fetches again in its first minutes, and the unified log.
SAMPLE_SECONDS = 5
QUIET_CPU_SECONDS = 12
QUIET_MINUTES = 3
SETTLE_SECONDS = 40 * 60
ARCHIVE_SECONDS = 10 * 60
LEFT_OUT = ("data/private/var/MobileAsset/AssetsV2", "data/var/db/uuidtext", "data/var/db/diagnostics")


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


def prepare(device, devices):
    seed(devices / device / "data/Library/Preferences", first_boot_preferences(datetime.now(timezone.utc)))
    subprocess.run(["defaults", "write", "com.apple.iphonesimulator", "ConnectHardwareKeyboard", "-bool", "false"], check=True)
    simctl("boot", device)
    simctl("bootstatus", device, "-b", timeout=BOOT_SECONDS)
    # The first boot rewrites some seeded domains, so what the tests rely on is written again and read back, one call at a time.
    deadline = time.monotonic() + SETTINGS_SECONDS
    def setting(*arguments):
        return simctl(*arguments, timeout=max(deadline - time.monotonic(), 1))
    setting("spawn", device, "launchctl", "setenv", "TZ", "UTC")
    setting("spawn", device, "defaults", "write", "NSGlobalDomain", "AppleLanguages", "-array", "en")
    setting("spawn", device, "defaults", "write", "NSGlobalDomain", "AppleLocale", "-string", "en_US")
    for name in AUTOMATION:
        setting("spawn", device, "defaults", "write", "com.apple.Accessibility", name, "-bool", "true")
    setting("ui", device, "appearance", "light")
    setting("ui", device, "content_size", "large")
    setting("status_bar", device, "override", *STATUS_BAR)
    kept = {
        "TZ": setting("getenv", device, "TZ"),
        "AppleLocale": setting("spawn", device, "defaults", "read", "NSGlobalDomain", "AppleLocale"),
        **{name: setting("spawn", device, "defaults", "read", "com.apple.Accessibility", name) for name in AUTOMATION},
    }
    expected = {"TZ": "UTC", "AppleLocale": "en_US", **{setting: "1" for setting in AUTOMATION}}
    if kept != expected:
        raise SystemExit(f"The simulator kept {kept}; UI tests need {expected}.")
    print(f"Prepared {device}: {kept}", file=sys.stderr)


def deleted(device):
    try:
        subprocess.run(["xcrun", "simctl", "delete", device], check=True, capture_output=True, timeout=DEVICE_SECONDS)
        return True
    except (subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
        print(f"Could not delete {device}: {error}", file=sys.stderr)
        return False


# The settled device is unpacked into a device set of its own in the temporary folder, which CoreSimulator can read, and
# cloned into the default set, which a running CoreSimulator does not rescan for a folder put there. The settled device's
# files name its own folder, among them the app containers' paths, so the copy's name its UDID in their place, which is as
# long; a copy that kept them would write outside its own folder.
def unpacked(name, settled, devices):
    shelf = Path(tempfile.mkdtemp(prefix="settled-simulator-"))
    try:
        subprocess.run(["tar", "-xf", str(settled), "-C", str(shelf)], check=True, capture_output=True, timeout=UNPACK_SECONDS)
        source = next(shelf.glob("*/device.plist")).parent.name
        device = simctl("--set", str(shelf), "clone", source, name, str(devices), timeout=DEVICE_SECONDS)
    finally:
        shutil.rmtree(shelf, ignore_errors=True)
    for path in (devices / device / "data").rglob("*"):
        if path.is_file() and not path.is_symlink() and os.access(path, os.R_OK | os.W_OK) \
                and source.encode() in (content := path.read_bytes()):
            path.write_bytes(content.replace(source.encode(), device.encode()))
    return device


def create(name, devices, settled=None):
    named = name
    for attempt in range(1, ATTEMPTS + 1):
        device = None
        try:
            device = (unpacked(named, settled, devices) if attempt == 1 and settled and settled.exists()
                      else simctl("create", named, DEVICE_TYPE, RUNTIME, timeout=DEVICE_SECONDS))
            prepare(device, devices)
            return device
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
            detail = error.stderr.decode(errors="replace") if isinstance(error.stderr, bytes) else error.stderr or ""
            print(f"Attempt {attempt} at {named!r} failed: {error}\n{detail.strip()[-2000:]}", file=sys.stderr)
        except BaseException:
            if device:
                deleted(device)
            raise
        if device is None or not deleted(device):
            named = f"{name} {attempt + 1}"
    raise SystemExit(f"No simulator named {name!r} booted in {ATTEMPTS} attempts.")


def cpu_seconds(clock):
    days, _, rest = clock.rpartition("-")
    seconds = 0.0
    for part in rest.split(":"):
        seconds = seconds * 60 + float(part)
    return seconds + 86400 * int(days or 0)


def device_processes(device):
    rows = [row.split(None, 3) for row in subprocess.run(["ps", "-Ao", "pid=,ppid=,time=,args="], check=True,
                                                         capture_output=True, text=True, timeout=SIMCTL_SECONDS).stdout.splitlines()]
    launchd = {pid for pid, _, _, command in rows if command.startswith("launchd_sim ") and f"/{device}/" in command}
    return {pid: cpu_seconds(clock) for pid, parent, clock, _ in rows if launchd & {pid, parent}}


def settle(device):
    deadline = time.monotonic() + SETTLE_SECONDS
    seen, quiet, minute = device_processes(device), 0, 0
    while quiet < QUIET_MINUTES:
        if time.monotonic() > deadline:
            print(f"{device} is still busy after {SETTLE_SECONDS // 60} minutes and is kept as it is.", file=sys.stderr)
            return
        used = 0.0
        for _ in range(60 // SAMPLE_SECONDS):
            time.sleep(SAMPLE_SECONDS)
            now = device_processes(device)
            used += sum(cpu - seen.get(pid, 0.0) for pid, cpu in now.items())
            seen = now
        minute += 1
        quiet = quiet + 1 if used < QUIET_CPU_SECONDS else 0
        print(f"Minute {minute}: {device}'s processes used {used:.0f} CPU seconds", file=sys.stderr)


def keep(name, devices, settled):
    device = create(name, devices)
    try:
        settle(device)
        simctl("shutdown", device, timeout=DEVICE_SECONDS)
        settled.parent.mkdir(parents=True, exist_ok=True)
        left_out = [option for path in LEFT_OUT for option in ("--exclude", f"{device}/{path}")]
        subprocess.run(["tar", "--zstd", "-cf", str(settled), *left_out, "-C", str(devices), device], check=True,
                       capture_output=True, timeout=ARCHIVE_SECONDS)
    finally:
        deleted(device)
    print(f"Kept {device} in {settled}: {settled.stat().st_size // 2**20} MB", file=sys.stderr)


def cache_key():
    xcode = re.search(r"Build version (\S+)", subprocess.run(["xcodebuild", "-version"], check=True, capture_output=True,
                                                             text=True, timeout=SIMCTL_SECONDS).stdout)[1]
    runtimes = json.loads(simctl("list", "runtimes", "--json", timeout=DEVICE_SECONDS))["runtimes"]
    runtime = next(runtime["buildversion"] for runtime in runtimes if runtime["identifier"] == RUNTIME)
    preparation = hashlib.sha256(Path(__file__).read_bytes()).hexdigest()[:12]
    return f"ios-simulator-{xcode}-{runtime}-{preparation}"


def main():
    parser = argparse.ArgumentParser(description="Make the iPhone 17 on iOS 27.0 the iOS UI tests run on.")
    commands = parser.add_subparsers(dest="command", required=True)
    create_command = commands.add_parser("create", help="Make and prepare a device, from a settled one when given; print its UDID.")
    create_command.add_argument("name", help="The new simulator's name.")
    create_command.add_argument("--settled", type=Path, help="A settled device's archive, used when it exists.")
    keep_command = commands.add_parser("keep", help="Make a device, wait until its first boot's work is done, and archive it.")
    keep_command.add_argument("name", help="The device's name while it settles.")
    keep_command.add_argument("settled", type=Path, help="The archive to write.")
    commands.add_parser("key", help="Print the cache key of the settled device: the Xcode, the runtime and this tool.")
    arguments = parser.parse_args()
    devices = Path.home() / "Library/Developer/CoreSimulator/Devices"
    if arguments.command == "key":
        print(cache_key())
    elif arguments.command == "keep":
        keep(arguments.name, devices, arguments.settled)
    else:
        print(create(arguments.name, devices, arguments.settled))


if __name__ == "__main__":
    main()
