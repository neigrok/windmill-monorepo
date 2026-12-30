# Web

One Vite/React superapp for roadmap, journal and gym. Brand rules are in [AGENTS.md](../AGENTS.md);
[STRUCTURE.md](../STRUCTURE.md) defines dependency direction.

## Boundaries

- `shell/` owns routing, account, billing, settings, marketing chrome and platform services.
  `shell/products.js` composes product registrations.
- `products/<product>/` owns each product's routes, UI and domain logic, and the rails it syncs on.
  Products may use shell platform services but cannot import another product or the `/app` chrome.
- `design-system/`, `styles/` and `telemetry/` are product-neutral.

`test/shell-boundaries.test.mjs` checks imports, product landing registrations, declared rails and public
entry points. Tests mirror `src/` under `test/`.

## Navigation

`shell/navigation.js` owns the accepted location and history state. It initializes before React
mounts; route consumers subscribe with `readNavigation`/`subscribeNavigation`, never native URL
events. Indexed entries carry additive `windmillHistory: { chain, position, entryId }`; replacements
retain identity and pushes allocate it. `windmillNavigation` retains the account-page predecessor
separately.

A voluntary action uses `requestNavigation({ key, context?, run })`. The coordinator captures a
frozen `context: { kind: 'navigation' | 'sign-out' }`; omission and native history mean
`navigation`. Unknown explicit kinds throw a static TypeError. Voluntary sign-out supplies
`sign-out` before any cleanup. Guards receive that same context through `blocked(context)` and
`onBlocked({ token, context, proceed, cancel })`; existing zero-argument guards remain compatible.
Context is never inferred from a request key or mutable account state. Repeated keys keep the first
intent's context. An unblocked action runs synchronously; its promise resolves to `{ status:
'completed', value }` or `{ status: 'cancelled' }`. The first pending key wins while a guard is
registered; the same key shares its promise and other requests are cancelled. With no registered
guard, an asynchronous action does not lock later navigation: each caller retains its existing
stale-completion checks. Before its first history write, an unguarded transaction takes the current
owned history entry, including its predecessor and state. A later transaction or native acceptance
takes a new history generation; an older action cannot publish over it. The new owner also takes
responsibility for history already applied but not yet published.

`run` receives the explicit transaction for its entire compound action, including history metadata,
selection, view changes and tracking. Its writes publish together when the action completes. Nested
work receives that transaction; there is no ambient bypass. Each transaction owns its working and
applied snapshots. Exact physical entry identity is checked before each write and publication.
During restoration, queued mutations replay only when the exact origin returns.

Every active action is registered with the coordinator before execution. Success and failure use one
completion path, independent of guard ownership. A result with no navigation effects settles without
waiting for another action's traversal. Failure closes writes and drops only unapplied mutations;
already-applied history is reconciled and published after exact restoration before the result
settles. Restoration retains its own target and deadline even when the action fails. Successful
restoration wakes all active actions. Unknown fallback and disposal revoke their capabilities and
settle them; a late rejection still reports once and cannot resume navigation.

System reconciliation uses `replaceLocation`, `replaceEntry` or `updateNavigationState`; intentional
raw state resets remain resets apart from the history index. A system rewrite requested during a
transient native traversal is bound to the accepted entry and consumed only when that entry is
restored. Unknown acceptance, failed restoration or an approved departure discards that stale
rewrite; the data or security cleanup itself remains immediate. A legacy door (`#/app`, `#/settings`, …
on another path) upgrades during `App`'s render and catches the URL bar up in a layout effect; the
Shell keys its room on the accepted pathname, so a room mounted before the upgrade lands mounts again.

A product can register one identity-bound guard with `blocked`, `onBlocked` and synchronous
`onUnrestorableNavigation`. Releasing that registration cancels its unanswered decision; an admitted
action can finish after its original view unmounts. Roadmap registers its single shared-field draft through
its persistent product session provider. Indexed
native Back/Forward restores the accepted entry before asking, retains the first destination, and
uses positional traversal without replacing Forward history. Every newly observed indexed
displacement can correct the remaining distance to that immutable origin, under one deadline. Paired
events at the same entry are coalesced; no event proves that the browser's traversal queue has
drained, and later events still reconcile. Continued interference can reach the retained-draft
timeout fallback. Proceed and Cancel share one decision latch; public Cancel cannot revoke an action
after Proceed. An unexpected asynchronous failure still reports if native fallback has already
revoked its navigation capability. An unknown native entry invalidates the pending decision, retains
the product's draft through its callback before publication, and starts a fresh chain. A failed
retention callback withholds publication; restoration timeouts use the same retention boundary. The
classic History API cannot preserve the original position for an unindexed entry. Voluntary sign-out
enters through admission before any sync cleanup; forced account replacement remains outside it.

