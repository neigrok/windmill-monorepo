# Brand foundations

The brand-level canon: the direction, the honesty rules, the visual foundations, iconography, the
standing policies on fonts and the logo, and the principles each product keeps. How Windmill speaks,
from the idea to what may be claimed, is the [communication guide](communication.md).
Visual foundations live on the Foundations page of the Windmill · Design System Figma file; the
shipped token values are `web/src/styles/tokens/`. Product behaviour is the code's, and product
drawings are the Figma files'.

## Direction
- Minimalistic, animation-rich
- Light, airy base with a warm Tuscan earth palette (terracotta / olive / gold)
- Organic vine/branch metaphor
- One clear, friendly typeface
- Soft, glowy motion (pulses, fades) rather than mechanical or bouncy
- Simple line icons (Lucide)

## Honesty

These hold on every surface and in every product. When one of them trades against revenue, the rule
wins.

### Accounts and sign-in

- **Login is never forced.** Signed out and signed in are both first-class states, and every screen
  is designed in both. An account adopts what is already on the device; it is never a gate in front
  of making it.
- **Everything done by hand works signed out** — writing, logging sets, building routines, planting
  steps, editing and every read. Nothing is disabled, dimmed or countdown-limited. Inside the product,
  Windmill One is never shown signed out, with one exception: the journal's Talk button is shown and
  opens the sign-in door. A public page names Windmill One as a plain sentence that says it is
  sold in the Windmill iPhone app, with no badge and no button; only the pricing page gives its price.
