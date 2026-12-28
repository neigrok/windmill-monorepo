# System architecture — what travels to the next product

This doc separates **the family** from **the product**, so a sibling starts from a foundation
instead of a fork.

> **The test for every rule below:** if two products break it differently, do they still look
> like the same company? If yes, it belongs to the product. If no, it belongs to the family.

## 1. Four layers

| Layer | What's in it | Travels? |
|---|---|---|
| **L1 · Foundation** | the neutral ramp · surfaces, borders, text roles · type (one face: Inter on web, the system face on iOS and Android; tabular figures; a system mono for code and keys) · spacing 4→128 · radii: pill, frame 16, surface 12, mark 6 · warm shadows · motion easings, durations, ceilings · voice & casing | **verbatim, except the ramp: each product owns its ground** (§4a). |
| **L2 · Kit** | Button · IconButton · Badge · Tag · Avatar · Card · Input · Select · Checkbox · Radio · Switch · Tooltip · Dialog · Toast · Tabs · ProgressBar, and their interaction laws | **verbatim, extendable.** New components are authored to the same laws (§3). |
| **L3 · Patterns** | one docked home per concern · sheet / panel / dock by breakpoint · toast-with-one-action · two-tier undo · the mobile priority ladder · empty-loading-offline grammar · auth (one door, magic link) · transactional email shell · the share-artifact family · pricing conduct | **as shapes.** The structure travels; the content is re-written per product. |
| **L4 · Product vocabulary** | the bubble skill tree, SkillNode / SkillConnector, kind × tier, the crown and halo, TreePortrait, quests, AI assistance, fork & lineage, bark & leaf tokens, the plant/grow/unlock verbs | **never.** A sibling authors its own L4 and inherits L1–L3 whole. |

**The commonest mistake is smuggling L4 into L2.** `SkillNode` looks like a component and is
really a product metaphor; `--kind-*` and `--color-bark/leaf` look like tokens and are really
roadmap's nouns. A sibling that has no categories must not ship `--kind-*`.

## 2. The colour contract

**Keep, always:** every surface / border / text token that reads through the neutral ramp, the
shadow tints, and the semantic bindings:

```
olive = success   gold = warning   brick = danger   sky = info
```

**Choose, once per product:** the brand hue — `--color-brand`, its hover/active,
`--color-brand-soft`, and the two link tokens. Six declarations, scoped as
`[data-brand="<name>"]` in `tokens/palettes.css` (the scope mirrors `[data-theme="dark"]`, and
the two compose). And its **ground**, per skin, to §4a.

**The brand hue may never double as a semantic hue.** An olive-branded product makes its
primary button indistinguishable from its success state. The brand comes from a non-semantic
hue (terracotta, plum) or from one new hue authored to the recipe in §4.

**Terracotta's day brand is its 600** (`#9D5330`, white on it 5.65:1): white on `terracotta-500`
measures **3.92:1**, under the gate below, so the 500 is the Terracotta kind and never a button. A
*new* hue must clear 4.5 or darken its 500 until it does (plum measures 5.87, iris 6.29). By day
`--color-danger` is a redder brick, `#A62B2B`, as on iOS: brick-500 stands ΔE2000 4.7 from the
brand. Where brand text sits on a light surface, use the **600** step — that is what the 600 is for.

**Never:** a vivid or "chemical" hue · a gradient as a background · a second brand hue in one
product · re-hued semantics.

## 3. Interaction laws (L2's real content)

- **Hover shifts the surface** (`--surface-hover` or the brand-soft tint) — never an opacity
  fade on a solid fill.
- **Press compresses to 0.97** — soft, never a bounce.
- **Borders are 1–1.5px warm neutral.** Never pure black, never a coloured left-border accent
  on a card.
- **Focus is the brand ring, and keyboard-only** (`:focus-visible`). Every control is operable
  from a keyboard.
