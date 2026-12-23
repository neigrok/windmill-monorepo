# Journal domain corpus

These shared expectations are written from [engine A.3](../../../../docs/foundation/engine.md#a3-journal) and
[domain-kit Appendix C](../../../../docs/foundation/domain-kit.md#appendix-c-example-the-journal-page), with the kit's
§3–§4 and §8 defining validation and gesture forms. The specification is the oracle: an implementation that disagrees
changes, never an expectation. Every surface that carries journal claims every file, and its runner fails on one it does
not claim.

## Files

| File | Cases |
|---|---|
| `rules.json` | The rule book: two entity facts and 10 rules |
| `values.json` | 71 cases: the bounds of a page's fields and of the first-run state, a page and the state whole, and Talk's mark |
| `page-actions.json` | 45 cases: a page saved, deleted and refused, signed in and signed out, and the first run's retirements |
| `echo-quotes.json` | 17 cases: NFC-equivalent quotations, original-body UTF-16 anchors, occurrence selection and real edits |

`rules.json` is the gym corpus's `{entities,rules}` object. The other files are arrays of `{name,input,expect}` with
unique names, compared by JCS equality. The common [kit forms](../../domain-kit/README.md) define specs, violations,
engine rows and gestures. The registry is `../sync/journal.registry.json`. No implementation supplies an expected value.

## Values

A page's document is `{body,mood,energy,source}`. Zero is an answer and null is none. A body is kept byte for byte, its
whitespace and its spelling included; the cases at 131072 bytes hold their text whole.

| Input | Expect |
|---|---|
| `{spec,value}` | `{value}` or `{violation}`, using the kit's spec forms |
| `{entity,id,fields,now,offsetSeconds}` | `{fields}` with every default, `{violation}`, or `{error:true}` where the id is no day of the Gregorian calendar, years 0001–9999 |
| `{op:"deviceRow",row,value}` | `{admitted}`: whether the value domain the registry declares for the device row `row` admits `value` |

A page's fields are checked in the order body, mood, energy, source.

Talk's mark is the device row `talkTake` ([Journal Talk](../../../../docs/foundation/journal-talk.md) D-5, engine A.3):
`{day,bytesBefore,pageDigest,sessions}`, each session `{callId,bytesSaved,heardAt}`. A runner answers its cases by the
registry's value check (engine §2.4), with no product rule. An array domain states no minimum length, so no case asks for a
mark with no session.

## Echo quotations

`echo-quotes.json` accepts `{body,text,occurrenceHint?}` and expects `{range:[lo,hi]}` or
`{range:null}`. Quotes compare whole graphemes in NFC-equivalent form; case, accents and
compatibility spellings remain significant. An equivalent source edit retains its echo; an edit
that removes the quote retracts it. Empty quotes and empty pages have no anchor.

The range is half-open UTF-16 offsets into the original body, including its original normalization
and any surrogate pairs. Validation and navigation use this same rule. `occurrenceHint` is a
zero-based index of non-overlapping occurrences; an absent or negative hint selects the first,
and an out-of-range hint falls back to the first. Quotation comparison never rewrites a stored body.

## Actions

A scene is `{action,input,records:{drawn},ids,now,offsetSeconds}`, with `anonymous:true` where the device is signed out and
then `saves`: the queued gestures that write a page, oldest first, each `{gestureId,day}`. A decision is
`{write:{gesture,result}}`, `{unchanged:{result}}` or `{refuse:{invalid:<violation>}}`, and every result is null. A gesture
has all eight kit keys, and `supersede:[gestureId]` only where it takes saves back. A page's change comes before the first-run
state's; `atomic` is true where a gesture holds both.

| Action | Input |
|---|---|
| `SavePage` | `{day,document,typedOver}`: the page as the editor holds it, and the page it was typed over |
| `DeletePage` | `{day}` |
| `RetireJournalInvitation` | `{field}` |

- **Typed over.** `typedOver` is the page the editor showed when what is saved was typed: the document it saved last or
  took from the store last, and an empty page where it showed none. A save writes what differs from it and nothing else.
  Its words go with the text they were typed over (`from`), so the engine merges them with whatever has come since; a page
  written before the day was read was typed over none, and the account joins it to its own. After a save the document
  saved is the page the next words are typed over.
- **An editor takes the page the store holds** whenever nothing typed in it is unsaved.
- **Source.** The editor keeps the source of the page it shows, Talk gives `spoken`, and Undo gives back what the page had.
  Only a save of words writes it.
- **A blank page.** Writing is a character that is no ECMAScript whitespace; U+0085 is writing. A save that leaves no
  writing on a page that held some deletes it: it saves the empty page, `{body:"",mood:null,energy:null,source:"typed"}`,
  whatever answers the document gives. Over a page without writing, whitespace writes nothing, and an answer is kept
  without making a page.
- **`DeletePage`** is that save over the page the device draws, and changes nothing where that page holds no writing.
- **The day** is the one the words were typed on, whatever the clock says when they are saved. A surface offers its editor
  for today alone and a delete for every page.
- **Signed out,** no server joins two edits, so the action does: its body is `diff3(typedOver.body, the body drawn,
  document.body)`, the engine's one text merge (engine §6.11), taken from `SyncCore` on the iPhone and from
  `core/textmerge.js` on the web. The save writes the day whole over an empty page, as the device draws it with what
  changed, and takes the place of the day's earlier saves, with everything the device holds retired. So one write a day
  waits for a sign-in. Taking the last words away takes that write back and keeps what it retired.
- **First run.** Words retire `placeholder`, `privacyLine` and `firstPage`, and an answer retires `scales`, in the save
  that writes them. A repeated retirement is dropped by the engine at commit.
- **Refusals.** `page.body` `nul` or `tooLong`, of the body typed and of the one the action joined. A refused save writes
  nothing, and the editor keeps what it holds.

Merging, order, restarts and sign-in are the engine's, pinned by its [corpus](../../sync/corpus/README.md) and by
journal's own ([`../sync/corpus`](../sync/corpus/README.md)).
