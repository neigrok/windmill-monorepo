# Google Play's declarations: a draft

What to answer on the Play Console's *App content* page (*Monitor and improve → Policy and programs → App content*),
form by form. Nothing here is filed and no account is open. The owner copies from it, and settles the lines that say
**not known** first.

**What it describes:** the app of the branch `android-app` on 2026-12-30, with Talk and its microphone counted in
(approved 2026-12-30), and without the sale (step 33 of [android.md](../../foundation/android.md)). Google's texts were
read on the same day; [Sources](#sources) lists them. Before it is filed, the app of that day is held against each line
once more.

**Before anything is filed**, four things need work or a word of the owner's, by weight:

| # | What Google asks | What stands today | What it takes |
|---|---|---|---|
| 1 | An app that shows what other people publish has terms that its people accept before they publish, and a way inside the app to report such content and the people behind it, and to block them [G12] | A roadmap with a public link can be read by anybody. The app makes such links, opens other people's roadmaps and forks them. Its menu there has *Report roadmap*, without an account, and *Block this person*, with one; *You* lists who is blocked; the sign-in names the Terms, without which nobody publishes. The iPhone keeps to a person's own roadmaps and the links shared with them for the same reason ([R-16](../../foundation/roadmap-ios.md)) | Before the closed test: the service's doors of a block in production, a sentence in the terms on what may not be published, and somebody who reads the reports and can close a roadmap |
| 2 | A health app that is no medical device says so in its description on the store, in Google's own words, and the app reminds people to ask a professional about their health [G3] | Neither sentence stands anywhere. Coach is told to "avoid medical diagnosis" ([prompt.md](../../../packages/api-contract/gym/coach/prompt.md)), which nobody reads | One sentence in the listing (under [Health](#1-health-apps)) and one in the app, best beside Coach in Gym |
| 3 | The privacy policy covers the app itself and names it [G9] [G10] | [privacy.html](https://windmill.works/privacy.html) speaks of a browser and of the iPhone app, and of Android only in part. What it leaves out is under [The privacy policy](#10-what-else-the-page-asks) | Its sentences are step 35's, and the owner approves them |
| 4 | The page for deleting an account names the app or its developer as the store does, and leads to the deletion without the app [G5] | The way is there and works. The pages speak of the web and the iPhone | One sentence on [support.html](https://windmill.works/support.html) |

---

## 1. Health apps

*App content → Health apps* [G1]. Every app files it. It goes first, since Google's answer decides whether a personal
developer account is enough ([android.md](../../foundation/android.md), D-29).

**Tick one line: _Activity and Fitness_.** Google: "Apps that monitor and record physical activities, exercise
routines, and workouts. Includes tracking body vitals related to fitness (like heart rate), and measuring body
composition and weight."

| What the app does | Where |
|---|---|
| Records workouts: movements, sets, loads, repetitions, rest | `packages/products/crates/gym/src/workout.rs` |
| Keeps routines and compares a workout with the last one | `packages/products/crates/gym/src/routine.rs`, `reads/last_time.rs` |
| Records body weight | `packages/device/crates/gym/src/history/weigh_ins.rs` |
| Answers questions about training, for whoever turned Coach on | `packages/api-contract/gym/coach/prompt.md` |

**Leave the others empty.** The near ones, with the reason:

| Not ticked | Why |
|---|---|
| Stress Management, Relaxation, Mental Acuity | Google means "guidance on stress management, mindfulness, meditation". The journal keeps what a person writes and gives no guidance |
| Mental and Behavioral Health | The journal is reflection, never therapy (`docs/design/communication.md`). A mood and an energy from the person's own hand stand beside a page and are judged by nothing |
| Nutrition and Weight Management | A weigh-in is recorded; nothing is planned or counted around it |
| Physical Therapy and Rehabilitation | A person may tell Coach of an injury, and it plans around it. It offers no exercises for healing one |
| Sleep, Period Tracking | Nothing of the kind |
| Medical Device Apps | It is no regulated device, and claims to diagnose or treat nothing |
| Everything under *Medical* and *Health subjects research* | Nothing of the kind |

**Health Connect and the phone's sensors:** not used. No permission asks for them (`apps/android/check-app.sh`).

**For the app's description on the store**, Google's words as they are:

> Windmill is not a medical device and does not diagnose, treat, cure, or prevent any medical condition.

**For the app**, a draft that the owner approves and Figma places:

> Coach can be wrong. Ask a doctor about pain, an injury or your health.

- **Not known:** what the form's second page asks for *Activity and Fitness*, if anything. Only the console shows it.
- **Not known:** whether Google takes Windmill for a health app that needs an organization's account. Its list says
  "Health apps, such as medical apps and human subjects research apps" [G4] and is not closed.

---

## 2. Data safety

*App content → Data safety* [G2]. The answers show on the store. "Collected" is whatever leaves the phone for a server of
ours or of a company that works for us. "Shared" is what goes to a company for its own ends.

### The first questions

| Question | Answer | On what it rests |
|---|---|---|
| Does your app collect or share any of the required user data types? | **Yes** | The table below |
| Is all of the user data collected by your app encrypted in transit? | **Yes** | `check-app.sh` fails a build that allows plain traffic, and `check-address.sh` one that speaks to another address than ours |
| Do you provide a way for users to request that their data is deleted? | **Yes** | [Deleting an account](#9-deleting-an-account) |
| Independent security review | **No** | None was made |
| Committed to follow the Families policy | Not offered: the app is for adults ([8](#8-target-audience-and-content)) | |

### What is collected

Two answers are the same in every row: *collected* and not *shared*, as Google uses that word ([below](#why-no-row-says-shared)), and
*not processed ephemerally*. *Optional* means that nobody needs it to use the app: whoever stays signed out
and leaves Coach, Talk and echoes off sends only the rows that say *required*.

| Google's type | What it is here | Optional or required | Purposes to tick | Where |
|---|---|---|---|---|
| **Personal info · Name** | The account's display name; from Google or Apple the first time | Optional | Account management | `packages/device/crates/account/src/person.rs` |
| **Personal info · Email address** | To sign in | Optional | App functionality, Account management | `packages/device/crates/account/src/person.rs` |
| **Personal info · User IDs** | The account's own id; the id at Google or Apple | Optional | App functionality, Analytics, Account management, Fraud prevention and security | `services/accounts/crates/vendors/src/amplitude.rs` |
| **Health and fitness · Health info** | Injuries and limits in the notes for Coach and in what is asked of it; the mood and the energy of a day in the journal | Optional | App functionality, Personalization | `packages/api-contract/gym/coach/prompt.md`, `packages/device/crates/journal/src/edit.rs` |
| **Health and fitness · Fitness info** | Workouts, sets, routines, body weight | Optional | App functionality, Personalization | `packages/products/crates/gym/src` |
| **Messages · Other in-app messages** | What is said to Coach, and its answers; an answer that somebody reports, with the question before it | Optional | App functionality, Personalization | `packages/device/crates/coach/src/answer_report.rs` |
| **Photos and videos · Photos** | Only one that a person puts beside a question to Coach. Our service holds it in memory for at most 30 minutes after a question last used it, and the AI service we use may keep it for 30 days, so it is not ephemeral | Optional | App functionality | `apps/android/coach/src/main/kotlin/works/windmill/coach/field/PhotoSources.kt` |
| **Audio files · Voice or sound recordings** | What is said to Talk, while it is said. We keep none; the AI service we use may for 30 days, so it is not ephemeral | Optional | App functionality | `docs/foundation/journal-talk.md` |
| **App activity · App interactions** | Counts of what is opened and chosen, in words of the app's own and numbers, never a text of the person's | **Required**: there is no switch | Analytics | `docs/ANDROID_OBSERVABILITY.md`, *Events* |
| **App activity · Other user-generated content** | Roadmaps, journal pages, notes, the words in a report | Optional | App functionality, Personalization | `packages/device/crates/{roadmap,journal,gym}/src` |
| **App info and performance · Crash logs** | A crash's type and stack, without its message | **Required** | Analytics | `apps/android/app/src/main/kotlin/works/windmill/app/SentReport.kt` |
| **App info and performance · Diagnostics** | Calls that failed, how long they took, freezes | **Required** | Analytics | `docs/ANDROID_OBSERVABILITY.md` |
| **Device or other IDs** | A random id for events signed out and another for each sign-in; a random key for asking Coach signed out | **Required** | App functionality, Analytics, Fraud prevention and security | `packages/device/crates/ai/src/installation.rs`, `packages/device/crates/account/src/event_queue.rs` |

*Personalization* is ticked where Coach or echoes read the type to suggest something ("showing recommended content or
suggestions"). *Fraud prevention and security* is ticked for the ids by which the share of AI is counted.

**The day the sale opens (step 33):** add **Financial info · Purchase history**, optional, App functionality and Account
management. Payment info stays empty: Google takes the payment and we never see how.

### What is not collected, and why

| Google's type | Why not |
|---|---|
| Location, approximate too | No permission, and none is worked out. Google asks for it also where it is "inferred, such as via IP address": our service counts addresses under a one-way scramble to keep one network from taking everything, and works out no place (`packages/service/ARCHITECTURE.md`). Events go on without an address (`services/accounts/crates/vendors/src/amplitude.rs`) |
| Address, phone number, race, beliefs, sexual orientation, other info | Never asked. A person may write such things in a page or to Coach; that is counted as user-generated content and messages |
| Payment info, credit score, other financial info | Nothing of the kind |
| Emails, SMS | Nothing of the kind |
| Videos, music, other audio | Nothing of the kind |
| Files and docs, calendar, contacts | Nothing of the kind. Files that a person saves or hands on through Android's own sheet stay their act |
| In-app search history | A search runs on the phone and is not told |
| Installed apps, web browsing history | Nothing of the kind |
| Other actions, other app performance data | Counted under *App interactions* and *Diagnostics* |

A copy that Android itself makes for a new phone is not declared: it holds the stores alone, and goes to the cloud only
where nobody but its person can open it (`apps/android/app/src/main/res/xml/copied_to_a_new_phone.xml`).

### Why no row says *shared*

These companies do get data, each for one job of ours. Google calls them service providers and does not count that as sharing.
What goes to an AI service goes only after the app has asked and a person has turned it on
(`apps/android/shell/src/main/kotlin/works/windmill/shell/AiServicesAsk.kt`). No sentence of the listing may make "we share
nothing" of it: a journal's pages go to an AI service while echoes are on.

| Company | Job | Gets |
|---|---|---|
| Anthropic | Coach, echoes | Questions, what Coach reads for them, photos; journal pages while echoes are on |
| OpenAI | Talk | The voice of a take |
| Amplitude | Counts | Events with a random id or the account's |
| Sentry | Failures | Reports of crashes and failed calls |
| Resend | Sign-in mail | The address |
| Cloudflare | The network before our servers | Every request on its way |

- **Not known:** whether a contract with each says that it works on our instructions, which the word *service provider*
  needs [G2]. The owner looks at the six agreements. Where one is missing, its rows become *collected and shared*.
- **Not known:** whether Sentry's project keeps a connection's address. The app sends none and does not ask Sentry to
  read it off the connection: Sentry's library does so only where it is told to send what it knows of the user [S1], ours
  is not told, and `SentReport.kt` leaves the user out. To be certain, *Security & Privacy → Prevent Storing of IP
  Addresses* is switched on in the project [S2].

### The form as a file

The console takes a CSV instead of the pages. Its sample still has the questions of 2021 and none about deletion, so the
pages are the surer way. Export the file afterwards and keep it: the next version starts from it.

---

## 3. Content rating

*App content → Content ratings* [G6]. IARC's questions stand in the console alone, so this gives the facts by topic. The mail
address that the form asks for is where the certificate goes: **not known**, the owner's choice.

| Topic | Answer | On what it rests |
|---|---|---|
| Kind of app | An ordinary app; not a game, not a social network | Three rooms of a person's own: Roadmap, Journal, Gym |
| Violence, blood, fear | None | No such picture or text is ours |
| Sexual content, nudity | None | The same |
| Coarse language | None | The same |
| Alcohol, tobacco, drugs | None | The same |
| Gambling, real or played | None | The same |
| Hatred, extremism | None | The same |
| Do people see what others make? | **Yes.** A roadmap whose owner makes a public link can be read by whoever has the link, and stands in the gallery on the web | `packages/device/crates/roadmap/src/sharing.rs`, [terms](https://windmill.works/terms.html) |
| Can people talk to each other? | No. There is no chat, no comment and no profile | No such page in `apps/android` |
| Does it show others where somebody is? | No | No permission for a place |
| Does it make content with AI? | **Yes**: Coach answers questions in words, for whoever turned it on. Each answer can be reported in the app | `apps/android/design/src/main/kotlin/works/windmill/design/over/ReportDialog.kt` |
| Does it sell digital goods? | No, until step 33; then **yes**, a subscription | `docs/foundation/subscriptions.md` |
| Is it a browser or a door to the open web? | No. A link opens in the phone's browser | `apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/steps/StepTexts.kt` |

A rating follows from the answers and is not chosen. On the App Store the app has 9+, which rests on the iPhone showing no
gallery of other people's roadmaps ([R-16](../../foundation/roadmap-ios.md)). The questionnaire is answered anew once an
answer changes: with the sale at the latest.

---

## 4. Ads

*App content → Ads* [G7]. **No, my app does not contain ads.** No library for ads is in the build
(`apps/android/gradle/libs.versions.toml`), and nothing in it promotes another app. Google does not count an offer to buy in the
app as an ad.

**Advertising ID** [G8]: **No, the app does not use one.** The permission `com.google.android.gms.permission.AD_ID` is not
among those that `apps/android/check-app.sh` allows.

## 5. Government apps

[G11] **No.** Windmill is made for no government, speaks for none and passes on no information of one.

## 6. Financial features

[G13] Tick **My app doesn't provide any financial features.** A subscription that Google sells is no such feature.

---

## 7. Permissions, and why each

The build fails with one more or one less (`apps/android/check-app.sh`); the microphone's line joins that list with Talk.

| Permission | Who grants it | What for |
|---|---|---|
| `INTERNET` | Android, unasked | Syncing, signing in, the AI services |
| `ACCESS_NETWORK_STATE` | Android, unasked | To hear that there is a network again and send what waited |
| `POST_NOTIFICATIONS` | The person, asked in their first workout after a line that says what for | The workout under way, with its rest, outside the app |
| `POST_PROMOTED_NOTIFICATIONS` | Android, unasked | The same notification as a Live Update, from Android 16 on |
| `RECORD_AUDIO` | The person, asked at the first press of Talk, after *Turn on Talk?* | To write down what is said to the journal |
| `works.windmill.app.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION` | The build's own | Keeps other apps away from the app's receivers |

- **No permission needs a form of its own** [G14]: no place in the background, no SMS or calls, no photos or videos, no
  list of installed apps, no service in the foreground, no exact alarm.
- **Photos** come through Android's own picker, one at a time, and **the camera** through the phone's own camera app, so
  neither asks for a permission (`apps/android/coach/src/main/kotlin/works/windmill/coach/field/PhotoSources.kt`).
- **The microphone is in the health policy's scope** [G3b], since Gym makes Windmill a health app. So the app says what is
  recorded and where it goes before Android asks, and the person turns it on. *Turn on Talk?* does that:
  "It works with an AI service we use", "Your voice, as you speak". The privacy policy says it in the same sense.

---

## 8. Target audience and content

*App content → Target audience and content* [G15]. **Not known: the owner decides.** Neither the terms nor any page of ours
names an age today.

**The advice: 18 and over, alone.** Coach speaks about bodies, weight and training, and the journal holds what is most personal.
Whoever ticks an age that counts as a child's anywhere takes on the Families policy as well, and Google tells an app that
targets anybody under 21 to look at each country's law. A younger person who installs the app is not turned away by this
answer; it says whom it is made for.

| Question | Answer |
|---|---|
| Target age | 18 and over |
| Could the store listing appeal to children without meaning to? | No: no toys, no cartoon figures, no play |
| Ads | None |

If 18 and over is chosen, a sentence in the terms says the same.

---

## 9. Deleting an account

Asked inside *Data safety* [G5].

| Question | Answer | Where |
|---|---|---|
| Can people make an account in the app? | **Yes**: by a code sent by mail, with Google, with Apple | `apps/android/shell/src/main/kotlin/works/windmill/shell/SignInSheet.kt` |
| Where in the app is it deleted? | You → the account → *Delete account* | `apps/android/shell/src/main/kotlin/works/windmill/shell/DeleteAccountPage.kt` |
| **The address on the web** | `https://windmill.works/app/settings`, at its foot: *Danger → Close account* | `web/src` |
| What if that address needs a sign-in first? | It does, by the same mail or by Google. `https://windmill.works/support.html` tells the way in words and gives an address for mail, so it is the better one to file once it names the Android app | `web/public/support.html` |
| Can part of it be deleted without the account? | Yes, by hand in the app: a page, a roadmap, a workout, a weigh-in, a note. There is no address for it, so the question that asks for one stays empty | |

**What is said about time and rests**, the same as [privacy.html](https://windmill.works/privacy.html): everybody is
signed out at once; for 30 days signing in again takes it back; then the account and what is in it are erased. What
outlasts it: how much of our AI the account used, the records of its requests for 90 days, a subscription's record, a receipt of the
closing for 35 days, a one-way mark that keeps late data out, and what Amplitude, Sentry, Resend and our backups hold
until their own time ends.

- **Not known:** whether Amplitude and Sentry are asked to erase a person's events when an account is erased. Google wants
  a service provider to be asked [G5]. No code of ours does it.

---

## 10. What else the page asks

**The privacy policy:** `https://windmill.works/privacy.html`. In the app it is reached from *You → AI services* and from the question
about an AI service. Before it is filed, it must say of Android:

- which key and which ids the app keeps, and that events signed out and signed in are never joined
  ([ANDROID_OBSERVABILITY.md](../../ANDROID_OBSERVABILITY.md));
- what a failure report holds, and that it holds no language, no start time, no memory and no id of the installation
  ([android.md](../../foundation/android.md), *Step 35*);
- what a reported answer holds and that it is kept for 365 days;
- that Talk, photos and signing in with Google and with Apple are in the Android app too;
- what a notification is for. Google also asks that the page be plainly labelled a privacy policy [G10]; its title is
  *Privacy — Windmill*.

**Sign-in details** [G7]. Everything but syncing works without an account, and the reviewer gets one all the same. *Any
other instructions*:

> The app works without an account. To sign in, choose the email way, type the address above and then the code above. The
> code never changes for this account, and no mail is sent. The account holds an invented person's roadmap, journal and
> training log. Coach and Talk ask before they are turned on.

The address and the code come from `tools/reviewer-account/set-up.sh`, which keeps them in a file outside the repository.
**Not known:** whether that account has Windmill One, without which nobody can try Talk. Somebody other than its maker signs in
with it once before it is filed.

**AI-generated content** [G16] has no form. Its rule is met: *Report this answer* stands on each answer of Coach in the app.

**News:** no; the app is none and does not call itself one.

**Child safety standards:** not asked: they are for social, dating and chat apps, and Windmill is none.

---

## What only the owner can say

1. The sentence in the terms on what may not be published (the first table, 1).
2. The two sentences about health, and where the app says its own.
3. The target age. The advice is 18 and over.
4. Whether each of the six companies works under an agreement that makes it a service provider.
5. The mail address for the rating's certificate.
6. Whether Sentry's switch about addresses is on.
7. The changes to the privacy policy, the terms and the support page.

## Sources

Google's help pages, read on 2026-12-30. They carry no date of their own but for changes they announce.

| | Page | Address |
|---|---|---|
| G1 | Health apps declaration | support.google.com/googleplay/android-developer/answer/14738291 |
| G2 | Data safety (its last announced change: 2023-12-05) | …/answer/10787469 |
| G3 | Health content and services, the policy | …/answer/12261419 |
| G3b | Health app categories, with the permissions in scope | …/answer/13996367 |
| G4 | Personal and organization accounts | …/answer/13634885 |
| G5 | Account deletion | …/answer/13327111 |
| G6 | Content ratings | …/answer/9898843 and …/answer/188189 |
| G7 | The App content page: privacy policy, ads, sign-in details | …/answer/9859455 |
| G8 | Advertising ID | …/answer/6048248 |
| G9 | User data, the policy | …/answer/10144311 |
| G10 | The same page, *Privacy Policy* | …/answer/10144311 |
| G11 | Government apps | …/answer/9514050 |
| G12 | User-generated content, the policy | …/answer/9876937 |
| G13 | Financial features | …/answer/13849271 |
| G14 | Permissions and foreground services | …/answer/16558241 and …/answer/13392821 |
| G15 | Target audience and content | …/answer/9867159 |
| G16 | AI-generated content | …/answer/13985936 |
| G17 | Every policy in force since 2026-12-09 | …/answer/17105854 |
| S1 | Sentry for Android: identify users, data collected | docs.sentry.io/platforms/android/enriching-events/identify-user, …/data-management/data-collected |
| S2 | Sentry: the switch about addresses | docs.sentry.io/platforms/android/enriching-events/identify-user |
