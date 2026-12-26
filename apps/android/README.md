# Windmill for Android

The app's screens, and what speaks to the system. Its design is [android.md](../../docs/foundation/android.md); what it
does below the screens is Rust, in [packages/device](../../packages/device/ARCHITECTURE.md).

| Module | What it holds |
|---|---|
| `core` | the Rust library for a phone and the Kotlin it is called through, both made by the build; nothing is written by hand |
| `app` | the one activity, what fails told to Sentry, and until step 6 of android.md §12 a page that says what the library costs |

`drive/` holds the program that runs the app on a phone from the Mac, and the one that starts an emulator for it on
GitHub's machines.

## What a build needs

- **JDK 21**, named by `JAVA_HOME`.
- **The Android SDK**, named by `ANDROID_HOME` or by `sdk.dir` in `local.properties`: `platforms;android-37.2`,
  `build-tools;37.0.0`, `platform-tools` and `ndk;30.0.16248370`. Gradle fetches none of them: it stops at a missing one.
  A platform unpacked by hand is a missing one until it holds the `package.xml` that Google's `sdkmanager` writes.
- **Rust**, by rustup, with the target of the phone: `rustup target add aarch64-linux-android`, inside `packages/device`.

The versions of everything else stand in `gradle/libs.versions.toml`, and Gradle's own in the wrapper.

| Command, from `apps/android` | What it does |
|---|---|
| `./gradlew :core:testProbeUnitTest` | the binding on the Mac: every shared case through it. It builds nothing for a phone |
| `./gradlew :app:testProbeUnitTest` | the app's own tests on the Mac: what a report of a failure holds |
| `./gradlew :app:assembleRelease` | the app that ships, unsigned |
| `./gradlew :app:assembleProbe` | the same with the probe in it, signed with a key of this machine's |
| `./check-app.sh release` | the built app's processors, size, pages, symbols and permissions, that all its traffic is encrypted, and that the probe is not in it |
| `node drive/probe.mjs` | builds the probe, waits for a phone on the cable, and says what only a phone can show |

`-Pwindmill.abis=x86_64` builds for an emulator instead of a phone. Cargo builds in `packages/device/target`, or where
`CARGO_TARGET_DIR` says.

## The probe

A build of its own, `probe`: the release, shrunk and optimised alike, with the feature `probe` of `device_android` and the
page `ProbeActivity`. It answers the shared cases of the products on the phone's processor, times the calls a screen will
make, and fails in the three ways an app can. `drive/probe.mjs` reads all of it, so nobody has to look at the page.
What goes with it, and when, is in [packages/device/ARCHITECTURE.md](../../packages/device/ARCHITECTURE.md).

## What fails

`FailureReports` tells it to Sentry, and [ANDROID_OBSERVABILITY.md](../../docs/ANDROID_OBSERVABILITY.md) says what is told
and what a report may hold. `-Pwindmill.sentryDsn=` names where; a build without it reports nothing.

## CI

`.github/workflows/android.yml` runs on a change to this folder, `packages/device` or `packages/products`: the checks of
`packages/device`, the binding on Linux, the release and its check, and the drive on an emulator with the newest Android
and pages of 16 KB. Each night the drive runs on Android 11, the oldest the app serves; GitHub keeps a night only for
`main`, so until the app is there it runs after each merge into `android-app`. An emulator says nothing about speed, so
the figures it prints are not a phone's.