The navigation contract gate includes direct adapters and the feature wrappers that execute them.
Run it from `web/` before the full build, with a 300-second process limit and the 120-second file limit:

```sh
node --test --test-concurrency=1 --test-timeout=120000 \
  test/shell/navigationCoordinator.test.js \
  test/shell/navigation.test.js \
  test/shell/navigation.browser.test.js \
  test/shell/navigationRaces.browser.test.js \
  test/shell/App.browser.test.js \
  test/shell/auth/AuthProvider.test.js \
  test/products/journal/echoes/useEchoes.test.js \
  test/products/roadmap/paste/NewTreeBirth.test.js \
  test/products/roadmap/SkillTreeView.stepInput.browser.test.js \
  test/products/roadmap/SkillTreeView.deleted.browser.test.js \
  test/products/roadmap/SkillTreeView.stepRead.browser.test.js \
  test/products/roadmap/step/StepDraftRecovery.browser.test.js \
  test/products/roadmap/coach/coachPage.browser.test.js \
  test/products/roadmap/coach/roomCoach.corners.browser.test.js \
  test/products/roadmap/coach/roomProposals.browser.test.js \
  test/products/roadmap/identity/doors.replica.browser.test.js \
  test/products/roadmap/folders/YourRoadmaps.folders.browser.test.js \
  test/products/roadmap/kept/KeptHere.browser.test.js
```

Keep this consumer list current when another hook, rendered door or browser host starts executing the
navigation contract; a search for direct imports alone misses those wrappers. The shared
`test/shell/navigationBrowser.mjs` fixture supplies complete URL and history behavior for hook tests.
History-state assertions include the complete expected shell metadata and preserved entry identity
alongside product fields.

## Localization

Copy is read through a translator from catalogs, in eight languages: English (`en`, the source and the fallback), German
(`de`), Spanish (`es`), French (`fr`), Brazilian Portuguese (`pt-BR`), Russian (`ru`), Bengali (`bn`) and Indonesian
(`id`). The browser's languages decide; there is no picker.

- `platform/i18n/index.js` holds `AVAILABLE_LOCALES` and `SOURCE_LOCALE`. `APP_LOCALE` is the first of
  `navigator.languages` the app ships, matched by language alone (de-AT reads German, pt-PT Brazilian Portuguese, `in`
  Indonesian), else English; in Node, where there is no document, always English. `main.jsx` sets `<html lang>` to it.
  `message.js` parses and formats the ICU MessageFormat subset.
- Each owner keeps its copy in its own `i18n/`: `shell/i18n` (`shell.*`), `design-system/i18n` (`ds.*`)
  and `products/<product>/i18n` (`roadmap.*`, `journal.*`, `gym.*`). A catalog is a folder holding
  `index.js`, which exports `t`, and one `<locale>.json` per locale, a flat object of key to message. A file
  reads only its own owner's catalogs.
- An owner keeps a catalog per moment its files load, so a page downloads only the copy it shows.
  `i18n/entry/` holds the copy of the files the brand root loads: what the entry chunk carries (the
  shell's landing chrome and sign-in, each product's route table and landing head, and what they import,
  such as gym's runtime) and each product's brand-root picture (`marketing/RootPicture.jsx`). `i18n/app/`
  holds the copy of the app's chrome and Home: the shell's `/app` chrome and each product's row on Home.
  `i18n/settings/` holds the copy of the settings page: the shell's page, each product's settings sections,
  and what they import. A product's `i18n/landing/` holds the copy of its landing page (the page module its
  landing head names, the pictures that page loads, and what they import). `i18n/` holds the rest and loads with the rooms. Every tier's
  `t` reads `entry/` and its own catalog, and `settings/` also reads `app/` because the page sits inside the
  app's chrome, so a word lives once, in the latest catalog every file that shows it reads: a word the
  settings page and the chrome share lives in `app/`, and a word two other moments share, such as a landing
  and its room, in `entry/`. A file imports `t` from one tier, and its strings live in the `en.json` beside that
  `index.js`; `test/shell-boundaries.test.mjs` names a file that reads the wrong one. The shell keeps
  `entry/`, `app/`, `settings/` and `i18n/`; the design system loads with the entry and keeps one catalog.
