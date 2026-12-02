import test from 'node:test';
import assert from 'node:assert/strict';
import { register } from 'node:module';
import { ANONYMOUS_OWNER, LAPSED_SESSION } from '../../../../src/products/roadmap/copy.js';

register('../../../jsxLoader.mjs', import.meta.url);
const { renderToStaticMarkup } = await import('react-dom/server');
const { DeviceLine } = await import('../../../../src/products/roadmap/room/DeviceLine.jsx');

const chevron = '<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="lucide lucide-chevron-right" aria-hidden="true"><path d="m9 18 6-6-6-6"></path></svg>';

for (const [line, text] of [['anonymous', ANONYMOUS_OWNER], ['lapsed', LAPSED_SESSION]]) {
  test(`DeviceLine — the ${line} button has its complete name, a decorative chevron, and a sign-in action`, () => {
    const calls = [];
    const element = DeviceLine({ text, onSignIn: () => calls.push('sign-in') });
    assert.equal(renderToStaticMarkup(element), `<button type="button" class="board-device-line"><span>${text}</span>${chevron}</button>`);
    assert.deepEqual(calls, []);
    element.props.onClick();
    assert.deepEqual(calls, ['sign-in']);
  });
}
