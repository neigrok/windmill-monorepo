# Android observability

What the Windmill app for Android tells us of itself, by the rule of [android.md](foundation/android.md) D-22: what fails,
and never what a person wrote. Its events are at the end; each step of android.md §12 adds its own.

## Where it goes

The release tells Sentry, at the address in the Gradle property `windmill.sentryDsn`. The repository names none, and a
release without one starts no reporter. Every other build tells the machine at the other end of the cable, port 8971, and
nobody else, whatever the property says: `drive/probe.mjs` listens there. Where nobody does, a report waits on the phone,
as it would without a network, and holds nothing up. `FailureReports` (`apps/android/app`) is the one place that sets the reporter up and the one door
through which a report leaves, and `SentReport` beside it names what of one may. Sentry's library would also start by
itself; the manifest forbids it.

## What is told

| What failed | How it comes to us | The report's type |
|---|---|---|
| Kotlin, uncaught | as the app dies | the exception's own |
| A call into the Rust library that panicked | at once, from the call's answer (D-13); the app goes on | `RustPanic`: the call, and in it the file and line |
| A call into the Rust library that failed | at once, from the call's answer | a word of ours, as `store.damaged`, with SQLite's code where it gave one |
| A sign-in, a sign-out or a deletion whose steps lead to one another | after a hundred of them. The person sees that it failed, and every start takes it up again | the change, as `account.sign_out`, and the last step it took, as `account.goes_round.done` (`account_desk.rs`) |
| A torn body in a store, which the service gives again | with the store's next step, once for each table; nobody lost anything | `sync.undecodable.` and the table: `confirmed_row`, `staging`, `spent_id`, `cursor_rec` or `known_scope` |
| The file with the credentials of this phone | at once | `sessions`, and `vault.lost` where its key is gone and everybody signs in again, `vault.shut` where it cannot be opened now, `vault.not_written` |
| The way back from Apple's page | at once, and the sheet says that Apple could not finish | `auth.apple`, and `tab.app_not_named` where the site's file does not name this app, `tab.not_checked` where the browser could not read that file in time |
| Google's sheet | at once, and the sheet says that Google could not finish | `auth.google`, and `google.sheet_refused` where Google would not name the person to this app, as where its console does not know the app's certificate, `google.sheet_broken` where it ended in no way that is known, `google.statement_unreadable` where its answer is not Google's statement. That the phone has no Google account or none of Google's services is no failure of ours: it is counted among `auth_signed_in`, as failed |
| The restore key at Google's services | at once, and nobody is told: the app works on without it | `auth.restore_key`, and `google.key_not_made`, `google.key_not_signed` or `google.key_not_forgotten`. A phone without Google's services, without a key, or whose services have yet to fetch the part for it, is no failure |
| A message of the live connection that nobody can read | once for a store and a process, however often it comes again; its socket is closed and the store pulls. A socket that breaks is no failure and is not told | `sync.live_unreadable` |
| A panic outside those calls, as in a constructor | as any exception of Kotlin | `InternalException`, UniFFI's, without the panic's words |
| The library, by a signal | at the next start | the signal's, as `SIGABRT` |
| A freeze that Android ended | at the next start, from Android's own record | Sentry's |
| Android 17 ending the app over its limit of memory | at the next start, from Android's own record | Sentry's |

`apps/android/drive/probe.mjs` makes three of them happen, a failure of Kotlin, a panic in a call and a signal, and reads
what arrives. The last two are switched on and nobody has seen them arrive yet.

## How long a phone keeps a report

A report is written down before it is sent, in `cache/sentry`, and its file goes when Sentry answered: 200 took it, and
any status from 400 on refused it for good, as Sentry asks of its libraries. While a limit of Sentry's holds, the others
wait. Without an answer the file stays, whether the net was away, the connection broke off or nobody spoke for 7 seconds.
A phone holds the newest hundred, and Android may empty the folder when the phone is full.

- **When it goes out:** once in every start, as it begins or as soon as the phone has a net. One of the running start whose
  answer did not come goes once more when the net changes, and then with the next start.
- **What it costs a start:** nothing, but after a crash in the first two seconds of a start. The next one then waits for
  the report to be answered, five seconds at most and once, so that an app that crashes at every start is still heard of.
  The library fixes that time.
- **What can come twice:** a report that arrived while its answer was lost. It has the same id and the same moment.
  Sentry's documentation says nothing of it; its source does (`event_manager.py`, read on 2026-12-31): the list keeps one
  event for an id and a day, and the count of the issue may hold both.
