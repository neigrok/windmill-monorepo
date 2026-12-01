import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';

register('../../../jsxLoader.mjs', import.meta.url);

const React = (await import('react')).default;
const { renderToStaticMarkup } = await import('react-dom/server');
const { Answer, answerBlocks } = await import('../../../../src/products/roadmap/coach/Answer.jsx');

test('an answer is read as paragraphs and lists, each a block of its own, a heading a bold paragraph', () => {
  const text = 'Mostly. The jump is Sail solo.\nIt follows one triangle.\n\n## Do first\n- Read the wind\n- Tie a bowline\n1. Rig\n2) Launch\n\n\nThen sail.';
  assert.deepEqual(answerBlocks(text).map(({ list, lines }) => [list, lines]), [
    [null, ['Mostly. The jump is Sail solo.', 'It follows one triangle.']],
    [null, ['**Do first**']],
    ['bullets', ['Read the wind', 'Tie a bowline']],
    ['numbers', ['Rig', 'Launch']],
    [null, ['Then sail.']],
  ]);
});

test('a link to a step is a button where the room holds the step and words where it does not; a web link opens apart only under the room\'s rule; what is left unclosed stays as written', () => {
  const step = { canOpen: (id) => id === 'wind', open() {} };
  const drawn = (text) => renderToStaticMarkup(React.createElement(Answer, { text, step }));
  assert.deepEqual([
    drawn('Start with [Read the wind](?step=wind), then **[Sail solo](?step=gone)**.'),
    drawn('See the [scale](https://example.org/scale) and [this](javascript:alert(1)), `F3` or *more*.'),
    drawn('An answer still **arriv'),
    drawn('- one\n- two'),
    drawn('Try [this one](?step=%E0%A4%A) and [that](?step=%)'),
  ], [
    '<p class="st-coach-bubble st-coach-bubble--coach">Start with <button type="button" class="st-coach-step-link">Read the wind</button>, then <strong><span>Sail solo</span></strong>.</p>',
    '<p class="st-coach-bubble st-coach-bubble--coach">See the <a class="st-coach-web-link" href="https://example.org/scale" target="_blank" rel="noopener noreferrer">scale</a> and <span>this</span>), <code>F3</code> or <em>more</em>.</p>',
    '<p class="st-coach-bubble st-coach-bubble--coach">An answer still **arriv</p>',
    '<ul class="st-coach-bubble st-coach-bubble--coach st-coach-bubble--list"><li>one</li><li>two</li></ul>',
    '<p class="st-coach-bubble st-coach-bubble--coach">Try <span>this one</span> and <span>that</span></p>',
  ]);
});