- **The only unprompted mentions of signing in** are the quiet Sign in where a person starts (iOS
  Where to start?, the web's seat menu), the Keep offer after the first real thing, and You. An
  account verb the person starts — Share, Connect, Talk, a Coach question past the allowance —
  opens the same door and resumes the action after sign-in.
- **Never prompt** on launch, on a timer, after N edits, on exit intent, as a banner, as "save your
  work" or in urgency colours. Nothing counts declines.
- **Signing in keeps** what is on the device unless the person, asked, discards it.
- **The worst case of auth is the normal signed-out state.** No walls, no nudges, no performed
  security: safety is stated as specifics, and every failure ends in a next step.
- **For an owner, honesty is persistence.** A lapsed sign-in never takes work off the device:
  editing continues, saves go local, and the product says so (*Signed out — saved on this device*).
  Read-only is the remedy only for something that was never theirs, and then the edits already made
  are kept and offered a way forward (Fork).
- **Never say** *Warning*, *Log in to continue*, *Your changes could not be saved*, *Unsaved changes
  will be lost* or *You don't have permission*, and never answer a lost capability with a modal, red
  or a countdown. Brick stays reserved for deletion.

### Publishing

Making something public is its own explicit decision. Opening Share never changes visibility: the
owner publishes only after reading what it means — *Anyone can view and fork it, and it can appear
in the public gallery* — and success is announced only after the server confirms it. The disclosure
says **can appear**, never a promise of placement.

### Numbers and money

- **Never a number we don't have.** Counts come from real records. A meter, a digest line or a
  streak is drawn only when the data behind it is real. A failed read is unavailable, with Retry —
  never Free, never zero.
- **No urgency.** No countdown styling, no urgency colour, no *only 1 left*, AI allowance included.
  Never invent a countdown or offer an upgrade that cannot be bought.
- **The products stay useful without paid AI.** Hosted AI spends the individual's USD allowance;
  writing, editing, reading, on-device search and logging by hand never do. Existing work — a
  complete Echo passage — is never cropped or withheld to pressure an upgrade.

### Landings

1. A page that states a product's status states its true current one, in a plain sentence. No
   landing carries a status badge.
2. Landings carry no price numbers; `web/public/pricing.html` does. The paid layer is new power,
   never a re-sold default: absent rather than locked, no blurred previews, no counters of what you
   are missing, no "upgrade to unlock".
3. Attribution stays wherever content is adapted — the roadmap.sh CC BY-SA line.
4. Trust lines state true costs. "No account needed" appears only where it is true.
5. Composed specimens are labelled as such; nothing fictional reads as a usage claim, and composed
   writing stays mundane rather than confession-shaped.
6. Brick never appears on a landing; gold is flourish, never a state.
7. Brand-scope copy counts only open rooms as fact.

**The moat rule.** A product's picture on a public page is built from the product's real vocabulary
— never a screenshot, stock or an invented illustration. On a page in the Instrument look (the front page and
the three product landings) each picture is a composition of the product's own components, tokens and
type, labelled as composed. It rests still and moves only with motion its own room makes: under the
pointer, and once as it comes into view on a phone
([Motion language §8](guidelines/motion-language.md#8-pictures-on-public-pages)).

**The one exception: the land.** The front page's first screen is an invented illustration (owner, 2026-12-27: "front page -
yes A"): flat fields outlined in lead under the heading, one field per room and each field the link to that room's page,
drawn in [F.1, F.4, F.5 and F.6](https://www.figma.com/design/uWLMdVmzTcobOh8hbeem81?node-id=542-2508) and built in
`web/src/shell/marketing/FrontLand.jsx`. It is vector on tokens, so night is the same fields under a veil. The exception
holds for that screen alone: the page below it, the room pages and every other public page keep the moat rule.

## Visual foundations

- **Colors**: warm Tuscan cream/sand canvas (`--neutral-50`, `#F9F5EB`) — never cold gray.
  Natural earth hues carry all brand/interactive meaning: **terracotta** (primary — CTAs),
  **olive** (available/success/growth), **gold** (ochre — warnings, small flourishes; a
  *kind*, never a state). Brick red is reserved for danger; a muted Tuscan-sky blue exists
  for info only. Nothing vivid or "chemical" — every hue is muted toward earth.
- **Theming (light + dark)**: light is the default. A full dark theme ships as a token layer
  scoped to `[data-theme="dark"]` — set it on `<html>` for the whole app, or on any element
  to darken just that subtree. Because every surface, border, text and glow token is
  redefined under that scope, all components adapt with no per-component work. Dark is a neutral
  near-black night (`#0B0B0C` canvas, `#171719` cards): slightly-elevated cards, warm off-white
  text, terracotta-400 as the brand step, and intensified glows. Each product room lights its own
  night under the same rules — journal a cool ink-black, gym a verdigris-grey stone.
- **Type**: one typeface. Every surface sets all its text in one face: **Inter** on web, the
  system face on iOS (SF) and Android (Roboto). Weight and size carry hierarchy, never a second
  family. On web the shared parts set their words at 400 and 500 — Button, Tag and a Toast's action
  at 500; Tabs, SegmentedControl and a Toast's sentence at 400 — so no page is anchored by heavy
  labels. The app's bar follows: the current room at 500, told by its ink, the other rooms at 400,
  and an Avatar's initial at 500; its account menu sets the person's name and the Appearance label
  at 500 and its rows at 400. The public pages' headers and footers set theirs at 400 and 500 too,
  the wordmark aside (Logo). Gym web sets every word in one ramp of nine roles at 400 and 500,
  where ink, not weight, separates primary from secondary (Gym Figma type ramp, `--gym-type-*` in
  `web/src/products/gym/gymTokens.css`). A product room's page title is 500 at 32px on a 40px line,
  −0.022em, 28px on a 36px line under 744px (Gym Figma style `Gym/Web/Title`). Gym's numerals are tabular figures
  (OpenType `tnum`), so a column of loads lines up, and a count readout ("6/17 done") anywhere is
  tabular too. Two exceptions on every surface: code and API keys are set in the system monospace,
  and **Caveat** is the ink-notes hand, used only for Journal's ink notes (the first-run notes under
  Product principles) and bundled in the iOS app under the SIL Open Font License.
  The public front page wears the Instrument look (`web/src/styles/tokens/looks.css`): one ground,
  hairlines in place of shadows and card outlines, and a room's hue only inside its own picture and its field of the
  front page's land (Landings).
- **Spacing**: 4px base unit, scale runs 4→128px (`--space-1`…`--space-32`). Generous padding
  throughout — nothing feels cramped.
- **Backgrounds**: flat color, no photography, no gradients as backgrounds. The one gradient
  in the system is a two-stop terracotta→gold fill used only on a progress bar — a deliberate
  small flourish, not a motif.
- **Animation**: soft and glowy, never mechanical or bouncy. The full beat vocabulary,
  composition grammar, and calm ceiling are specified in `guidelines/motion-language.md` —
  treat that as canon for any animated moment.
  - Standard UI transitions: `--ease-standard` (150–280ms) for hover/press color changes.
  - Entrances: `--ease-soft` (expo-out), fade+rise (`wm-fade-in-up`) for panels, toasts,
    dropdowns.
  - `wm-pulse-node` is a colour-agnostic 2.4s breathing box-shadow loop that reads its glow
    from `--nd-glow`; `wm-ember` is the lower-amplitude sibling on the same clock, frozen at
    mid-breath under reduced motion. The calm ceiling — exactly one infinite loop on screen —
    is a motion-doc rule, and where those loops are spent is the consuming product's call.
  - No infinite decorative loops outside a product's own canvas. A product picture on a public page
    runs its room's one loop only while the pointer is on it.
- **Hover states**: backgrounds shift to a slightly darker neutral (`--surface-hover`) or the
  brand-soft tint for selected/active items — never pure opacity fades on solid fills.
- **Press states**: primary buttons scale to 0.97 (soft compress, not a bounce).
- **Borders**: 1–1.5px, always `--border-subtle`/`--border-default` (warm neutral), never
  pure black.
- **Shadows**: soft, warm-tinted, low-opacity (`rgba(33,27,19,…)`), 4 levels from `xs` to
  `lg`. A separate glow-shadow system (`--glow-olive`, `--glow-gold`, `--glow-terracotta`,
  `--glow-ember`) exists for products that light things up.
- **Corner radii**: four steps, one role each (`web/src/styles/tokens/radius.css`).
  - `pill` (999px): every control a person presses or toggles — buttons of every variant and
    size, icon buttons, chips, tags, segmented controls and their thumbs, switches, search fields.
  - `frame` (16px): a top-level card, panel, column, sheet, dialog, page frame or picture frame.
    On iOS a frame is 22 pt continuous.
  - `surface` (12px): what sits inside a frame or floats — inner cards, text fields, menus,
    popovers, dropdowns, toasts, chat bubbles, images.
  - `mark` (6px): small marks — menu items, list-row highlights, tooltips, keyboard keys, inline
    highlights, checkboxes.
  - A shape nested inside another, closer to its edge than the outer radius, takes the outer
    radius minus the gap, never more: a surface sits 4px inside a frame, a mark 6px inside a
    menu. Any other gap is written as the role less it (`calc(var(--radius-surface) - 7px)`). The
    rule caps rectangles only: a pill control stays a pill wherever it sits.
  - Geometry-led shapes follow their own shape: dots, avatars, progress bars, grabbers, skeleton
    lines, the roadmap's nodes and circles. A focus ring follows its element's corners; a text
    link or text button, which draws none, rings as a `mark`. Emails, which cannot read custom
    properties, write the scale's pixel values.
- **Cards**: a top-level card is a `frame`: white surface, 1px subtle border, soft shadow;
  `hoverable` cards lift 2px and deepen their shadow on hover — no colored left-border accent.
- **Transparency/blur**: used only for the modal overlay (`--surface-overlay`, a translucent
  warm black) — no frosted-glass/backdrop-blur elsewhere.
- **Imagery**: the approved windmill logo carries the brand illustration; no photography exists
  for this brand.
- **The skill-tree metaphor** — node geometry, kind × tier colouring, connector behaviour and
  the layout contract — is the roadmap's, and lives in `roadmap/`. The palette it
  draws from (`--kind-*`, `--connector-*`, `--color-bark`, `--color-leaf`) stays here,
  because a sibling product re-points those hues rather than redefining them.

## Iconography

- **System**: [Lucide](https://lucide.dev) — simple, consistent 2px-stroke line icons, from the
  `lucide-react` package.
- **Usage**: the `Icon` wrapper (`web/src/design-system/Icon.jsx`). Components never bundle icons
  directly — `Button`/`IconButton` accept an `icon` prop so any icon source works.
- **Unicode glyphs**: used minimally for tiny UI chrome only (the `×` close glyph on
  Tag/Toast, the `▾` caret on Select) — not as illustrative icons.
- **Brand mark**: use the approved SVG logo described below; it is separate from UI iconography.

## Fonts

**Inter** is web's one face. It is self-hosted from `@fontsource-variable/inter` (the latin and
latin-ext subsets), declared once in `web/src/styles/tokens/fonts.css` and named there by
`--font-text`; the static pages in `web/public/` read the same file as `/fonts.css`, and the service
worker precaches the faces with the app's shell. `--font-code` (`ui-monospace, 'SF Mono', Menlo,
monospace`) sets code and keys alone. Gym's skin (`.gym-skin` in `web/src/products/gym/gymTokens.css`)
turns every numeral under it tabular. Emails cannot self-host a face and name
`Inter, system-ui, -apple-system, 'Segoe UI', Roboto, sans-serif`.

## Logo

The approved logo is [Windmill, node 9:129](https://www.figma.com/design/v21I1eIsWkyIaN7byJ8GdV/Windmill?node-id=9-129):
a four-colour windmill, cream house, olive hill and a terracotta "Windmill" wordmark, outlined in the
artwork. Child node `9:108` is the standalone mark.

| Asset | Role |
|---|---|
| `web/public/brand-logo.svg` | Stacked lockup, wordmark outlined; native bounds 512 × 620. |
| `web/public/brand-mark.svg` | Compact mark, viewBox tightened around the artwork. |
| `web/public/brand-mark-night.svg` | [Night mark](https://www.figma.com/design/uWLMdVmzTcobOh8hbeem81?node-id=267-3491) for night grounds: the compact mark with the hub `#211B13` → `#E8D9C5` and the door `#4D2E12` → `#8A5A34`; every other shape and colour is the same. |
| `web/public/favicon.svg`, `favicon-32.png`, `favicon.ico` | Browser identity derived from the mark. |
| `web/public/icon-192.png`, `icon-512.png`, `apple-touch-icon.png` | Install icons derived from the mark on a cream ground. |
| `apps/android/app/src/main/res/drawable/ic_launcher_foreground.xml` | Adaptive-icon foreground keeping the mark's seven paths, colours and circular hub. |
| `apps/android/app/src/main/res/values/colors.xml` | Launcher background `ic_launcher_background = #F9F5EB`. |

- Use the exact Figma-exported vectors; preserve their shapes, colours and aspect ratio. Never
  redraw, recolour or animate the sails independently. The night mark is the one approved variant;
  there is no monochrome one.
- `web/src/design-system/Brand.jsx` owns the shared web renderers: `BrandMark` (decorative mark),
  `BrandWordmark` (mark with readable brand text, for navigation) and `BrandLogo` (the stacked
  lockup, for standalone branding). Give each image explicit width and height; the full export
  keeps Figma's whitespace, so size the visible artwork deliberately.
- On the public pages, the header and footer set the word "Windmill" in the page's type (Inter 600)
  beside the approved mark, in the Instrument look and the family look alike; the Instrument look
  draws the night mark on a night ground. The front page and the product landings fall back to the
  day mark if the night mark fails to load
  (`web/src/shell/marketing/SiteChrome.jsx`). Elsewhere the assets above apply, the stacked lockup
  with its outlined wordmark included.
- Outside the night mark, keep the artwork's own colours on light and dark surfaces; the logo has no
  background of its own.
- Derive every raster icon from the compact SVG so geometry cannot drift between sizes.
- Email keeps a real-text wordmark so the header reads with images blocked.
- Android's adaptive icon is a 108 × 108dp vector foreground over a full-bleed cream background, one
  group at uniform scale `0.142` and translation `(23.044, 10.974)`, keeping the windmill and hill
  inside the centred 66dp safe circle. It supplies no monochrome layer; system themed icons may
  still recolour it. Launcher masks, small sizes and appearance variants need on-device review:
  tracking `windmill-native-logo` in tree `t_9362d9bc883e0a1e`.


## Product principles

What each product keeps whatever its screens become. Behaviour is the code's; these are the lines
a change must not cross.

### Home

Home is today: the date, and one row per room with the one thing to do there. Each room answers for its own row: Roadmap
names the first step in Up next on the roadmap that changed last, Journal today's page, begun or not, and Gym the workout
running, or the routine trained longest ago. A press goes straight to the thing named. A row says only what the device
knows: while its room is still being read it holds its place, and one that could not be read never blocks the others. The
words of a journal page never show here.

### Roadmap

- **Colour and state are decoupled.** A node's hue comes from its kind — one of six palette hues
  (terracotta, olive, gold, brick, sky, plum). Progress is carried by treatment across three tiers:
  locked (dimmed), available, and complete (bright, with a halo that breathes only on the crowned
  root). The tier never re-hues a node.
- **Tokens are inherited, never forked.** Tokens and the product-neutral kit live in
  `web/src/styles/tokens/` and `web/src/design-system/`; change a token at its source, never in a
  product copy.

### Journal

The rules it does not break:

1. **Free-form or nothing.** No mandatory fields, no forced prompts. Any scaffolding is skippable in
   one gesture and never re-asks.
2. **Private, structurally.** No share control exists — not disabled, absent — and no share entity
   exists in the data model. Windmill keeps no audio of Talk, the service that writes it down keeps it
   for 30 days, and the privacy policy says so; the product does not, and Talk carries no sentence about
   the audio wherever it is offered.
3. **No scoring.** No streaks, no percentage, no "you missed 3 days". A day not written is never
   coloured as failure. The product may *state* a pattern; it may not *grade* it.
4. **Observations must be true and countable.** Anything said back comes from the person's own words
   with the count visible. No interpretation, no advice.
5. **Power lives in the margins.** Trends, echoes, the week and voice history sit beside the canvas
   or one tap away — never between the person and the cursor.
6. **One nudge, at most.**
7. **The cursor never waits for motion.** Nothing animates before you can type.

What Journal is not: not a note-taking app (no folders, documents, wiki links or titles); not a
habit tracker (no goals, no chains); not a therapist (it never interprets, advises or reassures);
not social (no sharing, no export-to-post, no gallery); and **not a feeder for the tree** —
reflections do not become steps, and no agent reads the pages to plan a roadmap.

**Mood and energy.** No room draws them and none asks for them (owner: the iPhone on 2026-11-08, the web on
2026-12-27). A page that was answered keeps its values, integers 0–10 or null, through every write either client makes, and
the export gives them back as they are stored: **0 is a real answer**, and an unset value prints nothing. The months, the
week and the year say one thing of a day, whether it was written, in one lamp colour. The page has no lamp of its own: the
lamp's colour is ink there, for dates, links and the caret, and the light of the microphone while Talk runs.

**Echoes on the web.** An echo is a note beside its page, at the page's date line, and scrolls with it: the older passage and
its day, in the lamp's ink. The margin it stands in is reserved wherever the window has the width, so no echo moves the
writing. At rest a note takes one line more than its page and counts what it leaves out; a pointer or the keyboard opens it,
with Useful and Not useful. A narrow window keeps the count on the date line, and a press opens the passages under the page.
Nothing says that a page has no echo.

**The first run.** Journal opens on a live page with hand-drawn ink notes over the real canvas, once
per install, only on a first open with no pages. The notes never block writing — the first keystroke
or tap lifts them, and nothing brings them back — and they point only at what is on that screen and
works. There is no overlay, no coach marks, no tour. A person arriving with written pages sees no
re-onboarding. The first run's only job is to get one page written and be worth reopening.

### Gym

- **The model proposes, the human applies.** A change to an existing routine is a proposal the lifter
  applies; no tool applies one, at any grant level. Coach creates a routine only when the lifter asks,
  with a truthful creation receipt, and appends to Notes what the lifter states.
- **Coach never** logs, fixes or deletes a set, finishes or discards a workout, or writes a
  bodyweight, at any grant level: a weigh-in is a fact only the lifter observed. Bodyweight is
  read-only to Coach.
- **Coach waits to be asked.** Beyond its first-open greeting it never speaks first: no check-in, no
  unread badge, count or notification. On iOS it answers during a workout from a sheet over it,
  and the routine changes it proposes there apply next time; Android and web refuse it mid-workout. No grades, no streaks; factual progress stays
  apart from supportive conversation.
- **A set note is a record; a note is directive.** Lifter-typed set notes are data, never
  instruction. Notes are written for Coach, and Coach follows them.
- **The read receipt says only what its words name**, under four rules: counts are by identity, so one
  workout read twice is one workout; a summary claims only what it named; a refused read counts
  nothing; and *Read nothing from your log*, never *read 0 sets*, stands only where Coach asked for no
  read. On iOS and the web that answer must also have made or proposed something: words alone have no
  receipt, and neither has an answer whose only reads those words do not name, such as Notes and the
  program. Android names such reads by their catalog phrases, and every answer there has a receipt.
- **A limit is said once**, with the server's accurate reason and the recovery that exists; the draft
  is kept, and there is no countdown.
- **Progress refuses every number it lacks.** No line across a gap, no moving average, fitted trend,
  projection, goal line, percent change, arrow, green or red. Bodyweight draws no goal line,
  projection, BMI or body-fat estimate, and congratulates or alarms on no direction. The e1RM and
  new-best rules are the shared vectors (`packages/api-contract/gym/domain/training-reads.json`,
  `GymEstimate` and `ProgressRecords`).
- **The phone owns the open workout.** The web never finishes a live session; one workout is open
  per account.
- **Vocabulary.** Never *tracker*, *fitness*, XP, levels, badges or streaks. *Coach* names the room
  and nothing else; the link handed to a human coach is *Share this workout*. Its public name is in
  the [communication guide](communication.md#names).

---

### Components
Avatar, Badge, Button, Card, Checkbox, Dialog, IconButton, Input, Radio, Select, Switch,
Tabs, Tag, Toast, Tooltip.

The Windmill-specific families — **SkillNode**, **SkillConnector**, **Checklist**,
**KindLegend**, **ProgressBar** — live with the roadmap product
(`web/src/products/roadmap/graph/tree/`): they are the roadmap's vocabulary, not the brand's. If
journal or gym needs a generic progress bar, author one here rather than reaching across.
