// A.3 claimPage steps 2 and 3: how two texts of one day become one page, the account's first.

// The composed version from which a text is already part of another only in whole words (engine.md A.3, "Whole words").
export const WHOLE_WORDS_SCHEMA = 17;

export const BLANK_DOCUMENT = Object.freeze({ body: "", mood: null, energy: null, source: "typed" });

export const DOCUMENT_FIELDS = ["body", "mood", "energy", "source"];

export const isBlank = (body) => body.trim() === "";

// A page with no writing keeps nothing else either.
export const normalized = (document) => (isBlank(document.body) ? BLANK_DOCUMENT : document);

// The document of a stored page row, null where there is none, and of a page command's arguments.
export const rowDocument = (row) =>
  row === undefined ? null : { body: row.x.body.text, mood: row.f.mood[0], energy: row.f.energy[0], source: row.f.source[0] };

export const argsDocument = ({ body, mood, energy, source }) => ({ body, mood, energy, source });

// What makes a text part of another is the one thing two versions join differently, so the composition decides it here.
export class PageJoin {
  constructor(registry) {
    this.wholeWords = registry.version >= WHOLE_WORDS_SCHEMA;
  }

  // Whether `text` already holds the whole of `part`, trimmed. In whole words a part can only begin where a word does, so
  // no other place is tried.
  holds(text, part) {
    const words = part.trim();
    if (words === "" || !this.wholeWords) return text.includes(words);
    for (let at = 0; at <= text.length - words.length; at++)
      if (isEdge(text[at - 1]) && text.startsWith(words, at) && isEdge(text[at + words.length])) return true;
    return false;
  }

  // Step 2.
  body(account, here) {
    if (isBlank(account)) return here;
    if (isBlank(here)) return account;
    if (this.holds(here, account)) return here;
    return `${account.trimEnd()}\n\n${here.trimStart()}`;
  }

  // Step 3 over step 2: `account` is null where the account holds no page of the day.
  document(account, here) {
    const isWritten = !isBlank(here.body);
    // The account's page lends its `spoken` to written input only while its body holds text.
    const standing = account !== null && !isBlank(account.body) ? account.source : "typed";
    return {
      body: this.body(account?.body ?? "", here.body),
      mood: (isWritten ? here.mood : null) ?? account?.mood ?? null,
      energy: (isWritten ? here.energy : null) ?? account?.energy ?? null,
      source: isWritten && standing !== "spoken" ? here.source : standing,
    };
  }

  // Two texts of one day neither of which is an incoming claim: `first`'s text stands where it already holds the whole of
  // `second`'s, with step 3's scales, and otherwise they are joined, `first`'s first.
  both(first, second) {
    const document = this.document(first, second);
    return this.holds(first.body, second.body) ? { ...document, body: first.body, source: first.source } : document;
  }
}

// Whitespace is ECMAScript's (§6.11), as the trim's; an edge of the text is none of its characters.
const isEdge = (character) => character === undefined || isBlank(character);
