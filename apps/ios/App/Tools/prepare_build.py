import os
from pathlib import Path
import plistlib
import re
import subprocess
from urllib.parse import urlsplit


def configuration(settings):
    source = Path(settings["SRCROOT"])
    release = settings.get("CONFIGURATION") == "Release"
    dsn = settings.get("IOS_SENTRY_DSN", "").strip()
    if release or dsn:
        try:
            parsed = urlsplit(dsn)
            valid = (
                len(dsn) <= 2048
                and parsed.scheme in (("https",) if release else ("https", "http"))
                and parsed.hostname
                and re.fullmatch(r"[A-Za-z0-9_-]{1,128}", parsed.username or "")
                and parsed.password is None
                and re.fullmatch(r"(?:/[^/]+)*/[0-9]+", parsed.path)
                and not parsed.query
                and not parsed.fragment
                and (parsed.port is None or 1 <= parsed.port <= 65535)
            )
        except ValueError:
            valid = False
        if not valid:
            raise ValueError("Release requires a valid HTTPS IOS_SENTRY_DSN for the iOS project."
                             if release else "IOS_SENTRY_DSN must be a valid collector DSN.")

    apple_enabled = settings.get("WM_APPLE_SIGN_IN_ENABLED", "NO")
    debug_enabled = settings.get("WM_DEBUG_TELEMETRY", "NO")
    if apple_enabled not in ("YES", "NO") or debug_enabled not in ("YES", "NO"):
        raise ValueError("Capability and debug telemetry switches must be YES or NO.")
    environment = settings.get("WM_TELEMETRY_ENVIRONMENT", "") or ("production" if release else "development")
    if not re.fullmatch(r"[a-z][a-z0-9_-]{0,31}", environment):
        raise ValueError("WM_TELEMETRY_ENVIRONMENT must be a bounded environment label.")
    rails = settings.get("WM_ROADMAP_RAILS", "shared")
    if rails not in ("shared", "own"):
        raise ValueError(f'WM_ROADMAP_RAILS is "{rails}", where roadmap syncs on the "shared" composition or on its "own" rails.')
    roadmap_service = settings.get("WM_ROADMAP_SERVER_BASE_URL", "")
    if roadmap_service and release:
        raise ValueError(f'WM_ROADMAP_SERVER_BASE_URL is "{roadmap_service}" in a Release build, which syncs roadmap '
                         "with the platform's host: only a Debug build names a roadmap service of its own.")
    if roadmap_service and rails == "shared":
        raise ValueError(f'WM_ROADMAP_SERVER_BASE_URL is "{roadmap_service}" while WM_ROADMAP_RAILS is "shared": '
                         "roadmap syncs with the platform, and nothing reaches the roadmap service.")
    if roadmap_service:
        try:
            parsed = urlsplit(roadmap_service)
            origin = (
                parsed.scheme in ("https", "http")
                and parsed.hostname
                and parsed.path in ("", "/")
                and not parsed.query
                and not parsed.fragment
                and not parsed.username
                and (parsed.port is None or 1 <= parsed.port <= 65535)
            )
        except ValueError:
            origin = False
        if not origin:
            raise ValueError(f'WM_ROADMAP_SERVER_BASE_URL is "{roadmap_service}", where it is a server\'s origin, '
                             "such as http://127.0.0.1:18106.")
    revision = settings.get("WM_SOURCE_REVISION", "") or settings.get("GITHUB_SHA", "")
    if not revision:
        revision = subprocess.check_output(
            ["git", "-C", str(source), "rev-parse", "HEAD"], text=True
        ).strip()
    if not re.fullmatch(r"[A-Za-z0-9_.-]{1,64}", revision):
        raise ValueError("WM_SOURCE_REVISION must be a bounded source revision.")

    return {
        "WMSentryDSN": dsn,
        "WMSourceRevision": revision,
        "WMTelemetryEnvironment": environment,
        "WMDebugTelemetry": debug_enabled,
        "WMAppleSignInEnabled": apple_enabled,
        "WMRoadmapRails": rails,
        "WMRoadmapServerBaseURL": roadmap_service,
    }


def prepare(settings):
    metadata = configuration(settings)
    source = Path(settings["SRCROOT"])
    destination = Path(settings["DERIVED_FILE_DIR"])
    with (source / "Generated/Info.plist").open("rb") as handle:
        info = plistlib.load(handle)
    info.update(metadata)
    destination.mkdir(parents=True, exist_ok=True)
    with (destination / "Windmill.Info.plist").open("wb") as handle:
        plistlib.dump(info, handle)


if __name__ == "__main__":
    try:
        prepare(os.environ)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        raise SystemExit("error: " + str(error))
