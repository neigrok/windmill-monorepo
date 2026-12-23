# Journal domain corpus

These shared expectations are written from [domain-kit Appendix C](../../../../docs/foundation/domain-kit.md#appendix-c-example-the-journal-page)
and [engine A.3](../../../../docs/foundation/engine.md#a3-journal), with the kit's §3–§4 and §8 defining
validation and gesture forms, and a page's source from [Journal Talk §5.3](../../../../docs/foundation/journal-talk.md#53-words).
The specification is the oracle. An implementation disagreement changes
the implementation, never an expectation to accommodate a surface. Every surface carrying journal
must claim every file. Swift and web runners fail on an unclaimed file. Web also replays every
value/action scene with its records reversed.

## Files

| File | Cases |
|---|---|
| `rules.json` | One complete rule book: two entity facts and 18 rules |
| `values.json` | 180 cases: bound specs, both command checks, state, content stamps and clocks, pending edits, contribution reconciliation, the page an editor takes, draft adoption, the page a draft was typed over and Talk's mark |
| `page-actions.json` | 94 cases: bound and anonymous saves, days not yet read, drafts kept, words over a page's ratings and source, pages deleted, retirements, supersession, retained edits, confirmation proofs and reconciliation |
| `echo-quotes.json` | 17 cases: NFC-equivalent quotations, original-body UTF-16 anchors, occurrence selection and real edits |

`rules.json` is the gym corpus's `{entities,rules}` object. The other files are arrays of
`{name,input,expect}` with unique names, compared by JCS equality. The common
[kit forms](../../domain-kit/README.md) define specs, violations, engine rows and gestures. The
registry is `../../sync/journal.registry.json`; no implementation supplies expected values.

## Values and checks

A complete document is `{body,mood,energy,source}`. Both nullable scale members are required;
zero is an answer and null clears it. Body bytes remain verbatim, including whitespace and
canonically equivalent Unicode spellings. The 131072-byte boundary cases contain literal input
and expected text, not an implementation-generated digest or abbreviated body.

| Input | Expect |
|---|---|
| `{spec,value}` | `{value}` or `{violation}`, using the kit's spec forms |
| `{op:"command",command:"SavePage"\|"ClaimPage",args}` | `{args}` after the command and its bound string specs validate; `{violation}` or `{error:true}` on failure |
| `{entity:"journalState",id:"journalState",fields,now,offsetSeconds}` | `{fields}` with all four defaults, or `{violation}` |
| `{op:"ContentClock.valid",stamp}` | `{valid}` |
| `{op:"ContentClock.advance",clock,observed,now,actor}` | `{stamp}` or `{error:true}` on clock exhaustion |
| `{op:"PendingClaim.reconcileBody",joined,base,latest}` | `{body}` |
| `{op:"PendingClaim.edit",pending,document,retiring}` | `{pending}` |
| `{op:"JournalWriting.editorTakesPage",document,unsaved}` | `{takes}`: whether an editor holding `document`, with typing no save has taken or without, takes the page the store holds |
| `{op:"EditorDraft.adopt",incoming,current}` | `{current,recovered}`; each member is a complete draft or null |
| `{op:"EditorDraft.typedOver",draft}` | `{typedOver}`: the page the draft was typed over, null where that was the account's own |
| `{op:"deviceRow",row,value}` | `{admitted}`: whether the value domain the registry declares for the device row `row` admits `value` |

Command `args` are the complete engine arguments: `day` and the four document fields, plus
`stamp` for `SavePage` or `claimId` for `ClaimPage`. Malformed typed inputs, including impossible
Gregorian dates, missing required arguments and fractional or string scales, use `{error:true}`.
That means the runner cannot construct the typed command; it must not coerce, default or truncate
them. Valid days can be past or future at this level. The editor's today-only policy is the
`SavePage` action's separate check.

Content stamps are `{ms,counter,actor}`; a durable content clock is only `{ms,counter}`.
`observed:null` means no observed page stamp. Printable ASCII actors include space and colon;
only `{ms:0,counter:0,actor:""}` permits an empty actor. These values are product data, independent
of engine envelope stamps. Counter overflow carries into safe milliseconds; exhaustion fails
without a new stamp.

Talk's mark is the device row `talkTake` ([Journal Talk](../../../../docs/foundation/journal-talk.md)
D-5, engine A.3): `{day,bytesBefore,pageDigest,sessions}`, each session `{callId,bytesSaved,heardAt}`.
Its cases hold the declared shape at each bound, and refuse a fifth session, a malformed call id, day
or page digest, and a missing or undeclared member. A runner answers them by its registry's value check (engine §2.4),
with no product rule. An array domain states no minimum length, so no case asks for a mark with no
session.

The durable pending form is:

```json
{
  "day": "2026-10-01",
  "claimId": "claim01",
  "base": {"body": "Local", "mood": null, "energy": null, "source": "typed"},
  "latest": {"body": "Edited", "mood": 0, "energy": null, "source": "typed"},
  "touched": ["body", "mood"],
  "retirements": {"placeholder": "retired"},
  "claimResult": null,
  "refusal": null
}
```

`base` is the frozen claimed document, not the account's page. `claimResult` is null or
`{epoch,seq}`; `refusal` is null or a code. Edits retain both, union touched fields and retirements,
and replace the complete latest document. Reverting an edited field still counts as touching it.
`touched` is a set, represented in UTF-8 byte order in comparisons, including pending device
writes. Receipt ids from the deterministic test id source stand for the production CSPRNG ids;
these fixtures do not test entropy.

A draft is `{day,document,typedOver?}`, both pages complete documents. `typedOver` is the page the draft was typed over: null
where that was the account's own, which a save of the draft replaces, and left out where it held nothing. A draft without
the member, an older build's included, is read the second way: its words join whatever page stands, which may double words
and never loses any. Adoption carries the member and compares day and document alone. It keeps the destination's current
draft, or transfers the incoming draft when the destination is empty. Distinct incoming writing
is returned as `recovered` without overriding the current draft. Exact day and document byte
equality suppresses a duplicate recovery; different days, explicit zero/null scales, source and
canonically equivalent body spellings remain distinct. Neither input is changed.

## Echo quotations

`echo-quotes.json` accepts `{body,text,occurrenceHint?}` and expects `{range:[lo,hi]}` or
`{range:null}`. Quotes compare whole graphemes in NFC-equivalent form; case, accents and
compatibility spellings remain significant. An equivalent source edit retains its echo; an edit
that removes the quote retracts it. Empty quotes and empty pages have no anchor.

The range is half-open UTF-16 offsets into the original body, including its original normalization
and any surrogate pairs. Validation and navigation use this same rule. `occurrenceHint` is a
zero-based index of non-overlapping occurrences; an absent or negative hint selects the first,
and an out-of-range hint falls back to the first. Quotation comparison never rewrites stored body,
pending-claim or draft bytes.

## Actions

An action scene is `{action,input,records:{drawn,stored?,confirmed?},ids,now,offsetSeconds,actor}`,
with optional `anonymous`, `firstPullComplete`, `devices`, `commands` and `checkpoint`. `stored` defaults to `drawn`;
`confirmed` defaults to `stored`. Device entries are `{key:value}`, including `contentClock` and
`pendingClaim:<claimId>`. Absent device rows and commands mean none, `anonymous` defaults false, `firstPullComplete` true,
and ids are consumed in order. Vectors specify the moment and writer actor explicitly.

A queued command is `{gestureId,command:{name,args},canSupersede,isAdmitted?}`. A checkpoint is
`{epoch,cleanSeq}`, both nullable: `cleanSeq` exists only for a complete, digest-checked live
cursor, without partial-row, boot, behind or digest-failure state. It must cover the result seq
in that result's epoch. A drawn prediction alone is never a confirmed joined row.

| Action | Input | Result |
|---|---|---|
| `SavePage`, `ClaimPage` | `{day,document,retiring?}`, and for `SavePage` `typedOver?`, the page the words were typed over where that was not the account's own | `{claimId,typedOver}`: the claim id for anonymous, unread or retained pending work, null for an ordinary bound save; and the page the next words are typed over, the document saved, null where that is the account's own |
| `SaveWords` | `{day,body,source,retiring?,typedOver?}` | As `SavePage`, saving the words over the day's page as the device holds it: the pending claim's latest for its day, else the drawn page, else none. The save keeps that page's ratings, and its source when it is `spoken`; otherwise it saves the source it is handed. A body with no text removes the page whole: no ratings, source `typed` |
| `DeletePage` | `{day}` | null. Unchanged for a day that holds no page and no draft; refused with `journal.day`, `future`, for a day after today |
| `PreserveEditorDraft` | `{day,document,typedOver}` | null |
| `RetireJournalInvitation` | `{field}` | null |
| `ReconcileClaim` | `{day,claimId,unsaved?}` | true once reconciled, confirmed without edits, or, for a refused claim whose latest page has no text, removed; false while waiting, for typing no save has taken included, refusing unsafe reconciliation, or replaying an old-epoch receipt |

A decision is `{decision:{write:{gesture,result}}}`, `{decision:{unchanged:{result}}}` or
`{decision:{refuse:<JournalRefusal>}}`. Refusals use `{invalid:<violation>}`, `{tooLarge:true}`,
`{claimConflict:true}` or `{other:<refused>}`. The last form retains the complete kit refusal.

Gestures use all eight kit keys and add `supersede:[gestureId]` only when nonempty. Journal's
keyed and singleton writes use `op:"write"` without an anchor; page prediction text uses
`x.body:{text,from:null}`. A bound prediction carries the complete document and `documentStamp`.
A claim predicts the document, with its future server-minted content stamp omitted. Device writes
are compared in UTF-8 key order; they target unique keys in these scenes. `atomic:false` follows
kit §8.2: one ordinary singleton write needs no multi-record flag, and a command already groups
its companion delta into the same atomic intent.

## Spec rulings

- **Raw text and strict arguments (C.1, A.3).** No trim, NFC, numeric coercion, omitted scale,
  invalid Gregorian day or unrecognised source is accepted. Body and receipt limits count UTF-8
  bytes. Both command string paths and writable state strings have book-bound specs (§3.4, §8.4).
- **Retirements (C.2, A.3 First run).** Text input retires `placeholder`; the first durable
  written-page save also retires `privacyLine` and `firstPage`. A non-null scale, including zero,
  retires `scales` independently. A scale-only page is written and retires `privacyLine` and
  `firstPage`, while `placeholder` remains pending until text input. Retirements remain
  monotone, and anonymous replacement retains all earlier retirements even after the page is emptied.
  Repeating an already-retired value is permitted: kit §8.2 and engine §7.1 remove equal field
  writes during commit. A pure decision need not suppress that redundant plan.
- **Nothing over nothing (A.3).** A document with no text saves nothing where the device holds none for the day, its page
  absent or blank, with no pending claim and no queued command: the save would only write over words another device wrote
  that this one has not pulled. Clearing real words, and `DeletePage` over them, still save the emptied page.
- **A day not yet read (A.3).** Signed in, before the first pull has ended, a save of a day the device holds nothing for is a
  claim, as it is signed out: the account joins the words to a page this device never showed. A save of its own still on the
  way holds the day, and the next save follows it. `typedOver` is the page the words were typed over, blank on an unread
  day. The words are worked into the page that stands at the save, the account's or a claim's, as edits of `typedOver`: they
  join a page they were not typed over, the standing page first, and words that joined it already replace themselves. Where that
  leaves the account's page as it is, nothing is sent. A draft keeps the page it was typed over, so what a relaunch finds is
  saved no differently.
- **Pending edits (C.3, A.3).** Binding or a refusal does not grant permission to enqueue a fresh
  same-day save or claim. Edits remain under their original pending receipt until safe reconciliation;
  a new claim could append the original words twice. The retained field set records byte changes,
  including composed/decomposed Unicode and explicit nulls. A refused claim holds its day for the words this device alone
  keeps. Once its latest page has no text, deleted or typed away before the refusal or after it, `ReconcileClaim` removes the
  row and keeps its retirements, and the account's own page shows again.
- **Typing unsaved (A.3).** An editor takes the page the store holds for its day exactly when it holds no writing, a line
  break or a rating alone being none, and nothing typed in it is unsaved: what is typed next is saved over the whole page, so
  the page has to be the one on the screen. Until then a refused claim stays. A claim the account took waits for typing alone:
  `ReconcileClaim` leaves every claim while `unsaved` says an editor holds typing no save has taken, or while the day's draft
  stands, and that typing is saved into it.
- **Contribution replacement (A.3).** Exact frozen-body equality replaces that contribution. An
  exact `"\n\n" + ltrim(base)` suffix identifies an account prefix; deleting the contribution
  preserves it. Ambiguous concurrent rewrites preserve the complete confirmed prose and join the
  latest contribution account first. Trimming uses ECMAScript whitespace; U+0085 is content.
- **Confirmation and replay (C.3, A.3).** Both the durable successful result and a same-epoch,
  clean covering pull are required. Either arrival order can wait safely. A resolved entry across
  an epoch change replays exactly the frozen command and same receipt, retaining edits and clearing
  only its obsolete result. An unresolved entry recovers through the engine; clearing its obsolete
  result locally is also permitted if the command and retained writing remain intact. No-edit confirmation
  removes the pending row and commits retained retirements without a redundant page save.
- **Content clock (C.1, C.3, A.3).** Bound and reconciled saves tick above the observed page and
  durable pair, even during physical-clock rollback. The command, full prediction, clock write,
  retained state delta and pending removal form one local commit. Exhaustion leaves writing
  available for retry. A failed commit must do the same; domain decisions cannot themselves prove
  transactional failure behavior.
- **Reconciled body cap (C.1, C.3, A.3).** Account prose and the latest contribution can each fit
  while their join exceeds 131072 bytes. Refuse that full save without removing the pending row
  or committing the candidate clock; the retained writing remains available.
- **Source (Journal Talk §5.3).** A page Talk has written into is `spoken`, and typing keeps it: `SaveWords`
  over a page the device holds as `spoken` saves `spoken`, whatever source it is handed, until a save with no
  text removes the page. Words carried in from another day are typed: only the day's own page can be spoken.
  `SavePage` and `ClaimPage` save the document they are handed whole, its source included. `ReconcileClaim`
  saves `spoken` when the confirmed page is `spoken` or its touched latest source is, and a reconciled body
  with no text as the emptied page: no ratings, source `typed`.
- **Deletion (A.3).** `DeletePage` removes a page of today or an earlier day, whole. To the account it is the save of
  an emptied page, body `""`, null scales and source `typed`, stamped past every page the device has seen, so a delete made
  offline removes what stood before it and yields to words another device wrote after it. Signed out, a page goes with
  its claim: the claim is superseded and nothing is sent. Signed in, a claim the account has not answered keeps its row,
  edited to the emptied page, even where it has yet to be sent: the next push still carries the claim's words, and
  reconciliation then removes them from the account, never prose the account held before them. A claim the account refused
  leaves with its row, since its words were only here. The day's editor draft goes too; another day's stays. A retirement a
  claim carried is kept, and deletion itself retires nothing.
- **Draft adoption (owner ruling).** Sign-in carries every draft into the account or retains it
  recoverably on the device. Recovery does not override current writing. Keeping an authoritative
  destination and a distinct incoming recovery preserves both documents without duplication.

The engine's separate [`claim-edit.json`](../../sync/corpus/journal/claim-edit.json) corpus covers delayed admission,
restart and reordered responses. This corpus pins pure decisions and values; local commit failure
and engine durability remain harness gates.

## Surface coverage

Swift and web claim all four files. Each compares the complete rule book and every value/action
and echo-quotation expectation; no surface supplies expected values.

| Corpus | Comparisons |
|---|---:|
| `rules.json` | 1 |
| `values.json` | 180 |
| `page-actions.json` | 94 |
| `echo-quotes.json` | 17 |
| Total | 292 |

The web domain applies the rulings throughout its commands, editor actions and reconciliation:

- Strict Gregorian days, complete scale arguments, integer bounds, raw body bytes, source and
  receipt validation happen locally; command string paths and writable state strings have bound specs.
- Bound and reconciled predictions include the exact minted `documentStamp` and complete document.
- Text input retires `placeholder`; scale-only answers and Not now preserve a pending placeholder.
  Anonymous replacement retains all earlier retirements even after clearing the page.
- Editor saves enforce local today; historical claim and reconciliation commands remain legal.
- `DeletePage` takes today and earlier days. No web surface offers it.
- `SaveWords` and the editor's whole-document saves keep a page the device holds as `spoken` spoken.
- NUL and clock exhaustion return declared refusals. Oversized reconciled bodies retain pending
  writing and the durable clock.
- Refused pending edits retain their receipt and latest document without queueing a new appending claim.

Both surfaces preserve a zero-only written page, byte distinctions in pending edits, and exact
contribution replacement with conservative account-first joining. Repeated equal retirement plans
and clearing obsolete results during unresolved recovery remain permitted differences. Internal
editor-draft deletion is not a cross-surface device protocol.

Web's persisted engine and Chromium tests cover local transaction aborts, reload, offline writing,
multiple tabs and receipt arrival order in addition to these pure comparisons. The engine's separate
claim corpus continues checking its own binding.
