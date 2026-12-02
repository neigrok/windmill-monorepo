# Roadmap Markdown cases

`parse.json` holds `{name, input: {source}, expect: {blocks, text}}` cases of the roadmap's Markdown: the small subset a
step's description, the owner's note and Coach's answers are read in (the step page's P.10 specimen). `blocks` is the
tree a renderer builds elements from, and `text` the plain words read from it for an excerpt or a clamp. The web's
reader (`web/src/products/roadmap/markdown/markdown.js`) implements it, and the web corpus
(`web/test/products/roadmap/markdown/markdown.test.js`) compares every case whole. The iPhone renders descriptions and
notes as raw text and has no runner yet. A rule changes here as a case first.

Run from `web`: `node --test test/products/roadmap/markdown/markdown.test.js`.

## The tree

A block is `{type: "paragraph", inlines}`, `{type: "heading", level: 1 | 2, inlines}`,
`{type: "list", ordered, start, items}` (each item an array of blocks: its paragraph, then any list a level deeper;
`start` is the first number written, `null` for bullets), `{type: "quote", blocks}`, `{type: "code", text}` or
`{type: "rule"}`. An inline is `{type: "text", text}` (adjacent text is one), `{type: "strong" | "em" | "strike",
children}`, `{type: "code", text}`, `{type: "link", href, children}` or `{type: "break"}`. Nothing else is ever read:
raw HTML, images, tables and task boxes stay the words they were written as.

`text` is every paragraph's, heading's and code block's words, a break a space, with every run of white space made one
space and none at either end. A rule says nothing.

## Blocks

The source is read line by line; `\r\n` is a newline, and the newline that ends the text starts no line. A blank line
holds only spaces and tabs. A line's indent counts a tab as four. Each opening below is read past at most three spaces
of indent; a line indented further holds words.

- **Fence.** Three or more backticks, the rest of the line (ignored) holding no backtick. Its lines are the code as
  written, each less as many leading spaces as the fence was indented, up to a line of at least as many backticks and
  nothing else, or to the end of the text.
- **Heading.** One to six `#`, a space or tab, then words: `#` and `##` are level 1, `###` to `######` level 2.
- **Rule.** Three or more `-`, or three or more `*`, with only spaces and tabs between them. A rule is never a list item.
- **Quote.** A run of lines starting with `>`; each loses the `>` and one space after it, and the lines are read again as
  blocks. Quotes go two deep: inside the second, `>` is a word. A line without `>` ends the quote.
- **List item.** `-`, `*` or `+`, or one to nine digits and `.` or `)`, then a space or tab and words. A list holds items
  of one kind, bullets or numbers; an item of the other kind starts a new list. An item indented two or more past the
  list's first item is a level deeper, under the item before it, and any deeper item is at that level. A line of words
  continues the last item, a break apart. A blank line ends the list unless the next line with words is one of its
  items, and a fence, heading, rule or quote ends it.
- **Paragraph.** Lines of words up to a blank line or a line that opens any block above, each line's words a break
  apart. Spaces and tabs around a line are not words.

## Words

Each line's words are read alone, so no mark spans two lines. Left to right:

- **Escape.** `\` before an ASCII punctuation character is that character as a word; before anything else it is a word.
- **Code span.** A run of backticks up to the next run of exactly as many; the words between are kept as written. A run
  with no partner is words.
- **Image.** `!` before a link is the whole link, as written, a word: nothing is fetched.
- **Link.** `[words](address)`: words with no unescaped `[` and more than white space, then an address with no white
  space, not empty, whose parentheses balance. It is a link where the address starts with `http:`, `https:` or `mailto:`
  in any case (`roadmap-link-urls.json`), or with `?step=`; otherwise its words stand alone. A link's words hold no link
  and no bare address.
- **Bare address.** `http://` or `https://` in any case, at the start of the words or after white space or one of
  `(*_~`, up to the next white space, `<` or `>`, less any of `.,:;!?'"*_~` at its end and a `)` it does not open. Its
  words are the address without its scheme.
- **Marks.** A run of `*` one to three long, a single `_` and `~~` are marks; any other run is words. A mark opens when
  words follow it and closes when words come before it; `_` also needs no letter or digit outside it. A closing mark
  pairs with the nearest open mark of the same character and length, and the marks left open between them are words.
  `*` and `_` make `em`, `**` `strong`, `***` `em` around `strong`, `~~` `strike`. Marks nest five deep; deeper pairs
  are words. Whatever is left unpaired is words.

## Syntax

`sourceSegments(source)` (web) cuts the source where its syntax starts and stops, for an editor that draws the marks in
a lighter ink: the `#`s and the space after them, the bullet or number, the paired marks, backticks, fences, `>`, a
rule, a link's `[`, `](`, address and `)`, and escaping backslashes. The web's tests check that the pieces join back
into the source.
