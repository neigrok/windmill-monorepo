# gym/coach

The words the model reads in a gym Coach turn ([gym Coach on the AI service](../../../../docs/foundation/gym-coach-on-ai-service.md)
§3, R-8). They hold no secret, and nothing is filled into them at run time but the places named below.
The apps ship this folder as it is. Android's `:gym` module carries it in its assets under
`gym-coach/`, the web's `src/products/gym/coach/words.js` imports it, and the iPhone's app bundle
carries it under `gym/coach` (`apps/ios/App/project.yml`).

| File | What it holds |
|---|---|
| `prompt.md` | The system prompt of a turn, byte for byte. |
| `first-content.json` | The words of the turn's first content: `contextLeads`, the sentence that leads each context read, keyed by ability name; `earlierConversation`, the line that marks the earlier conversation and the name each speaker goes by in it; `pictureOnlyQuestion`, the question that stands for a picture sent with none. |
| `refusals.json` | The sentence the model reads beside each refusal code of the gate. |

## How the first content is put together

One user message, in this order:

1. When the conversation has history, one text block: `earlierConversation.marker`, then for each
   line, oldest first, `"\n\n"`, the speaker's name (`lifter` or `coach`), `": "` and the line's text.
2. For each context read, one text block: its lead, `"\n"`, and the read's result in canonical form.
3. The pictures.
4. The question as one text block, or `pictureOnlyQuestion` when the question is blank.

## How a refusal reads

`refusals.json` holds a sentence for each refusal code of the gate but one: `not-offered`,
`seat-required`, `one-proposal`, `one-note`, `coach-turn-volume` and `stopped`. `invalid-input` and the
executor's own codes (`invalid-arguments`, `refused`, `load-floor`, `load-bound`, `result-too-large`) have no sentence
here. They carry an empty sentence, as
[`agent/turns/gate-shape.json`](../../agent/turns/gate-shape.json) says.

The model reads a refused call as the error result `{"code":"<code>","message":"<sentence>"}`. In
`one-proposal`, `{target}` is the kind of proposal already written: `routine` or `workout`.

A context read a turn carries is one `contextLeads` names.
