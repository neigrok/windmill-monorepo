import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { register } from 'node:module';

register('../../../jsxLoader.mjs', import.meta.url);
const React = (await import('react')).default;
const { renderToStaticMarkup } = await import('react-dom/server');
const { Markdown, MarkdownBlock, useMarkdownText } = await import('../../../../src/products/roadmap/markdown/Markdown.jsx');
const { parseMarkdown } = await import('../../../../src/products/roadmap/markdown/markdown.js');

const drawn = (source, props = {}) => renderToStaticMarkup(React.createElement(Markdown, { source, ...props }));

test('every element of the subset draws as its own tag, under the root `md` with the host\'s class beside it', () => {
  const source = [
    'Plan a short passage.\nFix your position on it.', '# Tides', '### Lights',
    '**Depths** in metres, *drying heights*, _soundings_, ~~fathoms~~ and `Fl(2) 10s`.', '```\nQ(6)+LFl\n```',
    '- Hazards\n  - Rocks\n- Lights', '3. Take\n4. Plot', '- [ ] Apply', '1. One', '> Charts age.', '---',
    '[Chart symbols](https://example.org/chart-symbols) and https://example.org/tides',
  ].join('\n\n');
  assert.equal(drawn(source, { className: 'st-step-description' }), [
    '<div class="md st-step-description">',
    '<p>Plan a short passage.<br/>Fix your position on it.</p>',
    '<h3>Tides</h3>',
    '<h4>Lights</h4>',
    '<p><strong>Depths</strong> in metres, <em>drying heights</em>, <em>soundings</em>, <del>fathoms</del> and <code>Fl(2) 10s</code>.</p>',
    '<pre><code>Q(6)+LFl</code></pre>',
    '<ul><li>Hazards<ul><li>Rocks</li></ul></li><li>Lights</li></ul>',
    '<ol start="3"><li>Take</li><li>Plot</li></ol>',
    '<ul><li>[ ] Apply</li></ul>',
    '<ol><li>One</li></ol>',
    '<blockquote><p>Charts age.</p></blockquote>',
    '<hr/>',
    '<p><a href="https://example.org/chart-symbols" target="_blank" rel="noopener noreferrer">Chart symbols</a> and ',
    '<a href="https://example.org/tides" target="_blank" rel="noopener noreferrer">example.org/tides</a></p>',
    '</div>',
  ].join(''));
  assert.equal(drawn(''), '<div class="md"></div>');
});

test('an item\'s first words sit beside its marker, and what it holds after them is drawn as itself; a title is dropped and an angle address links', () => {
  assert.equal(drawn('1. **Rig**\n\n   Set the sails.\n\n   ```\n   a*b*c\n   ```\n2. [Launch](https://example.org/launch "Launch") <https://example.org/tide>'), [
    '<div class="md"><ol><li><strong>Rig</strong><p>Set the sails.</p><pre><code>a*b*c</code></pre></li>',
    '<li><a href="https://example.org/launch" target="_blank" rel="noopener noreferrer">Launch</a> ',
    '<a href="https://example.org/tide" target="_blank" rel="noopener noreferrer">example.org/tide</a></li></ol></div>',
  ].join(''));
});

test('a host reads a text\'s plain words through useMarkdownText', () => {
  const Plain = ({ source }) => React.createElement('span', null, useMarkdownText(source));
  assert.equal(renderToStaticMarkup(React.createElement(Plain, { source: '## Tides\nPlan **the passage** with [the chart](https://example.org/c).' })),
    '<span>Tides Plan the passage with the chart.</span>');
});

test('a block drawn apart is its own root, the host\'s frame before `md`, with the same elements and links as the whole text', () => {
  const step = { canOpen: (id) => id === 'wind', open() {} };
  const blocks = parseMarkdown('## Read the wind\n\n- Watch [the water](?step=wind)\n- Check [the flag](https://example.org/flag)');
  assert.deepEqual(blocks.map((block) => renderToStaticMarkup(React.createElement(MarkdownBlock, { block, step, className: 'st-coach-bubble' }))), [
    '<div class="st-coach-bubble md"><h3>Read the wind</h3></div>',
    '<div class="st-coach-bubble md"><ul><li>Watch <button type="button" class="md-step-link">the water</button></li>'
      + '<li>Check <a href="https://example.org/flag" target="_blank" rel="noopener noreferrer">the flag</a></li></ul></div>',
  ]);
  assert.equal(renderToStaticMarkup(React.createElement(MarkdownBlock, { block: { type: 'rule' } })), '<div class="md"><hr/></div>');
});

test('a link to a step is a button where the room holds the step and words where it does not, its id does not decode or no adapter is given; a web link opens apart only under the room\'s rule; what is left open stays as written', () => {
  const step = { canOpen: (id) => id === 'wind', open() {} };
  assert.deepEqual([
    drawn('Start with [Read the wind](?step=wind), then **[Sail solo](?step=gone)**.', { step }),
    drawn('Start with [Read the wind](?step=wind).'),
    drawn('Try [this one](?step=%E0%A4%A) and [that](?step=%)', { step }),
    drawn('See the [scale](https://example.org/scale) and [this](javascript:alert(1)), `F3` or *more*.', { step }),
    drawn('[unread](http://javascript:alert(1)) and [path](https:/v1/x)', { step }),
    drawn('An answer still **arriv', { step }),
  ], [
    '<div class="md"><p>Start with <button type="button" class="md-step-link">Read the wind</button>, then <strong>Sail solo</strong>.</p></div>',
    '<div class="md"><p>Start with Read the wind.</p></div>',
    '<div class="md"><p>Try this one and that</p></div>',
    '<div class="md"><p>See the <a href="https://example.org/scale" target="_blank" rel="noopener noreferrer">scale</a> and this, <code>F3</code> or <em>more</em>.</p></div>',
    '<div class="md"><p>unread and path</p></div>',
    '<div class="md"><p>An answer still **arriv</p></div>',
  ]);
});

test('raw HTML and every address the room does not open draw as words, and the renderer never sets HTML', () => {
  assert.equal(drawn('<b>bold</b> <img src=x onerror=alert(1)> [a](javascript:alert(1)) [b](data:text/html,x) [c](VBScript:x) [d](&#106;avascript:x) ![i](https://example.org/i.png)'),
    '<div class="md"><p>&lt;b&gt;bold&lt;/b&gt; &lt;img src=x onerror=alert(1)&gt; a b c d ![i](https://example.org/i.png)</p></div>');
  const renderer = readFileSync(new URL('../../../../src/products/roadmap/markdown/Markdown.jsx', import.meta.url), 'utf8');
  assert.equal(/dangerouslySetInnerHTML|innerHTML|createElement\(\s*[a-z]+\.type/.test(renderer), false);
});
