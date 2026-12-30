# gym/coach

The words the model reads in a gym Coach turn ([gym Coach on the AI service](../../../../docs/foundation/gym-coach-on-ai-service.md)
§3, R-8). They hold no secret, and nothing is filled into them at run time but the places named below.
The apps ship this folder as it is. Android's `:gym` module carries it in its assets under
`gym-coach/`, the web's `src/products/gym/coach/words.js` imports it, and the iPhone's app bundle
carries it under `gym/coach` (`apps/ios/App/project.yml`).

| File | What it holds |
|---|---|
| `prompt.md` | The system prompt of a turn, byte for byte. It says what the model reads before what. |
| `first-content.json` | The words of the turn's first content: `earlierConversation`, the line that marks the earlier conversation, the name each speaker goes by in it and the words that say an answer broke off; `openWorkout`, the setting of a question asked during a workout, `{sessionId}` the workout's id; `pictureOnlyQuestion`, the question that stands for a picture sent with none; and `contextLeads`, for Android alone: the sentence that leads each read it still sends, keyed by ability name. |
| `refusals.json` | The sentence the model reads beside each refusal code of the gate. |

## How the first content is put together

One user message, in this order:

1. When the conversation has history, one text block: `earlierConversation.marker`, then for each
   line, oldest first, `"\n\n"`, the speaker's name (`lifter` or `coach`), `": "` and the line's text.
   An answer that stopped before Coach was done (cut short, failed, stopped or interrupted) is followed by `"\n"` and
   `unfinished`; where it holds no text, `unfinished` stands alone. So Coach knows what it was asked and how far it got.
2. When a workout is open, `openWorkout` as one text block. It is a fact and holds no instruction: rules live in the prompt.
3. The pictures.
4. The question as one text block, or `pictureOnlyQuestion` when the question is blank.

Nothing of the log is in it: the model asks for what the question needs, through the abilities it is offered.

Android differs in step 2. It still reads for the model as a turn opens, and sends one text block for each read: its
`contextLeads` sentence, `"\n"`, and the result in canonical form. So the prompt says to read what the question needs
*and is not already here*, which is true on every surface.

## How a refusal reads

`refusals.json` holds a sentence for each refusal code of the gate but one: `not-offered`,
`seat-required`, `one-proposal`, `one-note`, `coach-turn-volume` and `stopped`. It holds one more, for the executor's
`removes-differ`, which tells the model how to send its proposal again. `invalid-input` and the executor's other codes (`invalid-arguments`, `refused`, `load-floor`, `load-bound`, `result-too-large`) have no sentence
here. They carry an empty sentence, as
[`agent/turns/gate-shape.json`](../../agent/turns/gate-shape.json) says. The prompt says what to do about
`result-too-large`: ask for less.

The model reads a refused call as the error result `{"code":"<code>","message":"<sentence>"}`. In
`one-proposal`, `{target}` is the kind of proposal already written: `routine` or `workout`.
