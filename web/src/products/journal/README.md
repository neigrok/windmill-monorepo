# Web journal sync

Pages live in the browser replica (`self/journal`) and change only through the engine. The law is
[engine.md](../../../../docs/foundation/engine.md) A.3 and the shared scenes of
`packages/api-contract/journal/domain/`. The pure `domain/` owns the page document, the first run's state, their rules
(`page.js`, `journalRules.js`), the page's saves (`writing.js`), Talk and the echoes' comparisons. `pages.js` runs its
actions and reads the room's pages (`pagesOf`, `corpus`); `editor.js` is today's editor and `usePages.js` draws it.
`journalApi.js` holds the account's echoes over the session cookie, which a signed-out seat has none of (`useEchoes` reads
only with an account).

`talk/` is Talk (`docs/foundation/journal-talk.md`): words appear on today's page while the person speaks, streamed
through the AI service's live door. `domain/talk.js`, `domain/take.js` and `domain/talkWriting.js` are its pure logic,
which `test/products/journal/domain/talk.test.js` runs over the shared stories; `talk/access.js` the checks a press makes,
the browser's word on the microphone and whether a press opens quick, its microphone open from the touch; `talk/standing.js`
the account's standing that decides it, the one thing Talk keeps in the browser's storage (`journalTalkStanding`, an
account id and whether it opens quick), forgotten at every account change; `talk/capture.js` and `pcmFrames.worklet.js` the
microphone, framed in an audio worklet; `talk/driver.js` the take in one tab, which holds a Web Lock on the day's page,
keeps the screen awake while it runs and saves through the engine; `talk/finger.js` the pointer on Talk, a tap, a hold or
a lock; and `talk/Talk.jsx` the rail's Talk, its lock and Stop, the Talk line in the band's place and the band.

## A page's save