- A tier's `index.js` imports its English catalogs and exports `translation(locale)`, which imports the same tiers' copy
  in a language as ``import(`./${locale}.json`, { with: { type: 'json' } })``; its `t` is
  `createTranslator(english, await loadTranslation(translation))`. The top-level await holds every module that imports
  the tier until the app language's copy is there, so the first render, and every module-level `t()`, is already in that
  language. `scripts/catalogs.js` builds it: its `catalogImports()` plugin turns each catalog import into a lookup in a
  glob of that folder's other languages, and stops the build on any other import in a tier's index; `catalogChunk` puts
  each tier's copy in one language in one chunk (`i18n-entry-de`, `i18n-gym-de`, `i18n-gym-landing-de`); and
  `BUILD_TARGET` is the browsers that await at the top of a module. Every Vite build of the app's source, the test
  hosts' included, takes the plugin and that target. English stays in the chunk that imports it, so an English visitor
  downloads no other language.
- To add a string, add `"gym.log.emptyTitle": "No workouts yet"` to the `en.json` beside the `index.js`
  your file imports `t` from (`i18n/index.js` unless the brand root, the app's chrome or home, the settings
  page or a landing loads the file), its translation to each of the seven `<locale>.json` beside it, and call
  `t('gym.log.emptyTitle')`. [Translations](../docs/design/translations.md) says how one is written and holds each
  language's words. A key is the owner's namespace plus dotted camelCase segments, at most 80
  characters, written as a string literal at its call site. Map an enum to copy with an object of `t()`
  calls, never a built key, and never pass `t` around or bind another `t`.
- The first segment after the namespace names an area. A word an owner's surfaces share in one meaning —
  Cancel, Retry, Close, Save, Undo, Untitled roadmap — lives once under `<ns>.common.*`; a word that only
  looks the same (Board's Done column, the shortcut legend's Delete key) keeps its own key. Every owner
  names its landing head's words `<ns>.landingHead.*`.
- A message is one whole sentence with arguments, never assembled from fragments or around another message's noun:
  `Hello, {name}`, `{count, plural, =0 {No sets} one {# set} other {# sets}}`, `{kind, select, rest {Rest day} other
  {Day}}`, and a sentence that differs by product selects on the product id (`shell.scopes.readLine`). A count beside a
  word is always a plural, even where English reads the same for one; the catalog test fails one that is not, but for the
  figures it lists that count no word beside them (a place, a unit symbol, a fraction, a list of names). `''` is an
  apostrophe and `'{'` a literal brace; a lone `'` and `’` are themselves. The plural category comes from
  `Intl.PluralRules` of the app locale, never the system's. No code reads meaning out of copy: compare values, not
  rendered words, and change a translated word's case with `toLocaleUpperCase(APP_LOCALE)`.
- Formatting stays out of the translator: an argument and `#` render as `String(value)`, so the caller
  formats a number or date and passes the result. To show a formatted count, select on the number and
  show the string: `{count, plural, one {{shown} set} other {{shown} sets}}`.
- Every number, date, time, list and duration a person reads is spelled in `FORMAT_LOCALE`, beside `APP_LOCALE`: the
  first of the browser's languages whose language is the app language, keeping its region (en-GB, de-AT), else the app
  language, always with Latin digits (`-u-nu-latn`, so Bengali reads 1234 and not ১২৩৪). Call `Intl` with it; never
  `toLocale*String()`, a locale literal or a hand-written month table, AM/PM or `k`. `dateParts(at, options)` gives a
  date's parts in the form that date gives them (a month inside a day), for a message that sets them in its own
  order; a month standing alone is `Intl` with no day. A heading or line that opens with such a name passes through
  `capitalized` (French `Mercredi`, Russian `Среда`); inside a sentence it keeps its lower case. `decimalText` spells a
  reading's decimals.
- A field a person types a number into opens on `decimalField(value)`, every digit with the formatting locale's
  separator, and reads what was typed with `parseDecimal`, which takes `,` or `.` as the decimal separator, a sign (`+`,
  `-` or `−`) and an exponent, and answers NaN for anything that is not one number: `72,5` is 72.5 and `+2,5` is 2.5 in
  every language.
- `t` returns a string, or a fragment when an argument is an element (`{ when: <strong>{day}</strong> }`).
  An argument passed as `null`, `undefined` or a boolean shows nothing, as `{x}` does in JSX.
- Outside a production build a missing key, an absent argument, a message that does not parse and a
  plural count that is not a number throw, in every language, and so does a tier whose catalogs cannot load. A
  production build reports `i18n-missing-message` once per key per page load ([observability](OBSERVABILITY.md)) and
  shows what it can: English for a key the app language lacks or a message that does not parse, nothing in an absent
  argument's place, the `other` branch for a count that is not a number, and nothing at all, never the key, when English
  cannot show it either. A tier whose catalogs cannot load shows English and reports `i18n-catalog-load` once per
  language per page load.
