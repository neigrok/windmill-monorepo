import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { markdownText, opensApart, parseMarkdown, sourceSegments } from '../../../../src/products/roadmap/markdown/markdown.js';

// The shape of every node the reader may give a renderer: its type and exactly these keys.
const BLOCK_KEYS = {
  paragraph: ['inlines', 'type'], heading: ['inlines', 'level', 'type'], list: ['items', 'ordered', 'start', 'type'],
  quote: ['blocks', 'type'], code: ['text', 'type'], rule: ['type'],
};
const INLINE_KEYS = {
  text: ['text', 'type'], strong: ['children', 'type'], em: ['children', 'type'], strike: ['children', 'type'],
  code: ['text', 'type'], link: ['children', 'href', 'type'], break: ['type'],
};

// Every way the tree breaks the allowlist, as `path: what`; empty where it holds.
function offences(blocks, path = 'blocks') {
  return blocks.flatMap((block, index) => {
    const at = `${path}[${index}]`;
    const keys = BLOCK_KEYS[block.type];
    if (!keys) return [`${at}: block ${block.type}`];
    if (Object.keys(block).sort().join() !== keys.join()) return [`${at}: keys ${Object.keys(block).sort()}`];
    if (block.type === 'list') return block.items.flatMap((item, place) => offences(item, `${at}.items[${place}]`));
    if (block.type === 'quote') return offences(block.blocks, `${at}.blocks`);
    if (block.inlines) return inlineOffences(block.inlines, `${at}.inlines`);
    return [];
  });
}

function inlineOffences(inlines, path) {
  return inlines.flatMap((inline, index) => {
    const at = `${path}[${index}]`;
    const keys = INLINE_KEYS[inline.type];
    if (!keys) return [`${at}: inline ${inline.type}`];
    if (Object.keys(inline).sort().join() !== keys.join()) return [`${at}: keys ${Object.keys(inline).sort()}`];
    if (inline.type === 'link' && !opensApart(inline.href) && !inline.href.startsWith('?step=')) return [`${at}: href ${inline.href}`];
    if (inline.type === 'link' && /[\u202A-\u202E\u2066-\u2069]/.test(JSON.stringify(inline.children))) return [`${at}: words turn direction`];
    return inline.children ? inlineOffences(inline.children, `${at}.children`) : [];
  });
}

// Texts drawn from the marks the reader knows and the words around them, the same ones on every run.
function generatedTexts(count) {
  let seed = 20261202;
  const next = () => {
    seed = (seed + 0x6d2b79f5) | 0;
    let mixed = Math.imul(seed ^ (seed >>> 15), seed | 1);
    mixed ^= mixed + Math.imul(mixed ^ (mixed >>> 7), mixed | 61);
    return ((mixed ^ (mixed >>> 14)) >>> 0) / 4294967296;
  };
  const pieces = ['*', '**', '***', '_', '~~', '~', '`', '```', '[', ']', '(', ')', '](', '!', '\\', '#', '# ', '### ', '> ', '>',
    '- ', '* ', '+ ', '1. ', '2) ', '  ', '    ', '\n', '\n\n', '\r\n', '\t', 'tide', 'é', '😀', ' ', 'https://example.org/a',
    '?step=wind', 'javascript:alert(1)', 'data:text/html,x', '<b>', '|', '---', '[ ] ', 'mailto:a@example.org', '%E0%A4%A',
    '"', "'", ' "Title"', '<', '>', '<https://example.org/b>', '\u202E', '\u2066', '\u0000', 'https:/v1', '12345. ', '123456. ', '2024. '];
  return Array.from({ length: count }, () => Array.from({ length: Math.floor(next() * 60) }, () => pieces[Math.floor(next() * pieces.length)]).join(''));
}

const vectors = JSON.parse(readFileSync(new URL('../../../../../packages/api-contract/roadmap/markdown/parse.json', import.meta.url), 'utf8'));

test('every shared case reads to its blocks and its plain words (packages/api-contract/roadmap/markdown/parse.json)', () => {
  assert.ok(vectors.length >= 50);
  for (const { name, input, expect } of vectors) {
    assert.deepEqual({ blocks: parseMarkdown(input.source), text: markdownText(input.source) }, expect, name);
  }
});

