# Windmill for Android

The app's screens, and what speaks to the system. Its design is [android.md](../../docs/foundation/android.md); what it
does below the screens is Rust, in [packages/device](../../packages/device/ARCHITECTURE.md).

| Module | What it holds |
|---|---|
| `core` | the Rust library for a phone and the Kotlin it is called through, both made by the build. By hand only `Library`, which brings it in: the build writes that into each call, since two threads that begin with JNA at once can wait for each other without end |
| `design` | the look: colours, type, corners, spaces, every symbol (Google's Material Symbols, rounded), the parts a screen is made of, and the stack that pages lie in |
| `gallery` | every part of `design` on one page, with sample words, and a picture of each |
| `shell` | the way in, the menu of the rooms, and the pages that belong to no room |
| `journal`, `gym`, `roadmap` | a room each; so far the journal's page, the gym's routines and its workout, and the roadmap's Board and its Graph, a step's page and a roadmap's details, with the list of all roadmaps |
| `app` | the one activity, the pages that can stand on it and the ways between them, what stands outside the app (`outside`: the workout's notification and its receiver, the tile, the shortcuts and the ways they lead in by), what goes on while nobody looks (`behind`: the one job), and what fails told to Sentry |
| `pictures` | takes a picture of what a module draws and holds it to the one kept; for tests alone |
| `eye` | the drives' eye: a small app of its own that tells a drive what stands on the screen. No build of the app holds it |

`check-modules.sh` says which of them may name which. What their build files have in common is in `conventions/`: a
module of screens takes `windmill.screens`, and one whose tests draw its screens `windmill.pictures`.

`drive/` holds the programs that run the app on a phone from the Mac, and the one that starts an emulator for them on
GitHub's machines. Each begins from a phone that is awake, unlocked and upright, however the one before it ended. Their
pictures lie in `build/drive`, and at every FAIL one of that moment with the phone's log beside it. A walk that played
the services and failed ends with what the app told them of itself. What stands on the screen a drive asks the `eye`,
which it puts on the phone at its first look and closes at its end; a phone that somebody carries keeps nothing of it.
When a screen is at rest is one rule, in `drive/eye.mjs`. Each drive ends with a line that begins with `took:` and says
where its time went, and so do the build and the start of the emulator. No test tells that a drive still looks for a page
where a button led before: whoever changes where a button leads searches `drive/` for its name before the push.

## What a build needs

- **JDK 21**, named by `JAVA_HOME`.
- **The Android SDK**, named by `ANDROID_HOME` or by `sdk.dir` in `local.properties`: `platforms;android-37.2`,
  `build-tools;37.0.0`, `platform-tools` and `ndk;30.0.16248370`. Gradle fetches none of them: it stops at a missing one.
  A platform unpacked by hand is a missing one until it holds the `package.xml` that Google's `sdkmanager` writes.
- **Rust**, by rustup, with the target of the phone: `rustup toolchain install`, which brings the sources of Rust's own
  library too, and `rustup target add aarch64-linux-android`, both inside `packages/device`.

The Android that pictures are drawn on is a library like the others, and Gradle fetches it. The versions of everything
else stand in `gradle/libs.versions.toml`, and Gradle's own in the wrapper.

| Command, from `apps/android` | What it does |
|---|---|
| `./gradlew :core:testProbeUnitTest` | the binding on the Mac: every shared case through it. It builds nothing for a phone |
| `./gradlew :design:testDebugUnitTest` | the theme against what Figma says, what may stand on each colour, and what puts a sheet away |
| `./gradlew :pictures:testDebugUnitTest` | how far a picture may be from what is drawn |
| `./gradlew :gallery:testDebugUnitTest` | every part against its picture, and how the sheet beside a page goes up and down |
| `./gradlew :journal:testDebugUnitTest` | the journal's page against its pictures, where a tap writes, when what is typed is saved, how a page is deleted, how its echoes are opened, read, answered and followed to their pages, and what a finger on Talk does and is told |
| `./gradlew :roadmap:testDebugUnitTest` | the Board and a step's page against their pictures, how steps are ticked off, found, chosen, made and deleted, what is typed on a page and kept, how a roadmap is named, guided, ordered and exported and its kinds changed, what its activity tells of, how it is shared, how somebody else's is found by its link and copied, how a step opens another roadmap and Back leads out of it, and how much of 5,000 steps is read; the Graph, its gestures and what TalkBack finds on it |
| `./gradlew :shell:testDebugUnitTest` | the way in against its pictures, and how large its own may be |
| `./gradlew :system:testDebugUnitTest` | what a request to a service of ours says, over a socket of this machine: whose it is, what counts as an answer, that no redirect is followed and that nothing leaves without TLS |
| `./gradlew :app:testProbeUnitTest` | the app's own tests on the Mac: Back, the pages after Android has ended the app, the frame against its pictures, what a report of a failure holds, and two phones that send what was written to the services' own rules, which Cargo builds and the test runs on a port of this machine |
| `node words.mjs` | writes the seven languages beside English; with `--check` it says where they are not the iPhone's |
| `./gradlew :app:assembleRelease` | the app that ships, unsigned |
| `./gradlew :app:assembleProbe` | the same with the probe in it, signed with a key of this machine's |
| `./gradlew :app:assembleRelease :app:assembleTwin -Pwindmill.sentryDsn=…` | the app that ships and its twin, which speaks to the machine at the other end of the cable and is signed with a key of this machine's ([android.md](../../docs/foundation/android.md), §11.3) |
| `node check-twin.mjs` | whether the two are one app: the library and every other file the same to the byte, and in the code, the manifest and the resources nothing else but the two addresses and what plain HTTP needs. It says what differs |
| `node drive/journal.mjs` | the journal's page opened for the first time, written on, read back and rid of a page at a phone on the cable, over a store of its own |
| `node drive/roadmap.mjs` | a roadmap made on a phone on the cable, with a step that is looked at on the Graph, whose unsaved note outlives the end of the app, and which is ticked off and there after another; and a second one whose step opens it, with the way back after Android has ended the app inside. It clears what the app has kept |
| `node drive/workout.mjs` | a routine made on a phone on the cable and trained: two sets, the end of the app, one set more and the receipt; then the workout in the log and a weigh-in beside it, both there after the end of the app. It clears what the app has kept |
| `node drive/outside.mjs` | a workout trained from outside the app at a phone on the cable: *Log set* in the shade with the process dead, the notification swiped away and had again, a locked phone, the tile and the launcher's menu. It clears what the app has kept, and sets a PIN that it takes away again |
| `node drive/coach.mjs` | a question to the probe's Coach on an emulator, whose process is killed while the answer comes: Android starts the app again by itself, and the answer is read to its end without a word sent twice. This machine plays the services. It clears what the app has kept |
| `node drive/roadmap-coach.mjs` | Roadmap's Coach on a phone on the cable: a question asked from the foot of the Board, which tells of its answer, and a change to the roadmap that is reviewed on the Graph and in words, applied, there after the end of the app and found by the Board's search. This machine plays the services. It clears what the app has kept |
| `node drive/new-phone.mjs --abi x86_64` | a new phone set up from an old one through Android's own copy, on an emulator: a workout under way goes straight from phone to phone and through an encrypted cloud copy, the stores whole and nothing beside them, and stays behind where the copy is not encrypted. Every file the app keeps has to be on its list. With `--release` it looks at the files of the release alone, cut off from every network. It takes the app off the emulator |
| `node drive/echoes.mjs --abi x86_64` | an echo on an emulator: the journal's question answered with yes, a page of tonight whose echo leads to one of a month ago, there again after Android has ended the app, and the way back to tonight as it was left. This machine plays the services. It sets the emulator's clock and sets it right again, and clears what the app has kept |
| `node drive/talk.mjs --abi x86_64` | Talk on an emulator: nothing asks for the microphone before Talk is turned on, what is said stands on the page after Stop, and after Home, the lock, an answered call and the end of the app the microphone is closed and the service hears nothing more. This machine plays the services, and an emulator hears silence. It clears what the app has kept |
| `node drive/grown.mjs --older <apk> --newer <apk> --reader <stored_records> --abi x86_64` | the release drive on an emulator, over our own services and an account with a year of work: the version before, signed in and written on, also with no network, and the new version over it, whose stores are compared with the services record by record; then killed in the middle, without a network, signed out and in, and on another phone. It ends with what a year costs beside an empty account. `tools/release-e2e/release_stack.py` starts the services and runs it, and `.github/workflows/android-grown.yml` all of it. It takes the app off the emulator |
| `./check-app.sh release` | the built app's processors, size, pages, symbols, permissions and languages, that all its traffic is encrypted, that it speaks to the real services, and that neither the probe, nor the gallery, nor the drives' eye is in it, and that a new phone gets the stores and nothing else |
| `./check-address.sh release twin debug` | whom each of the named builds speaks to: the release to `https://windmill.works`, and every other build to this machine alone, which it also tells what fails. A sentence may name the site to a person. Until somebody can sign in the small builds speak to nobody, and it says so |
| `node drive/app.mjs` | builds the probe, waits for a phone on the cable, and goes through the app on it as a person does |
| `node drive/probe.mjs` | the same with the probe's own page, and says what the library does and costs on that phone |

`-Pwindmill.abis=x86_64` builds for an emulator instead of a phone. Cargo builds in `packages/device/target`, or where
`CARGO_TARGET_DIR` says.

`-Pwindmill.offersApple=true` builds an app that shows Apple's door beside the one by email, and
`-Pwindmill.googleClient=` with the name that Google knows our service by shows Google's. Only that build holds Google's
half of the sheet. No build that goes to anybody shows either door before the accounts service knows it
([android.md](../../docs/foundation/android.md), §7.1). `-Pwindmill.restoreKey=true` builds an app that keeps the key for
its person's next phone (§7.2), and holds Google's half for it too.

## The oldest Android

The app serves Android 11 and is built against the newest, so the compiler takes a call that an older phone does not
have, and the tests here run on a Java that has it: `list.removeLast()` is Java's own since Android 15, and ends the app
on any before it. Lint knows since when each call is there (`NewApi`), and no release is built with one that Android 11
lacks. The probe is, and lint looks at our own code alone.

## Every file by its sum

`gradle/verification-metadata.xml` holds the SHA-256 of every library, plugin and tool that Gradle fetches, and of the
files that say what each brings along. Gradle stops at one that is not in it, and at one whose bytes are others. After
a version has changed, all of it is taken anew:

```sh
rm gradle/verification-metadata.xml
for client in "" any; do
  ./gradlew --write-verification-metadata sha256 --refresh-dependencies -Pwindmill.googleClient=$client help
done
```

It builds nothing. It runs twice, since a build with Google's half takes some libraries in another version, and
`--refresh-dependencies` asks for every file again: Gradle leaves out some that this machine has read before, and
another machine would then stop at them.

All of the first list was compared with what the makers publish beside their files, and nothing differed: 621 of its 982
sums by SHA-256, and 361 by SHA-1, since Maven Central has nothing stronger for those. The list itself holds SHA-256 for
every one.

The change may hold the versions that you changed and what those bring, and nothing else. A new sum beside an old
version is a file that somebody has replaced: find out why before anything is built. CI fetches the files by itself,
so it stops where this machine was given others. `aapt2` is a file for each system, and its number in
`libs.versions.toml` follows the build plugin's: a build that lacks it says which one it wants.

## The look

It is decided in Figma. `design/figma/read-look.js` reads the colours, the type and the corners out of the Design System
file into `design/figma/look.tsv`, and `LookTest` holds the theme to that file, name by name. So a change goes from
Figma to the file by the script, never by hand, and from the file to `design/src/main/kotlin/…/theme` where the test
says so.

`gallery/pictures` holds each part by day, by night and at the largest text, those that take another form at large text
also as they start to, and the sheet beside a page also on a phone on its side and on one that is unfolded.
`app/pictures` holds the frame around the rooms and You, at half that scale: by day, by
night, at the largest text, in German and in Bengali on a phone 360 dp wide, and in a wide window; and the roadmap's Graph, drawn from the library's own seats and names, which
in `roadmap/pictures` a test makes up. `shell/pictures`
holds the way in likewise, with French in the place of German, since its name for the gym is the longest; the same pages
as About Windmill shows them; You with what the phone holds; and the page on which an account is
deleted, with whatever may stand in its way, and the one that says until when it comes back. The stained glass is heavy, so
three pictures have it, and stripes stand for it in the others.

`gym/pictures` holds the routines, one of them, its editor, the movements to choose from and a movement's form; and of a
workout the rack, the sets it plans, its two sheets, the movement that comes next, the receipt, and what the room shows
of it while it is hidden; and of Coach a conversation in each of its states, what lies over it, and every conversation.
`coach/pictures` holds what no room shows by itself: a report in its states, and an answer that needs an account.
`roadmap/pictures` holds the Board, the Graph, several steps chosen, a search, all roadmaps, a new roadmap, a new step,
copied steps, a step's page, one that opens a roadmap, the roadmaps it may open, its details and the questions before a
deletion, a roadmap's details, its guide, its kinds and one of them, and of Coach what only Roadmap has: the receipts,
what was read, History and the ways there from the foot: by day, by night, at the largest text, on a phone 320 dp wide,
on its side and in German. The menus stand in a folder of their own.

A picture is held to the last step of a colour, since every machine draws the same one. A few may not come out quite the
same on another processor: the menus, the dialogs, the sheets and the shade under them, the fade, the snackbar, and the
round edges of the way in. What is half transparent rounds a colour once more, so such a picture says how many `layers` of
that lie on each other, and each lets a pixel be one step off: a sheet over a page is one, a dialog over that sheet two. To
change a picture, take them all anew, and look at each that changed before it is committed:

```sh
./gradlew :coach:testDebugUnitTest :gallery:testDebugUnitTest :gym:testDebugUnitTest :journal:testDebugUnitTest :roadmap:testDebugUnitTest :shell:testDebugUnitTest :app:testProbeUnitTest -Pwindmill.pictures=record
```

Where a test fails, `build/outputs/roborazzi` of the module shows the picture, what is drawn now and what lies between.
Three things no picture shows: a movement, a ripple, and the shadow under a menu. A phone shows them, where the probe is
on it:

```sh
adb shell am start -n works.windmill.app/works.windmill.gallery.GalleryActivity
```

No picture has the keyboard either. The frame of each page makes room for it with `imePadding`, and every activity that has
a field says `adjustResize` in its manifest. Without that Android moves the whole window up for the same field, and the page
goes up twice. The drives look at what stands while the keyboard is up.

## The words

English is written by hand, in each module's `values/strings.xml`, and `words.mjs` writes the other seven languages out
of the iPhone's catalog. So a sentence is the iPhone's to the letter. One that differs on purpose stands in
`words.json`:

| Field | What it holds |
|---|---|
| `android` | the sentence as the app says it in English |
| `iphone` | the sentence it stands for, by its key in the iPhone's catalog |
| `name` | the name of the one sentence it is about, where English says two things alike: *Delete …?* of a page and of a routine |
| `why` | the reason |
| `meansIphone` | that the sentence means the person’s iPhone, and may name it |
| `words` | its words by language, as the catalog names them: all seven where the English differs, and otherwise those that the iPhone's do not serve, as where German names the iPhone |

A sentence that counts stands in `<plurals>` with the two forms of English, and each language brings those it has.

It stops at whatever would leave a language empty, wrong or naming an iPhone that nobody means, a sentence or an entry
that the catalog no longer has among them. A change of the iPhone's words does not run Android's checks: the next change
here says that they have moved on, and `node words.mjs` takes them over.

The app keeps one sentence for each name, whether a module or a library brought it, so a name of ours may be nobody else's.
`words.mjs` does not see the libraries: `OwnWordsTest` in `app` looks at the words as they are in the app.

## The probe

A build of its own, `probe`: the release, shrunk and optimised alike, with the feature `probe` of `device_android` and
the page `ProbeActivity`. It answers the shared cases of the products on the phone's processor, times the calls a screen
will make, and fails in the three ways an app can. `drive/probe.mjs` reads all of it, so nobody has to look at the page.
The probe carries the gallery too, and the drive sees that it opens. What goes with the probe, and when, is in
[packages/device/ARCHITECTURE.md](../../packages/device/ARCHITECTURE.md).

## What fails

`FailureReports` tells it to Sentry, and [ANDROID_OBSERVABILITY.md](../../docs/ANDROID_OBSERVABILITY.md) says what is
told and what a report may hold. `-Pwindmill.sentryDsn=` names where for the release, which reports nothing without it.
Every other build tells the machine at the other end of the cable.

## CI

`.github/workflows/android.yml` runs on a change to this folder, `packages/device` or `packages/products`: the checks of
`packages/device`, the modules, the words, the look and its pictures, the app and the binding on Linux, the release and
its check, and the drives on an emulator with the newest Android and pages of 16 KB. Pictures that differ are kept with
the run, and so are those of what the emulator showed. Each night the drives run on Android 11, the oldest the app
serves, and on Android 14, the first that shows what lies beneath while the gesture of Back runs; GitHub keeps a night
only for `main`, so until the app is there they run after each merge into `android-app`. An emulator says nothing about
speed, so the figures it prints are not a phone's.
