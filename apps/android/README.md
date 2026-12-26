# Windmill for Android

The app's screens, and what speaks to the system. Its design is [android.md](../../docs/foundation/android.md); what it
does below the screens is Rust, in [packages/device](../../packages/device/ARCHITECTURE.md).

| Module | What it holds |
|---|---|
| `core` | the Rust library for a phone and the Kotlin it is called through, both made by the build; nothing is written by hand |
| `design` | the look: colours, type, corners and spaces, and the parts every screen is made of |
| `gallery` | every part of `design` on one page, with sample words, and a picture of each |
| `app` | the one activity, what fails told to Sentry, and until step 6 of android.md §12 a page that says what the library costs |

`check-modules.sh` says which of them may name which.

`drive/` holds the program that runs the app on a phone from the Mac, and the one that starts an emulator for it on
GitHub's machines.

## What a build needs

- **JDK 21**, named by `JAVA_HOME`.
- **The Android SDK**, named by `ANDROID_HOME` or by `sdk.dir` in `local.properties`: `platforms;android-37.2`,
  `build-tools;37.0.0`, `platform-tools` and `ndk;30.0.16248370`. Gradle fetches none of them: it stops at a missing one.
  A platform unpacked by hand is a missing one until it holds the `package.xml` that Google's `sdkmanager` writes.
- **Rust**, by rustup, with the target of the phone: `rustup target add aarch64-linux-android`, inside `packages/device`.

The Android that pictures are drawn on is a library like the others, and Gradle fetches it. The versions of everything
else stand in `gradle/libs.versions.toml`, and Gradle's own in the wrapper.

| Command, from `apps/android` | What it does |
|---|---|
| `./gradlew :core:testProbeUnitTest` | the binding on the Mac: every shared case through it. It builds nothing for a phone |
| `./gradlew :design:testDebugUnitTest` | the theme against what Figma says, and what may stand on each colour |
| `./gradlew :gallery:testDebugUnitTest` | every part against its picture |
| `./gradlew :app:testProbeUnitTest` | the app's own tests on the Mac: what a report of a failure holds |
| `./gradlew :app:assembleRelease` | the app that ships, unsigned |
| `./gradlew :app:assembleProbe` | the same with the probe in it, signed with a key of this machine's |
| `./check-app.sh release` | the built app's processors, size, pages, symbols and permissions, that all its traffic is encrypted, and that neither the probe nor the gallery is in it |
| `node drive/probe.mjs` | builds the probe, waits for a phone on the cable, and says what only a phone can show |

`-Pwindmill.abis=x86_64` builds for an emulator instead of a phone. Cargo builds in `packages/device/target`, or where
`CARGO_TARGET_DIR` says.

## The look

It is decided in Figma. `design/figma/read-look.js` reads the colours, the type and the corners out of the Design System
file into `design/figma/look.tsv`, and `LookTest` holds the theme to that file, name by name. So a change goes from
Figma to the file by the script, never by hand, and from the file to `design/src/main/kotlin/…/theme` where the test
says so.

`gallery/pictures` holds each part by day, by night and at the largest text, and those that take another form at large
text also as they start to. A picture is held to the last step of a colour, since every machine draws the same one. Six
sheets may not come out quite the same on another processor: the menus, the dialogs, the fade and the snackbar. They are
marked, and one pixel in a thousand may be a step off there, but none by two. To change a picture, take them all anew,
and look at each that changed before it is committed:

```sh
./gradlew :gallery:testDebugUnitTest -Pwindmill.pictures=record
```

Where a test fails, `gallery/build/outputs/roborazzi` shows the picture, what is drawn now and what lies between. Three
things no picture shows: a movement, a ripple, and the shadow under a menu. A phone shows them, where the probe is on
it:

```sh
adb shell am start -n works.windmill.app/works.windmill.gallery.GalleryActivity
```

## The probe

A build of its own, `probe`: the release, shrunk and optimised alike, with the feature `probe` of `device_android` and
the page `ProbeActivity`. It answers the shared cases of the products on the phone's processor, times the calls a screen
will make, and fails in the three ways an app can. `drive/probe.mjs` reads all of it, so nobody has to look at the page.
The probe carries the gallery too, and the drive sees that it opens. What goes with the probe, and when, is in
[packages/device/ARCHITECTURE.md](../../packages/device/ARCHITECTURE.md).

## What fails

`FailureReports` tells it to Sentry, and [ANDROID_OBSERVABILITY.md](../../docs/ANDROID_OBSERVABILITY.md) says what is
told and what a report may hold. `-Pwindmill.sentryDsn=` names where; a build without it reports nothing.

## CI

`.github/workflows/android.yml` runs on a change to this folder, `packages/device` or `packages/products`: the checks of
`packages/device`, the modules, the look and its pictures, the binding on Linux, the release and its check, and the
drive on an emulator with the newest Android and pages of 16 KB. Pictures that differ are kept with the run. Each night
the drive runs on Android 11, the oldest the app serves; GitHub keeps a night only for `main`, so until the app is there
it runs after each merge into `android-app`. An emulator says nothing about speed, so the figures it prints are not a
phone's.