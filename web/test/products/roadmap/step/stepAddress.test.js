import test from 'node:test';
import assert from 'node:assert/strict';

import { navigationBrowser } from '../../../shell/navigationBrowser.mjs';
import { renderHook } from '../../gym/harness.mjs';
import { stepOf, hashWithStep, useStepAddress } from '../../../../src/products/roadmap/step/stepAddress.js';

test('stepOf — reads the step from the hash query, and nothing from a hash without one', () => {
  assert.deepEqual(
    [stepOf('#/app/sail?step=wind'), stepOf('#?step=a%20b'), stepOf('#/app/sail'), stepOf(''), stepOf('#/app/new?compose')],
    ['wind', 'a b', null, null, null],
  );
});

test('hashWithStep — sets or drops the step and keeps the route and every other parameter', () => {
  assert.deepEqual([
    hashWithStep('#/app/sail', 'wind'),
    hashWithStep('#/app/sail?step=wind', 'dock'),
    hashWithStep('#/app/sail?step=wind', null),
    hashWithStep('#/app/new?compose', 'a b'),
    hashWithStep('', 'wind'),
    hashWithStep('#?step=wind', null),
  ], [
    '#/app/sail?step=wind',
    '#/app/sail?step=dock',
    '#/app/sail',
    '#/app/new?compose&step=a%20b',
    '#?step=wind',
    '#',
  ]);
});

test('stepIsStale — only once this view’s own roadmap has loaded without the step', async () => {
  const { stepIsStale } = await import('../../../../src/products/roadmap/step/stepAddress.js');
  const { SkillTree } = await import('../../../../src/products/roadmap/model/SkillTree.js');
  const sail = new SkillTree({ id: 'sail', title: 'Learn to sail', nodes: [{ id: 'wind', label: 'Read the wind', prerequisites: [] }] });
  const asked = { loading: false, tree: sail, treeId: 'sail', stepId: 'gone' };
  assert.deepEqual([
    stepIsStale(asked),
    stepIsStale({ ...asked, loading: true }),
    stepIsStale({ ...asked, tree: null }),
    stepIsStale({ ...asked, treeId: 'sea' }),
    stepIsStale({ ...asked, stepId: 'wind' }),
    stepIsStale({ ...asked, stepId: null }),
  ], [true, false, false, false, false, false]);
});

test('useStepAddress — a step the URL already holds is reached by a link, or by going back where the room says so', (t) => {
  navigationBrowser(t, { href: '/#/app/t_year?step=sail' });
  const reached = (address) => ({ id: address.id, trail: address.trail, door: address.door });

  const linked = renderHook(t, () => useStepAddress());
  const returned = renderHook(t, () => useStepAddress('back'));

  assert.deepEqual(reached(linked.tree), { id: 'sail', trail: ['sail'], door: 'link' });
  assert.deepEqual(reached(returned.tree), { id: 'sail', trail: ['sail'], door: 'back' });
  linked.unmount();
  returned.unmount();
});

test('useStepAddress — a URL event that leaves the open step open keeps its door; one that lands on another step is going back', (t) => {
  const { nativeHash } = navigationBrowser(t, { href: '/#/app/t_year?step=sail' });
  const reached = (address) => ({ id: address.id, trail: address.trail, door: address.door });

  const linked = renderHook(t, () => useStepAddress());
  window.dispatchEvent(new Event('hashchange'));
  const afterItsOwnNavigation = reached(linked.tree);
  nativeHash('#/app/t_year?step=dock');

  assert.deepEqual([afterItsOwnNavigation, reached(linked.tree)], [
    { id: 'sail', trail: ['sail'], door: 'link' },
    { id: 'dock', trail: ['dock'], door: 'back' },
  ]);
  linked.unmount();
});

test('useStepAddress — under a page that stands on the room\'s address with a segment of its own the room reads no step, opens one on its own address, and reads the step again once Back returns to it', async (t) => {
  const { roomHashOf } = await import('../../../../src/products/roadmap/coach/coachAddress.js');
  const { nativeHash } = navigationBrowser(t, { href: '/#/app/t_year/coach?step=sail' });
  const hook = renderHook(t, () => useStepAddress('link', roomHashOf));
  const underThePage = hook.tree.id;
  await hook.tree.open('wind', 'link');
  const opened = { id: hook.tree.id, trail: hook.tree.trail, fromPage: hook.tree.fromPage, hash: window.location.hash, step: window.history.state.boardStep };
  nativeHash('#/app/t_year/coach');
  const underItAgain = hook.tree.id;
  nativeHash('#/app/t_year?step=sail');
  assert.deepEqual({ underThePage, opened, underItAgain, back: { id: hook.tree.id, fromPage: hook.tree.fromPage } }, {
    underThePage: null,
    opened: { id: 'wind', trail: ['wind'], fromPage: true, hash: '#/app/t_year?step=wind', step: { trail: ['wind'], pushed: 1, fromPage: true } },
    underItAgain: null, back: { id: 'sail', fromPage: false } });
  hook.unmount();
});

test('useStepAddress — a visit that began on such a page says so through every step of it, and closing it returns to the page with the page\'s own step as it was', async (t) => {
  const { roomHashOf } = await import('../../../../src/products/roadmap/coach/coachAddress.js');
  navigationBrowser(t, { href: '/#/app/t_year/coach?step=sail' });
  const hook = renderHook(t, () => useStepAddress('link', roomHashOf));
  await hook.tree.open('wind', 'link');
  await hook.tree.open('dock', 'step');
  const second = { id: hook.tree.id, trail: hook.tree.trail, fromPage: hook.tree.fromPage, step: window.history.state.boardStep };
  await hook.tree.close();
  assert.deepEqual({ second, closed: { id: hook.tree.id, hash: window.location.hash } }, {
    second: { id: 'dock', trail: ['wind', 'dock'], fromPage: true, step: { trail: ['wind', 'dock'], pushed: 2, fromPage: true } },
    closed: { id: null, hash: '#/app/t_year/coach?step=sail' } });
  hook.unmount();
});

test('step Back accepts its button event, walks indexed entries and retains the remaining trail', async (t) => {
  navigationBrowser(t, { href: '/#/app/t_year' });
  const hook = renderHook(t, () => useStepAddress());
  await hook.tree.open('sail', 'card');
  await hook.tree.open('wind', 'step');
  assert.deepEqual({ id: hook.tree.id, trail: hook.tree.trail, pushed: hook.tree.pushed }, { id: 'wind', trail: ['sail', 'wind'], pushed: 2 });
  await hook.tree.back({ type: 'click' });
  assert.deepEqual({ id: hook.tree.id, trail: hook.tree.trail, pushed: hook.tree.pushed }, { id: 'sail', trail: ['sail'], pushed: 1 });
  await hook.tree.close();
  assert.equal(hook.tree.id, null);
  assert.equal(window.location.hash, '#/app/t_year');
  hook.unmount();
});
