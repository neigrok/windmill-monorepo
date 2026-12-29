# Android observability

What the Windmill app for Android tells us of itself, by the rule of [android.md](foundation/android.md) D-22: what fails,
and never what a person wrote. The app has no events yet; each step of android.md §12 adds its own here.

## Where it goes

Sentry, to the address in the Gradle property `windmill.sentryDsn`. The repository names none, and a build without one
starts no reporter. `FailureReports` (`apps/android/app`) is the one place that sets the reporter up and the one door
through which a report leaves, and `SentReport` beside it names what of one may. Sentry's library would also start by
itself; the manifest forbids it.

## What is told

| What failed | How it comes to us | The report's type |
|---|---|---|
| Kotlin, uncaught | as the app dies | the exception's own |
| A call into the Rust library that panicked | at once, from the call's answer (D-13); the app goes on | `RustPanic`: the call, and in it the file and line |
| A call into the Rust library that failed | at once, from the call's answer | a word of ours, as `store.damaged`, with SQLite's code where it gave one |
| A torn body in a store, which the service gives again | with the store's next step, once for each table; nobody lost anything | `sync.undecodable.` and the table: `confirmed_row`, `staging`, `spent_id`, `cursor_rec` or `known_scope` |
| The file with the credentials of this phone | at once | `sessions`, and `vault.lost` where its key is gone and everybody signs in again, `vault.shut` where it cannot be opened now, `vault.not_written` |
| A message of the live connection that nobody can read | once for a store and a process, however often it comes again; its socket is closed and the store pulls. A socket that breaks is no failure and is not told | `sync.live_unreadable` |
| A panic outside those calls, as in a constructor | as any exception of Kotlin | `InternalException`, UniFFI's, without the panic's words |
| The library, by a signal | at the next start | the signal's, as `SIGABRT` |
| A freeze that Android ended | at the next start, from Android's own record | Sentry's |
| Android 17 ending the app over its limit of memory | at the next start, from Android's own record | Sentry's |

`apps/android/drive/probe.mjs` makes three of them happen, a failure of Kotlin, a panic in a call and a signal, and reads
what arrives. The last two are switched on and nobody has seen them arrive yet.

## What a report may hold

- **Leaves:** the report's id, moment, level, release and environment; the exceptions' types, their stacks and how each
  was caught; the threads, their names and stacks; the libraries that were loaded, by file name, id and address; the
  app's name, version and build; the phone's maker, model and processors; Android's version and build; the name and the
  parts of Sentry's own library.
- **Stays, whoever put it there:** the message, the request, the user, the tags, the extras, every breadcrumb, the text of
  every exception, the lines of code and the variables around a frame, what the processor's registers held, any file
  attached, the folder Android keeps the app in, whose name is drawn for each installation, and all else that Sentry's
  library finds on a phone, such as its id of the installation, the battery, the storage and the time of the last start.
- **Off:** screenshots, the view hierarchy, replay, logs, metrics, traces and sessions, which carry an id of the
  installation.

`SentReport` builds a new report out of the first list, field by field, so a newer version of the library that finds more
tells no more. `FailureReportsTest` fills the fields of the second list and compares the whole report that leaves. The
envelope around it holds the report's id and the moment it was sent; the release, the environment and the public key of
our address at Sentry; the name and version of Sentry's library and of its packages, and the names of its parts that are
switched on, which differ between phones by the version of Android alone; and a trace: its number and a random fraction
from 0 to 1, both drawn anew each time the app starts.

No test of Kotlin sees that envelope, so `probe.mjs` reads it on a phone. It fails for a field that is not on its list, an
id of the person or the installation among them, for a part that is no word of the library's, for a fraction that is no
such number, and for a trace or a fraction that two starts share.

## How it is read

Kotlin's names are shortened by the shrinker, and the library's are stripped. The map
(`app/build/outputs/mapping`) and the library's symbols (`app/build/outputs/native-debug-symbols`) are kept with each
build that goes out; `check-app.sh` holds that the symbols are those of the library.