- `test/platform/i18n/catalogs.test.mjs` checks every owner in every locale: each `t()` key is a literal
  the catalog its file reads holds, its arguments match its message, every locale holds exactly English's keys, each
  translation parses and keeps English's arguments and select options, every plural has each category its language's
  `Intl.PluralRules` picks (or exact `=N` options covering it) and none it never picks, a category standing for more than
  one count keeps the number English shows, no translation drops a plural English counts with (but in a language whose
  only category is `other`), every message lives in the latest catalog every file that asks for it reads,
  each tier's `t` shows every English message of the tiers it reads and its `translation(locale)` loads all of them in
  every other locale, no key sits in two catalogs, keys carry the namespace, and a file reads its catalog through one
  static, relative `import { t }`. A string that lacks a translation fails it, so a new string ships in all eight
  languages. In a language whose short dates end in a period in any region `Intl` spells it for (`14. Dez.`, `14 déc.`,
  es-PE's `14 ene.`), no message of the shell's settings catalog sets a period straight after an argument that holds one,
  which would read as two. The same file proves the rules
  on fixtures and on a translation it makes of every English message in each language's plural shape.
  `test/platform/i18n/hardcodedCopy.test.mjs` fails anywhere under `src/` but the showcase on JSX text with
  letters, on literal copy props (`COPY_PROPS` in `copyAudit.mjs`, also inside object and array literals
  such as a menu's `items`) and on literal `alert`, `confirm` and `prompt` sentences; its allowlist holds
  brand marks only. It reads JSX and those dialogs, not strings held in plain modules.
- A sentence one owner renders around another owner's words takes them as an argument: the shell's sync
  question shows a product's `sync.signedOutWork.counted(n)` ("3 pages"), and each owner keeps its nouns.
- Landing heads are read from catalogs at build time, in English, and escaped for the HTML text, attribute or JSON-LD
  they land in, and each landing's first HTML is drawn in English. `index.html` carries the brand root's English head,
  which the build pins to `shell/marketing/landingHeads.js` byte for byte. A visitor in another
  language preloads the copy the page awaits with its code (`scripts/appBoot.js`): every page's (the entry's and that of
  the product sessions mounted over every route, which a registry's `session.modules` names), and the room's, the
  landing's, the app home's or the settings page's. A landing's English first HTML stays hidden until the page draws in
  their language (`SiteFrame` lifts the boot's `data-wm-awaits-language` through `liftLanguageMark`), for 2.5 seconds at
  most; past that the English shows until the page draws, which reports `i18n-landing-reveal-timeout`. The document's
  head stays the English one. `test/scripts/appBoot.browser.test.mjs` builds the app and holds that each page fetches
  only the catalogs the boot preloaded for it, once a language other than English has its catalogs.
- Static documents in `public/` (the shelf pages, the 404 and the pause page) read no catalog and are English only.
- Every font stack draws each language: Inter's latin, latin-ext and cyrillic subsets, each fetched only for text in its
  range, then system faces, Bengali's named (`styles/tokens/fonts.css`).
- The showcase (`showcase/`, the unlinked `#/showcase` gallery) is a developer surface: its copy stays
  literal and the copy guard skips it.

## Run and build

Use the Node major selected by [web CI](../.github/workflows/web.yml), and check `node --version`
before installing or running the suite. Newer Node globals can conflict with the browser test harness.

```sh
npm run dev      # localhost:5173; development API defaults to localhost:8088
npm test         # complete Node test suite
npm run build    # fetch model weights, type-check the domain, run tests, then bundle
npm run bundle   # fetch model weights, check the sync browser bundle, build Vite and static landing shells
```

Use `npm run build` as the gate. `prebuild` fetches self-hosted weights into `public/models`;
`vite build` alone skips that step, tests and static-page generation. `npm run bundle` is the build without the type
check and the tests: Web Deploy runs it once its `check` and `test` jobs have passed.

With `APPLE_TEAM_ID` in its environment the build writes `dist/.well-known/apple-app-site-association`
(`scripts/appSiteAssociation.js`), the file iOS reads before it opens a roadmap's link in the iPhone app. Without it the
build writes no file and says so, and an identifier that is not ten capitals and digits stops the build. Web Deploy
passes the secret and holds a release that carries no file.

`public/.well-known/assetlinks.json` is the Android app's file for links; its certificates are filled in once the key of
the app's releases is decided. `public/signin/apple/index.html` is where Apple's page sends a person back to that app
([android.md](../docs/foundation/android.md) §7.1): one button, no event, nothing kept and nothing sent, and the service
worker leaves the address to the browser. `test/public/appleWayBack.test.mjs` holds both.

Web Deploy's `test` job runs the suite in four shards.

When Roadmap events or failure boundaries change, run the existing cheap observability audit before
browser tests and include it in the final verification gates:
`node --test --test-concurrency=1 --test-timeout=120000 test/products/roadmap/observability.test.mjs`.

The test runner caps ordinary file concurrency at four, using one fewer than the available CPUs
with a minimum of one. This bounds concurrent browser and Vite hosts. Runtime fuzz and performance
files run separately, one at a time.
Set `WM_TEST_CONCURRENCY=1 npm test` (or `npm run build`) to lower the ordinary-worker cap locally.
The setting accepts exactly `1`, `2`, `3` or `4`; empty or invalid values fail before any tests run.
The CPU limit still applies. Omitting it preserves the default; test coverage and timeouts do not change.

`WM_TEST_SHARD=2/4 npm test` runs the second of four shards: the sorted test files are dealt to the shards in turn, so
each file runs in exactly one shard of a total, and the run says first how many it took (`shard 2/4: 126 of 504 files`).
The setting is `shard/total` with 1 ≤ shard ≤ total; empty or invalid values fail before any tests run, and omitting it
runs every file.

A browser test that fails only on CI read something before it landed. Run it here as a busy runner does, from `web/`:
`WM_SCHEDULER_DELAY=50 NODE_OPTIONS=--import=./scripts/busy-runner.mjs node --test <file>`. The preload delivers every
page's `MessageChannel` messages 50 ms late, so React's scheduled renders, and the effects of renders no click or key
started, land after a test that does not wait for them reads; `WM_CPU_THROTTLE=n` also slows Chromium n times. The fix
waits for the condition the test reads, never for time. Run the whole file rather than one test by name: a race can need
the tests before it to show.

The runner makes one directory for the run, names it to the test files in `WM_TEST_RUN_DIR` and removes it when it exits.
The roadmap test host (`test/products/roadmap/skillTreeViewHost.js`) leaves each of its two bundles there for the files
that start after it; a file run directly with `node --test` builds its own.

Verify an existing build on the local stack (`tools/local-stack`) from the repository root; it serves the build with
`web/scripts/serve-built.mjs`:

```sh
python3 tools/web-e2e/web_stack.py --scratch <empty folder> --web web/dist
```

`serve-built.mjs` binds `127.0.0.1`, serves the existing files without rebuilding and proxies `/v1`,
`/oauth` and `/og/` on the same origin. The backend argument is an HTTP(S) origin without credentials,
path, query or fragment. WebSocket upgrades use fresh upstream connections because Drogon can
reject an upgrade on a connection reused after an HTTP request. Missing assets return 404; `/app`
and its extensionless descendants and `/t/:id` use the built index. Shared-tree paths verify the
frontend, not backend-rendered metadata; `/gallery` serves the built `gallery.html` when present.
The process exits after 30 minutes by default or on SIGINT/SIGTERM, closing HTTP and upgraded
connections. Readiness prints the port, resolved root and index SHA-256; requests and credentials
are never logged. This local verification tool sends no product events or Sentry reports.

## Static pages and search

`scripts/build-landing-shells.mjs` builds `/`, `/roadmap`, `/journal` and `/gym` from
`shell/marketing/landingHeads.js`, each product's `marketing/landingHead.js` and the page its registry entry supplies
(`landing.page`, the product's `marketing/landingPage.js`). These modules must be plain Node-readable data: no top-level
JSX imports or browser globals. Each landing has its own head, a product's with its questions as `FAQPage` beside its
`SoftwareApplication`. A landing's first HTML is its whole page, drawn at build time by the component that draws it in the
browser (`shell/marketing/firstHtml.jsx`) before any account has answered, so there is no second copy to keep: what a page
shows by theme or by width is decided in its stylesheet, never by code alone, and `test/scripts/appBoot.browser.test.mjs`
holds that nothing moves, resizes or changes colour as the code draws over it. A landing stands on the first HTML the
document arrived with while its code loads, and keeps it, links and all, when that code cannot
load (`shell/arrival.jsx`); that HTML is English, and a visitor in another language waits for the page unseen, up to 2.5
seconds (Localization). Shelf pages live in `public/`.

The build generates `sitemap.xml` from canonical URLs, excluding `noindex` pages; there is no
source sitemap to edit. `staticPageAssets.js` checks canonical, Open Graph and Twitter metadata
and supplies shared fonts, chrome, boot and appearance assets. Every dressed page links `/fonts.css`, the app's
`styles/tokens/fonts.css` with its Inter faces served under `/fonts/`. A page in `public/` names its look on
`<html data-look>`: with none it wears the family look (`/chrome.css`); `instrument`,
the pricing page's, links `/instrument.css`, which holds the brand root's look tokens resolved from
`styles/tokens/looks.css` and `scripts/staticInstrument.css`, and `/events.js` (`scripts/staticEvents.js`), which tells
the site's events under the page it names on `<html data-page>` ([observability](OBSERVABILITY.md)). The support page, in the
family look, links `/events.js` too. The build fails a page that misses its look's links or the box `/appearance.js`
fills, and one in the instrument look or linking `/events.js` that lacks the file or a page it knows.
`test/scripts/staticInstrument.test.mjs` holds the static header, footer and switch to `shell/marketing/site.css`'s
measures and colours. Both look sheets open on the app's `styles/tokens/radius.css`, so a static page draws the app's
corners. Missing landing modules fail the build.

Caddy serves real 404s, redirects extensionless static paths to their canonicals, serves the
association file as JSON at its own address and forwards `/gallery` and `/t/:id` to the backend.
Shared-tree pages receive tree-specific metadata; a page of any tree but a public one is `noindex`. The API host is
excluded from indexing. Cloudflare may add managed rules to `public/robots.txt`; inspect the live
response when checking crawler access.

Remaining search work: product-specific social cards and a public-tree sitemap. Hash routes cannot be independently
indexed. Organization social links and per-quest landing pages have no implementation here.

## Appearance and boot

`shell/appearance.js` stores the device preference and exposes it through `useAppearance`.
The app account menu and Settings' Account offer Light, Dark and System, over the one store; the site's footer on the brand root and the product landings offers
the same three as Auto, Light and Dark. A static page's switch offers what its box names: Light and Dark in the family
look's header, Auto, Light and Dark in the pricing page's footer. Browser chrome metadata follows the active room or landing and is restored on unmount.

`scripts/appBoot.js` stamps theme and ground colour before the bundle arrives. It reads rooms from
`shell/products.js` and colours from shared tokens, failing when declarations drift. It names the landing an address
draws, and a first HTML shows only at the landing it was drawn for: an app room, a shared tree's `/t/:id` and a `#/…` door
get the same `index.html` and show their ground until they draw. It preloads Inter's latin subset. For a visitor in a
language other than English it preloads the catalog chunks the page awaits and keeps a landing's English body hidden, at
most 2.5 seconds, until the page draws in that language (Localization). `test/boot.test.mjs` exercises the emitted script.

## Production

Production uses one origin: Caddy routes each product's paths to its service (`/roadmap`, `/gym` and `/journal`, and
roadmap's public `/v1/trees`, `/v1/gallery`, `/t`, `/gallery` and `/og`), and the other `/v1` paths and `/oauth` to the backend, which owns
accounts and sessions. Requests are relative and live sockets use the page's `ws(s)` origin. `VITE_API_BASE_URL` overrides
that one origin, for a preview build or a stack on this machine, whose origin must route to the services too.

`.github/workflows/web.yml` builds and rsyncs `dist/` on trusted runs. On a fresh host, web must
land before backend deployment because the embedder mounts weights from the web directory. Its paths
name every file outside `web/` and `packages/` a web test reads, so a change to one runs the tests that
read it; `test/web-workflow-paths.test.mjs` fails on a read the paths miss.
See [embedder operations](../services/embedder/README.md).

Watch every PR check with `gh pr checks <number> --watch --fail-fast --interval 45` under a bounded
process deadline. A workflow can still be running after one of its jobs has failed; filtering to
active jobs hides that failure. Confirm the check set belongs to the pushed head before merging. After the merge, follow
Web Deploy on the merge commit and then Web Smoke, which starts from it: a deploy is live-verified only when Web Smoke on
that commit passes.

`.github/workflows/web-smoke.yml` runs `scripts/smoke-roadmap.mjs` from the deployed commit after every successful deploy of
web or the backend on main, and by hand with a base URL and a public roadmap id. It walks the demo, a public roadmap and the
landings as a signed-out reader at 390, 744 and 1440, and makes one returning visit through the service worker at 1440,
read-only, with the event intake and Sentry blocked and the sync engine's pull let through as the read it is. It fails on a page
error, a console error, a failed same-origin request other than the anonymous `/v1/me` 401, a Graph with no painted pixels, a
session the server never answered, any Sentry attempt, a `client_error` beacon, a landing the app never mounted over, or a
service worker that never took the page and primed its shell or answers a returning visit badly. On a site that serves its
own API, as production does, it also fails unless `/.well-known/apple-app-site-association` answers `200` as
`application/json` with no redirect and holds what the build writes for the team it names. The step link takes its
step from the reader's Board and the roadmap's visibility from its share page, and a session is answered once the engine
has pulled the roadmap and follows it live. Against a local stack (`serve-built.mjs` renders no
share page), pass the backend as `--api`. `scripts/benchmark-board.mjs` measures the Board under CPU throttling, on roadmaps
it plants through MCP (`scripts/roadmap-rig/planter.mjs`); `--mode opening` measures only a new browser's first visit, by
phase, from the marks the room leaves on the page's timeline (`src/products/roadmap/room/openingMarks.js`). It is a
measuring tool, not a gate. `scripts/benchmark-pull-chunks.mjs` measures the engine beneath it: a first pull into an
observed scope on fake-indexeddb, each chunk's write and publication by the rows the scope held before it, and the
publication at 10,000 rows held against its cost at 500. A chunk costs what it brings, so the two stay close; it is a
measuring tool too.

## Offline rooms and browser replicas

The auth provider opens the browser sync engine once for this document and owns cookie cleanup. The read of `/v1/me` that
lapses the seat (a `401` outside a sign-out, while the seat holds the account the engine's replica is still bound to) clears
the cookie no live session holds any more, once a lapse: under the `windmill:auth-cookie` Web Lock, which a magic-link
verify also holds for no longer than its 10-second request, it reads the account again and logs out if still no session
holds the cookie, then marks the auth hint `{ status: 'ghost', cleared: <account> }`, so another tab or a later page sends
nothing more. Every writer of the hint, the static pages' `nav-auth.js` among them, keeps the mark on a signed-out hint and
drops it on a signed-in one, since the cookie comes back only through a sign-in. A clear that failed, because the lock did
not come within 10 seconds, the read had no answer or the logout failed, marks nothing: the seat lapses on the first read
all the same, and the next page tries again. A sign-in another tab completes meanwhile is read under the lock and kept. A
sign-in whose cookie arrives on a navigation, Google's callback, holds no lock, so one landing between that read and the
logout can still be ended. A browser without Web Locks verifies and clears without the lock. The account's copy stays, as
a lapse keeps it.
Product preparations run before networking; occupied rooms pin Add/Discard, and sign-out pins
Keep/Discard after the bounded flush. A product's `signOutNotice()` adds a line to the sign-out question, with a download
of what signing out discards from the tab, and its `forgetDevice` drops it; no product offers one. A product's
`sync.signOutBegins(engine)` runs before the engine sends what the device holds, while the account's replica still takes
a write: gym's Coach and roadmap's end their running turns there, and the journal saves what its editor holds unsaved. Its `sync.signOutForgets(engine)` names, as the sign-out is decided, the
device rows the finished sign-out takes from the account's replica (`finishSignOut`'s `forgetDeviceRows`), in the write
that finishes it, so a sign-out cancelled or failed keeps them: gym's Coach names its mark and its pictures, and roadmap's its own. A product's
`sync.seatWillChange(engine)` runs before its product's store changes seat: before a sign-in asks what the store holds, and before a sign-out
takes the first store, for every product at once, since another tab finishes the others as soon as one has left. It is awaited for at most five seconds
(`DeviceSeat.willChange`); one that throws or outlasts that is reported and the seat changes without it. Gym saves each
signed-out workout for adoption there, roadmap's Coach ends the turn its page runs, and the journal saves what its editor
holds unsaved and ends a running Talk take, saving what it heard. That editor is the tab's, not the room's
(`products/journal/editor.js`), so words the browser could not keep outlive a move to another room. A sign-in asks one question for the work of every product, in that product's words where it is one product's alone
(`sync.signInWords`, as roadmap's), or else in the shell's, consistency 7d's with *this browser*, around what each product counts: kind by kind,
each with what names it (`sync.signInWork`, gym's workouts, routines, weigh-ins, movements and settings), or by its one noun
(`sync.signedOutWork`, counted by `adoptionCount`, the journal's pages) beside its unsaved device work. It is a dialog from
744px and a page below, as flow 50 draws roadmap's: Add and Discard of equal weight and Cancel sign-in, which Escape is
too; Discard asks again before it deletes anything, in the words' `discard` (*Discard all of it?* where a product's words
carry none), and Cancel or Escape there returns to the question. Where other signed-out work joins the account whatever the
person answers, because the account holds nothing of that product or the product adds it unasked (`sync.adoptionAnswer`),
the question and its second one say so in one sentence that counts it. A cancelled sign-in signs the account out and leaves
every store as it was before that sign-in began, from any document: no store is bound before the question is answered, and
one bound before it stays bound, its session ended (engine.md §7.10). `ReplicaTransitions` keeps the order. Another tab is
asked to read the account again; what it had read before, or an answer given there meanwhile, the stores refuse, whether it
hears or not, and nothing it asked of is added or discarded. A question left unanswered is asked again by the page's next read of
the account, at open, on focus, on reconnection or within 20 seconds. Where the account cannot be read the page goes by the
seat's store: signed out where it is bound to no one, a sign-out cut short finished first (engine.md §9.1); the account it is bound to where
the last one this browser remembers is that account; and neither where it is not, since that is a sign-in its page did not
live to settle, whose account takes what is typed. The sign-in door ends every session a sign-out still owes its end before
it leaves for Google. A product may word its sign-out too (`sync.signOutWords`, for a sign-out whose work is
all its own and that no notice joins), with flow 50's Keep and quiet Discard. Account closure records a durable intent and discards that
account's device data without a second question, recovering interrupted cleanup before ordinary auth refresh: each
product's `forgetDevice` hears `closed` for it.
The device runs one sync replica for each product, each with its own store and service (`SyncReplicas`, built once in
`src/shell/replicas.js` from the `rails` each product declares, roadmap's first, which holds the seat);
the auth provider opens each and drives it through every sign-in, sign-out and account switch, and each
product reaches its own replica, never a module singleton. `platform/sync/react.js` exports `useSyncSession(product)`,
`useSyncReplica(product)`, `useSeatReplica()`, `useSyncEngine(product)`, `useSyncRecords(product, scope)`,
`useSyncNotices(product)` and `useReadState(product, scope)`; code that is not a hook takes the session or the engine as a collaborator. Records and notices
follow the replica this tab draws, so no room draws another seat's while the shell catches up. The anonymous journal uses record observations; gym's room draws from
the replica the engine holds without waiting for the account, logs a workout on it as the phones do, and signed out
is the browser's own copy. A page restored from
the back/forward cache keeps every room as it stood, and its writes wait for the engine's restore, landing only under the
seat they were made under.
Gym and journal records change only through the engine; their REST clients carry server features.
The worker stages the shell and room dependencies listed by `offline-assets.json` (`shell`), with the catalog chunks of
the one language its browser's languages resolve to (`locales`, by the app's rule), in one verified cache generation
before promoting it; a failed update retains the previous complete shell. The build enforces a 4 MiB precache budget
on the shell with its largest language. Neural search loads its worker and WASM runtime on first search use; the worker
keeps the runtime in its asset cache and the weights in `windmill-models-v1` after that use, neither in the shell.
The app's Inter faces are precached with the shell.
Outside a staged generation the worker keeps for good only content-hashed files under `/assets/` and fonts: any other
script or style (`/appearance.js`, `/chrome.css`) is asked of the network each time and answers from its last copy only
with no connection.
API responses bypass the worker: its fetch handler declines them, and where the browser takes service
worker routes the worker routes `/v1/` to the network at install, so a beacon or keepalive request a page sends
as it hides never waits on the handler. Bounded network navigation falls back to the cached shell.
Server features name their connection requirement in the offline state.

Product session contributions are static `routes.session = { Provider, Notice, invalidateAccount, modules }` entries;
`modules` names the source files the session may load on every page, whose copy the boot preloads: the boot reads the
registry in Node.
`ProductSessions` mounts them above keyed routes, with Auth's read-only `DocumentDataScope`. The stores of the products
that contribute a session say whose its data is, and no other product's store holds it back. A scope is pending
until a usable engine holder resolves, ready for that owner, or changing while committed cleanup is fenced.
Replacement and committed cleanup advance the epoch before invalidating product memory and publishing account
changes; each invalidator is isolated. Lapse and same-owner recovery retain the epoch. Completion requires the
current transition ticket and matching usable holder. `PageFrame` places actual header, session notices and
contained content in normal flow; landing headers keep their responsive height. Headerless routes and fallbacks
use the same top notice slot. Product session data never enters shell layout or navigation state. A session may offer
the `/app` account menu one row, `{ label, count, onSelect }`, through `useAccountRowOffer` while it has something to
say; the Shell reads the rows with `useOfferedAccountRows` and the seat shows a member each as its label and count.