An editor saves the page it holds with the page it was **typed over** (`SavePage`'s `document` and `typedOver`), and a save
writes only what differs between the two: words as a text write over the text they were typed over, which the engine merges
with whatever has come since (engine §6.11), and each changed answer. `source` goes with words alone. After a save the
document it saved is the page the next words are typed over (`savePage` answers it), so words typed while a save is under way
join once. A save of what the device holds already is no write.

Only a body with non-whitespace text makes a journal day. An answer without words is kept and makes no page. A page left
without writing where it had some is deleted: the empty page is saved, answers and all.

Signed out no server joins two edits, so the save does (`HeldDay.plan`): it merges its words into the page the device draws,
writes the day whole with everything the first run has retired, and takes the place of the day's earlier saves
(`Reader.unsentWrites`), so one write a day waits for a sign-in. The account then joins it to its own page of the day, its own
words first. A journal without a written page joins an account unasked (`adoptionAnswer`).

A page the rules refuse, past its bound, writes nothing. One the server refuses is drawn no more, so `pagesOf` joins the
refused save's words and answers back into the day's page from its notice; the next save carries them and dismisses the
notices the editor was showing. It is never typed over the refused words, though a save made over them may draw them still:
a save of the words the device draws already writes none of them, so it dismisses no notice (`PageEdit.isDrawnIn`).

## Today's editor

`editor.js` keeps one `PageEditor` for each engine in the tab, outside the room, and `usePages` subscribes to it and draws. It
holds at most one unsaved **writing**: a day, the document on the screen and the page it was typed over. Typing shows at once
and is saved 600 ms after the last keystroke, one save for the burst; the page hiding saves it at once. The page on the
screen is the store's whenever nothing is unsaved.

A page can hold a mood and an energy from before 2026-12-27. The room draws neither and asks for neither; the document the
editor saves carries them, so every write leaves them as they are, and Settings' export prints them. `engine.test.js` pins
that through typing, a sign-in, a merge, a Talk take with its Undo and an export. A page emptied of its words is deleted, and
its mood and energy go with it, as on every client.

A writing that was not kept stays with the tab until a save lands, whatever room the person goes to: Journal shows it again,
the next change saves it, and the browser asks before the page closes, reloads or leaves. The line beside the day says why it
is not saved, also as the person types on, and says nothing of words whose save is on its way.

The canvas draws the replica this tab draws (`useSyncReplica`): while the shell has settled an account the engine's
replica is not bound to, as when another tab signed someone else in, it draws nothing of that replica until the shell
catches up. A page restored from the back/forward cache keeps the canvas, what was typed and its scroll.

What is typed belongs to the seat it was typed under, its binding, which a re-identify keeps. A sign-out made in the page's own
tab saves it there before it counts what is unsent (`routes.js` `signOutBegins`), and a sign-in before the seat changes
(`seatWillChange`). A save that comes due after another tab moved the seat is refused (`ReplicaChanged`) and lands in no other
by itself. Words typed while no account held the replica are saved into the seat that stands, as everything that replica held
goes with a sign-in. Words typed under an account stay on the screen, unsaved, and the person's next change saves them there.
Either way they keep the page they were typed over, so only the words that seat had not saved join the page of the day there.

`test/products/journal/editor.test.js` proves the editor on Node over the real engine, with a store that refuses, hangs and is
slow; `browser.test.js` proves what needs a browser, and `boot.browser.test.js` boots the shell over a seeded browser copy in
Chromium.

At midnight the editor settles what is unsaved on the day it was typed and then opens the new day's page. A writing that
cannot be saved keeps its day on the screen until the person changes it.

Settings' export (`settings/journalExport.js`) is one Markdown file of the room's written pages as
the room shows them, read from the replica: signed out the browser's own, and on a bound replica, once
the engine's first pull of `self/journal` ends, the account's pages with this browser's unsent and refused saves in
their day's place. It fails after 30 seconds without that pull,
and fails rather than export another account's pages when the account changes while it waits. It asks
the backend for nothing. Settings shows it on both seats and counts those pages before anything is pressed, at once signed
out and on a bound replica once that first pull ends; where there are none it offers no export, and an export that finds
none hands the browser no file.

Search (`search/`) indexes the corpus on the device: words first, then meaning, bge-small-en-v1.5 q8
in a worker on wasm, never WebGPU, which miscomputes the quantized model. The worker takes its
onnxruntime-web runtime from the build, where Vite copies the package's wasm as a hashed asset, and
its weights from `/models/`; `public/sw.js` keeps the runtime in its asset cache and the weights in
`windmill-models-v1` after first use, and neither joins the offline shell. One opening of search
starts one model worker however often the pages change while it is open, and closing it ends the
worker, so the next opening tries afresh and a connection that comes back brings meaning back. Offline is
the engine's word on the connection, an unreachable server included, which signed out it learns from the shell's reads
of the account. Offline before its first use in
this browser (remembered under `windmill:journal-search-meaning`), the search's foot says search by
meaning needs a connection the first time; a browser where it came up before and that keeps it no
longer answers in words, with the words-only foot. The service worker keeps no redirected answer,
drops an older `windmill-models-*` cache at every activation, and tells the pages it controls when the
browser would not keep the weights.
`test/products/journal/search/neuralOffline.browser.test.js` builds the app and proves in Chromium
that meaning works offline after its first use, says it needs a connection before it, signed out with the server out of
reach and the browser online too, reporting nothing to Sentry, comes back with the connection, and leaves the shell
without its worker and runtime; it is skipped when
`public/models` lacks the weights, which `npm run build`'s `prebuild` fetches.

An echo stands beside its page as a note (`echoes/EchoNote.jsx`) where the window has a margin, and behind a count on the
page's date line (`echoes/PageEchoes.jsx`) where it has none; `useEchoes` asks for that width, reads the account's echoes
and holds what is open. `echoes/echoPages.js` finds each quotation in the words the device holds: one that is not there is
not drawn, and a press looks once more before it goes. Quotations compare in NFC; saved writing retains its original
bytes. The domain matcher returns whole-grapheme UTF-16 ranges in the current source, with segmentation supplied by the
echoes boundary, and equivalent quotation spellings share one arrival identity.

The shared scenes run on this domain in `test/products/journal/domain/`, each also with its records reversed; the engine and
Chromium tests of `test/products/journal/` run aborts, restarts, offline writing, refusals and several tabs.