- **Blur/translucency exists only on the modal overlay.**
- **One infinite loop per screen, at most** (`motion-language.md`'s calm ceiling); everything
  else resolves.
- **No spinners.** Waits are skeletons at the real height, or nothing at all below 400ms.
- **Sentence case everywhere · no emoji · second person · one idea per sentence.**

**Native idiom.** Where the platform has a control, the platform's control wins; where it does not,
Windmill's own vocabulary wins, identically on every surface. A tab bar, navigation stack, list,
switch, segmented control, sheet, snackbar, date field, share sheet, progress indicator and
confirmation dialog are the platform's — and so is what leaving one means: a tap outside a sheet
dismisses it and commits nothing. A weight numeral, a plate ladder, a set row, a proposal diff, a
read receipt and a routine card are ours, and look the same everywhere. Surfaces diverge only where
the device's capability differs; divergence in vocabulary, palette values, motion physics or
refusal codes is a defect.

**Gestures.** Five laws:

1. **Every action has an accessible alternative.** A swipe action is in the Actions rotor on iOS; an
   Android swipe row declares a custom accessibility action unless a real control offers the same
   act; a long-press menu has equivalent accessible actions.
2. **A destructive gesture follows its surface and resource.** Phone weigh-in deletion is held
   for nine seconds with Undo (on Android, the system's accessibility timeout and never less than
   nine seconds, 05.17); the other phone rows commit immediately where their approved flow
   specifies it. Workout discard and conversation deletion ask once. On iOS the affordance is the
   native trash circle; a full swipe never deletes. On Android it is the Material swipe-to-dismiss
   row: an error-red ground with a trash icon, dismissed on release past the threshold. Dismissing
   a held weight row starts its Undo window; it does not mean the delete has been sent. On the web
   a delete is held for nine seconds with Undo before it is sent. Turning a proposal down is never
   a swipe.
3. **One gesture has one owner.** System Back owns the leading edge and a sheet owns its dismissal;
   a product gesture starts outside the system edge and never competes with a second scroller.
4. **Removing a control never loses delivery state.** A failure stays recoverable after its row is
   gone.
5. **Feedback is restrained and native.** None on scrolling, and never two for one act.

**A window decides which rows are drawn; it never decides what state a screen is in.** Limits,
first-run states, write positions and verdicts read stored data, a held delete included.

## 4. Authoring a new hue

Only when the product's brand can't come from the existing set.

```
STEPS   50 · 100 · 200 · 400 · 500 · 600 · 700   (500 = base, 200 = soft fill,
        600 = ink on its own 50, 700 = pressed)
CHROMA  muted toward earth — sit it beside terracotta and olive; if it looks
        brighter than both, it is wrong
HUE     ≥40° from every existing accent, and clear of sky (200°) and brick (15°)
        so it can never be read as "info" or "danger"
PROOF   600 on its own 50 ≥ 4.5:1 (the hue as text on a light surface)
        white on 500 ≥ 4.5:1 — CTA labels here are 12–14px bold, which WCAG
        still counts as body text, so 3:1 is not enough
        dark brand = the ramp's 400 step, chosen as the room's light: terracotta
        400 #D08A5E (6.50:1) · lamp 400 #E0B972 (9.87:1) · verdigris 400 #5FCDB4
        (9.46:1), each against --text-on-accent (#1B1408); the lighter 200/300
        steps are hover, not brand; gym's light brand is the same hue's deep
        600 #137A6C (white 5.21:1), its text the 700 #106B5F
```

## 4a. Grounds — each product names a place

Each product owns its ground, in both skins. Name the place before the hue.

- **Roadmap · Tuscany at midday, the same hills after dark** — the family cream with terracotta,
  brick, plum, gold, sky and olive on it; by night a neutral near-black (`#0B0B0C` canvas,
  `#171719` cards) with terracotta-400 as the light. The palette the whole system was derived
  from, and the night that clay shares.
- **Journal · paper in north light, ink-black with one lamp** — by night a cool ink-black
  (`#0B0E16` canvas, `#161921` cards) with one warm lamp on it.
- **Gym · pietra in the sun, verdigris-grey stone with a signal at night** — by night a
  verdigris-grey stone (`#0B1111` canvas, `#161C1D` cards) with the cool verdigris `#5FCDB4` on
  it — 9.87:1 on the canvas, `#1B1408` ink 9.46:1 on it.

Three grounds by night — roadmap and clay neutral, journal cool, gym cool in its own hue. A tinted
ground carries either a light of the opposite temperature (journal's cool ink-black under a warm lamp)
or its own hue lit (gym's verdigris-grey stone under verdigris); a neutral ground takes either, and
roadmap's takes warm terracotta.

```
TEMPERATURE   a tinted ground carries a light of the opposite temperature, or is
              its own light's hue greyed down to stone (gym's night); a neutral
              ground carries either. NEVER a tinted ground and a SECOND hue
              agreeing with it.
PLACE         name the place before the hue. A ground with no place behind it has
              no way to be judged and no way to be defended.
SHADOW        the ground is not only the canvas. Put the hue where the light would
              actually leave it: paper in north light is a near-white sheet with
              cool shadows, mids and ink — the sheet itself is not tinted.
BOTH SKINS    a room is one room at any hour. The same place, lit differently —
              not a warm day bolted onto a cool night.
WHOLE         the entire ramp, in luminance order — every surface / border / text
              role reads through var(--neutral-*), so they move together. Plus the
              two surfaces colors.css states as literals, --surface-sunken and
              --surface-overlay, and the ground's own --text-tertiary (below).
NEVER         the semantics. olive = success, gold = warning, brick = danger,
              sky = info, in every room, on every ground.
GATES         §4's contrast gates hold on the new ground: primary text ≥ 12:1,
              tertiary ≥ 4.5:1, brand-as-fill ≥ 4.5:1 against its own on-accent
              ink, brand-as-TEXT ≥ 4.5:1 on the ground (use the 600 step, §2).
              Measured from pixels, not assumed.
DEFAULT       clay keeps the family cream and the family night (roadmap's neutral
              near-black), and is what every
              surface belonging to no product stands on: the brand root, marketing,
              every specimen. It never moves when a product's room does.
```

A room that needs to look different gets a ground. A room that doesn't gets nothing — there is
no half-measure, no brand tint mixed into the shared ramp.

The family is therefore type, spacing, radii, shadows, motion, voice, the semantic bindings,
and this section's rules — not the warm ramp.

### The tertiary ink, ground by ground

`--text-tertiary` reads no ramp step. Each ground states its own faint ink: the ramp's 500 where
that step clears 4.5:1 for small text on the ground's canvas, card and raised surface, and where it
fell short, that step lifted along its own hue by the smallest step that clears all three.

| ground | `--text-tertiary` | canvas · card · raised |
|---|---|---|
| family cream (`:root`: clay, roadmap by day) | `#77684E` | 4.98 · 5.42 · 4.52 |
| family night (clay, roadmap) | `#8B8984` | 5.63 · 5.12 · 4.54 |
| journal by day | `#5E6979` | 5.19 · 5.57 · 4.62 |
| journal's night | `#898A8C` | 5.58 · 5.09 · 4.55 |
| gym by day (pietra) | `#625C58` | 5.35 · 6.10 · 4.74 |
| gym's night | `#8A8F89` | 5.78 · 5.23 · 4.66 |

Journal's canvas re-points it by day to its warm ink `#74654F` (5.27 · 5.65 · 4.69). The ramp's
500 steps keep their values for the faint marks that are not text. A new ground states its tertiary
the same way: 4.5 is the gate, measured on the real pixels.

## 5. Starting a sibling — the order that works

1. **Name the brand** and add a `[data-brand="…"]` block to `tokens/palettes.css` (six
   declarations, plus a ground block per skin). Set `data-brand` on `<html>`.
2. **Write the product's nouns and verbs** before any screen — roadmap's are plant / grow /
   unlock / step / tree. This is L4 and it drives every string.
3. **Inherit L1–L3 without editing them.** If a pattern doesn't fit, that's a finding for this
   doc, not a local override.
4. **Build the one screen the product is about** — the equivalent of the tree canvas — and only
   then the chrome around it.
5. **Mobile from the priority ladder:** list the jobs by how often they happen on a phone, decide
   which surface is primary, *then* lay out.
6. **Empty, loading and offline states before the happy path is polished.**
7. **One verb per page.** If a screen has two primary actions, one of them is a different
   screen.
8. **Voice pass:** read every string aloud; cut it to one idea; check no default is being sold
   back to the user.
9. **Register what's new** — a sibling's L4 goes in its own Figma file and its own code, and its
   standing principles in `brand-foundations.md`, never inside another product's.
10. **Report back what didn't fit.** Two products disagreeing about the same pattern is the
    signal to promote or split it here.

## 6. What roadmap owns (the worked example)

| Inherited (L1–L3) | Roadmap's own (L4) |
|---|---|
| Neutrals, type, spacing, radii, shadows, motion, voice | The skill-tree metaphor and its layout contract |
| The whole component kit | SkillNode · SkillConnector · KindLegend · Checklist |
| Sheet/panel/dock, toasts, undo, empty & loading states | Kinds as user vocabulary; kind × tier decoupling |
| Auth, email shell, pricing conduct | The share family (portrait · video · diff poster) |
| The mobile priority ladder and gesture registry | AI assistance, quests, forking, the crown and the halo |

A sibling should be able to read the left column and build; the right column is a case study,
not a requirement.