- **What can still be lost:** a crash while the phone cannot write, and one that waits longer than 15 seconds for its turn
  to be written down behind a report that is being sent. A connection therefore fails after 7 seconds of silence.
- **What a new DSN needs:** the library keeps reports in a folder named after the DSN and goes through that one alone.
  Whoever changes the DSN has the app send what lies under the old one, or remove it. Else it is never sent, and stays on
  the phone.

This is the work of `KeptReports`. Sentry's library 8.69.1 keeps a report of the running start until its answer, but deletes
one that an earlier start left as soon as it was sent, answered or not, or after 15 seconds
([sentry-java#6195](https://github.com/getsentry/sentry-java/issues/6195) tells of the 15 seconds). Once a version of the
library keeps both, `KeptReports` can go, and `KeptReportsTest` says whether it does.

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

## Events

What people do goes to our own `POST /v1/events`, which hands it on to Amplitude; the app holds no key of Amplitude's.
Each event has an id, a name, the phone's time, the app's version, build and release, and the environment. A property is a
word of the library's own list or a number (`device_android/src/events.rs`), so a text has no way in.

| Event | Properties | When |
|---|---|---|
| `auth_restore` | outcome: anonymous, signed_in, paused, failed; phone: same, new | the app starts; `new` once, at the first start on a phone that was set up from another one. A process that dies before the event is kept takes the word along, and the next start says `same`: so `new` counts at least, and not exactly |
| `auth_code_requested` | method | a code is asked for |
| `auth_code_sent` | method; outcome: ok, failed | the server answered, or did not |
| `auth_sign_in_started` | method: email, google, apple | a code was typed, or Google's or Apple's door was tapped |
| `auth_signed_in` | method: email, google, apple, restore_key; outcome: ok, linked, failed, cancelled, not_yet | all three rooms are the account's, Google or Apple was added to the account that is here (`linked`), or it came to nothing. By `restore_key`, the key from the last phone, `ok` where it opened the account, and `not_yet` once in a start whose four seconds were too short: the key or the accounts service had not answered, or Google's services had yet to fetch the part that holds keys. A phone without a key tells nothing |
| `restore_key_kept` | backup: cloud, none | the accounts service keeps the key for this person's next phone, and Google keeps a copy of it in the cloud (`cloud`), or carries it from phone to phone alone (`none`) |
| `room_adoption_answered` | room; action: add, discard | the question at a sign-in is answered, once for each room it named |
| `auth_signed_out` | outcome: refused | a store or the phone's file held a sign-out up |
| `account_delete` | state: shown; outcome: cancelled, failed | the page that deletes the account is opened; its person leaves it and keeps the account; the deletion they asked for did not come to its end, once for each time they asked |
| `sign_in_restore` | stage: started, room_opened, complete; no counts, names or rooms | a sign-in from *Where to start?* brings back what is counted; the room last written to opens by itself, since its records are in, nothing can come, or nothing lands for 10 s; every room’s records are in |
| `client_update_required` | trigger; state, with status 426; action: update, keep; outcome: failed | the page about a newer app |
| `first_run_screen_viewed` | screen | a screen of the account is shown |
| `first_run_choice` | screen; action | something is chosen there; on `24c`, the question before a provider goes: remove_google, remove_apple, cancel. `24d` says that whoever was chosen at Google or Apple opens another account, and has nothing to choose. Apple’s questions: `23a` whose account it is, `apple_no_account` and `apple_expired`: use_account, create_account, change_email, email, close; `23b` the address that proves an account: back; `23c` that Apple was added has nothing to choose |
| `api_request_failed` | method, route, operation, failure_kind, status, duration_ms | a door of the account did not do what was asked, those for how the account is opened, for its plan, for Google, for deleting it, for the answers about AI, for the installation, for the pass and for the restore key included. A `401` to a deletion that is sent again is an answer and is not told |
| `client_error` | operation, failure_kind | the phone could not keep what an account needs |
| `ai_consent_shown` | feature: coach, talk, echoes | a question about an AI service is shown |
| `ai_consent_answered` | feature; answer: turn_on, not_now, dismissed, leave_off | something is chosen in it, whether or not it could be kept |
| `ai_consent_changed` | feature; to: on, off; where: ask, settings | a feature was turned on or off, and the phone has kept it |
| `ai_consent_dropped` | feature | an answer that waited for one account was let go as another signed in |
| `coach_turn` | state: completed, declined, failed, stopped, interrupted; seat: anon, bound; code, where it failed: our own word for why; truncated: whether its answer ended before all was said; rounds, ability_calls, refusals, answer_bytes, duration_ms | a turn of Gym's Coach is over |
| `coach_ability` | name: an ability of the catalog, or `unoffered`; outcome: ok, or the code it was refused with | with the turn it was called in |
| `roadmap_coach_turn`, `roadmap_coach_ability` | the same, of Roadmap's Coach and its own catalog | the same |
| `journal_echo_ink` | action: open, close, back | the sheet of a page's echoes is opened or closed by the person, or they come back out of an earlier page |
| `journal_echo_shown` | none | an echo's row is drawn in the sheet, once for each time the journal comes to the front |
| `journal_echo_reader_opened` | none | the sheet stands over the whole window, with every echo of its page by year |
| `journal_echo_opened` | none | an echo is followed to the page it comes from |
| `journal_echo_useful`, `journal_echo_dismissed` | none | *Useful* or *Not useful* is said of a page's echoes, once for all of them |
| `journal_talk_cancelled` | step: checking | a press of Talk is let go while it is looked into, before anything was heard |
| `journal_talk_refused` | reason: the row of [Journal Talk](foundation/journal-talk.md) §4 that held; phase: before, during; open: quick, slow; code, where one made the row hold | a press of Talk came to no take, or the live door refused the take before its service listened |
| `journal_talk_started` | open; wait: from the touch until the service listened, as 0-0.5, 0.5-1, 1-2, 2-5, 5-10, 10+ seconds | a take is heard for the first time |
| `journal_talk_ended` | pressed: tap, hold, lock; open; cause: person, limit, dayEnd, background, microphone, capture, pageFull, refused, service, bridge, defect, seat; code; seconds: 0-10, 11-30, 31-60, 61-120, 121-300, 301-600; turns, commits, bridges, reads_failed; bridge_1 to bridge_3: closed, offline, transport, ping, backlog, provider_failed; microphone: taken, gone | a take is over, also one that was forgotten with its account (`seat`), which has no code, turns or commits |
| `journal_talk_band` | step: update, settings; door: band | *Update* or *Open Settings* is followed out of what Talk says |
| `journal_talk_recovery_waiting` | reason: scope, session | a take that was cut off waits for its account's pages or for its person, once in a process for each |
| `journal_talk_recovered` | cause: recovered, dropped, press, undo, seat; sessions, answered, gone, written | the last words of a take that was cut off were looked for |

**An echo's events hold no day, no words and no count,** so none of them says what is in a journal. They have the names of the
iPhone's. Where the journal service does not do what a call asks, `api_request_failed` tells it under the route
`/journal/v1` and the operation `journal_echoes`, without the days in the call's path.

**Talk's events hold no word, no sound, no loudness and no day.** They have the names and the values of the iPhone's, whose
page says more of each ([IOS_OBSERVABILITY.md](IOS_OBSERVABILITY.md)). Where the live door does not open and says so by its
status alone, `api_request_failed` tells it under the route `/v1/calls` and the operation `ai_live`, without the call's id.
A test looks for what was said in every event, every report and everything that Rust prints of a take.

**Signed out and signed in are never joined.** `privacy.html` says so for Android, so this differs from the iPhone, which has
one id for both. Events made signed out go under one random id and without a credential. Those of a person go under another,
drawn at each sign-in and forgotten with the sign-out, so two people on one phone are not joined either. No batch holds
both kinds, and a batch of one goes at least half a minute after a batch of the other. What a person had not sent as they
leave is dropped, in the same write that forgets them.

**A sign-out that went well is not told,** since the only id left to tell it under is the signed-out one, and that would put
a person's leaving beside it. The iPhone's `auth_signed_out` with outcome `ok` has no counterpart here for that reason,
and neither has its `account_delete` with outcome `ok`.

**The share of `cancelled` at Google's door is looked at in the first days that it is open.** Google ends some of its own
refusals as if the person had closed the sheet, and the app knows only one of them, by its English text
([android.md](foundation/android.md), §7.1). Any other, or that one in new words, is counted here as `cancelled` and
reported nowhere. A share far above that of Apple's door means a fault of ours at Google, such as a certificate that its
console does not know, before it means people who changed their minds.

The phone keeps 500 events and sends 50 at a time, every half minute while the app is in front and once as it goes behind.
While a batch is under way no other goes, and one that was not taken goes again half a minute after its answer, or after it
was given up, at the earliest. They stand in `phone.db` under a beginning of their own. Where that file does not open there
are no events, and nothing else goes without. Three reports tell of the way itself: `events.full`, `events.not_delivered`
where our service failed, once until it takes a batch again, and `events.rejected` where it took a batch without some of its
events.