test('the specimen\'s source is cut where its syntax starts and stops, and the pieces join back into it', () => {
  const source = '## Tides\n- **Depths** and [chart](https://example.org/c) `Fl(2)`\n> \\*kept\\*\n---';
  assert.deepEqual(sourceSegments(source), [
    { text: '## ', marker: true }, { text: 'Tides\n', marker: false }, { text: '-', marker: true }, { text: ' ', marker: false },
    { text: '**', marker: true }, { text: 'Depths', marker: false }, { text: '**', marker: true }, { text: ' and ', marker: false },
    { text: '[', marker: true }, { text: 'chart', marker: false }, { text: '](https://example.org/c)', marker: true },
    { text: ' ', marker: false }, { text: '`', marker: true }, { text: 'Fl(2)', marker: false }, { text: '`', marker: true },
    { text: '\n', marker: false }, { text: '>', marker: true }, { text: ' ', marker: false }, { text: '\\', marker: true },
    { text: '*kept', marker: false }, { text: '\\', marker: true }, { text: '*\n', marker: false }, { text: '---', marker: true },
  ]);
  assert.deepEqual(sourceSegments(''), []);
});

test('over every shared case and 3,000 generated texts: the pieces join back into the source and alternate, the tree holds only what the allowlist names, and the plain words are one line', () => {
  for (const source of [...vectors.map((vector) => vector.input.source), ...generatedTexts(3000)]) {
    const segments = sourceSegments(source);
    assert.equal(segments.map((segment) => segment.text).join(''), source);
    assert.ok(segments.every((segment, index) => segment.text !== '' && (index === 0 || segment.marker !== segments[index - 1].marker)), JSON.stringify(source));
    assert.deepEqual(offences(parseMarkdown(source)), [], JSON.stringify(source));
    const text = markdownText(source);
    assert.equal(text, text.replace(/\s+/g, ' ').trim(), JSON.stringify(source));
  }
});

test('a link opens only an address that opens apart or a step: javascript:, data:, vbscript:, any case, an escaped entity and a scheme with no slashes stay words', () => {
  const links = (source) => parseMarkdown(source).flatMap((block) => block.inlines).filter((inline) => inline.type === 'link').map((inline) => inline.href);
  assert.deepEqual([
    '[a](javascript:alert(1))', '[a](JAVASCRIPT:alert(1))', '[a](JaVaScRiPt:alert(1))', '[a](data:text/html,<script>alert(1)</script>)',
    '[a](vbscript:msgbox(1))', '[a](&#106;avascript:alert(1))', '[a](&#x6A;avascript:alert(1))', '[a](java&#115;cript:x)',
    '[a](%6Aavascript:alert(1))', '[a](\\javascript:alert(1))', '[a](//example.org)', '[a](/local)', '[a](ftp://example.org)',
    'javascript:alert(1)', 'data:text/html,x', '[a](https:/v1/x)', '[a](https:evil.example)', '<javascript:alert(1)>',
  ].map((source) => [source, links(source), markdownText(source)]), [
    ['[a](javascript:alert(1))', [], 'a'], ['[a](JAVASCRIPT:alert(1))', [], 'a'], ['[a](JaVaScRiPt:alert(1))', [], 'a'],
    ['[a](data:text/html,<script>alert(1)</script>)', [], 'a'], ['[a](vbscript:msgbox(1))', [], 'a'],
    ['[a](&#106;avascript:alert(1))', [], 'a'], ['[a](&#x6A;avascript:alert(1))', [], 'a'], ['[a](java&#115;cript:x)', [], 'a'],
    ['[a](%6Aavascript:alert(1))', [], 'a'], ['[a](\\javascript:alert(1))', [], 'a'], ['[a](//example.org)', [], 'a'],
    ['[a](/local)', [], 'a'], ['[a](ftp://example.org)', [], 'a'],
    ['javascript:alert(1)', [], 'javascript:alert(1)'], ['data:text/html,x', [], 'data:text/html,x'],
    ['[a](https:/v1/x)', [], 'a'], ['[a](https:evil.example)', [], 'a'], ['<javascript:alert(1)>', [], '<javascript:alert(1)>'],
  ]);
  assert.deepEqual(links('[a](HTTPS://example.org) [b](mailto:a@example.org) [c](?step=wind) https://example.org/x <https://example.org/y>'),
    ['HTTPS://example.org', 'mailto:a@example.org', '?step=wind', 'https://example.org/x', 'https://example.org/y']);
});

test('raw HTML, images and tables are words as written, never elements', () => {
  const source = '<b>bold</b><script>alert(1)</script>\n<img src=x onerror=alert(1)>\n![chart](https://example.org/c.png)\n| Light | Period |';
  assert.deepEqual(parseMarkdown(source), [{ type: 'paragraph', inlines: [
    { type: 'text', text: '<b>bold</b><script>alert(1)</script>' }, { type: 'break' }, { type: 'text', text: '<img src=x onerror=alert(1)>' },
    { type: 'break' }, { type: 'text', text: '![chart](https://example.org/c.png)' }, { type: 'break' }, { type: 'text', text: '| Light | Period |' },
  ] }]);
});

test('a source that is not text reads as nothing', () => {
  assert.deepEqual([parseMarkdown(undefined), parseMarkdown(null), markdownText(undefined), sourceSegments(null)], [[], [], '', []]);
});
