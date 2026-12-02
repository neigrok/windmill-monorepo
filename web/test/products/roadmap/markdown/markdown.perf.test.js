import test from 'node:test';
import assert from 'node:assert/strict';
import { markdownText, parseMarkdown, sourceSegments } from '../../../../src/products/roadmap/markdown/markdown.js';

// A text of 16,000 code points, the description's and the note's limit, made of `unit` over and over.
const filled = (unit) => Array.from(unit.repeat(Math.ceil(16000 / Array.from(unit).length))).slice(0, 16000).join('');

// The median of five readings of the text's tree, after one to warm up.
function medianMs(source) {
  parseMarkdown(source);
  const timings = Array.from({ length: 5 }, () => {
    const started = performance.now();
    parseMarkdown(source);
    return performance.now() - started;
  }).sort((a, b) => a - b);
  return timings[2];
}

test('a 16,000-character description written in every mark reads in under 25 ms, the bound a shared CI runner holds', () => {
  const description = filled('## Tides\nPlan **the passage** with *care*, `Fl(2) 10s` and [the chart](https://example.org/c).\n- Rocks\n  - Wrecks\n> Checked\n\n');
  const median = medianMs(description);
  assert.ok(median < 25, `median ${median.toFixed(2)} ms`);
});

test('a 64,000-character line of backtick runs, each a new length left open, reads in under 25 ms: the runs are read once', () => {
  const runs = [];
  for (let length = 1; runs.join('').length < 64000; length += 1) runs.push(`${'`'.repeat(length)} `);
  const line = runs.join('').slice(0, 64000);
  const median = medianMs(line);
  assert.ok(median < 25, `median ${median.toFixed(2)} ms`);
});

test('no text of 16,000 code points reads in more than 25 ms, however its marks are stacked', () => {
  const adversarial = {
    'one run of stars': '*'.repeat(16000), 'open brackets': '['.repeat(16000), 'a 16,000-deep quote': '>'.repeat(16000),
    'spaced quotes': filled('> '), 'quote lines': filled('>\n'), 'stars and words': filled('*a'), 'words and lone stars': filled('a *'),
    'underscores': filled('_a'), 'tildes': filled('~~a'), 'backticks': filled('`a'),
    'backtick runs of every length': Array.from({ length: 200 }, (_, n) => `${'`'.repeat(n + 1)} `).join('').slice(0, 16000),
    'link openings': filled('[]('), 'unclosed link words': filled('[a'), 'image openings': filled('!['),
    'an address and closing parentheses': `https://a${')'.repeat(15991)}`, 'backslashes': '\\'.repeat(16000),
    'bullets': filled('- a\n'), 'nested bullets': filled('- a\n  - b\n    - c\n'), 'numbers': filled('1. a\n'),
    'hashes': '#'.repeat(16000), 'fences': filled('```\n'), 'openers left open': filled('**a '), 'alternating marks': filled('*_~~'),
    'marks nested deep': `${'*_'.repeat(3999)}x${'_*'.repeat(3999)}`, 'astral text': filled('😀*'),
  };
  for (const [name, source] of Object.entries(adversarial)) {
    assert.equal(Array.from(source).length <= 16001, true, name);
    assert.equal(sourceSegments(source).map((segment) => segment.text).join(''), source, name);
    assert.equal(typeof markdownText(source), 'string', name);
    const median = medianMs(source);
    assert.ok(median < 25, `${name}: median ${median.toFixed(2)} ms`);
  }
});
