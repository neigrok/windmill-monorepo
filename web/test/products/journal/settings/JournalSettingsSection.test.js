// Settings · Journal over a real browser engine: what it offers before anything is pressed, signed out and signed in,
// and how an export it runs ends on the screen.

import test from 'node:test';
import assert from 'node:assert/strict';

import { emptyPage, savePage, SCOPE } from '../../../../src/products/journal/pages.js';
import { PageDocument } from '../../../../src/products/journal/domain/page.js';
import { heldReplicas } from '../../../platform/sync/face.js';
import { elementsOf, loadScreen, provideReplicas, renderHook, settle, textOf } from '../../gym/harness.mjs';
import { downloads, openJournal } from '../harness.mjs';

const day = '2026-09-27';

// The journal's browser, signed out or just signed in as `account`, whose pages are still to come, and the section drawn over it as
// the settings page draws it for that seat, its events and Sentry reports told to `told`; a `lapsed` seat is signed out over the
// account's replica.
async function section(t, { account = null, lapsed = false } = {}) {
  const phone = await openJournal(t, { day });
  const { engine } = phone;
  if (account) await phone.signIn(account);
  const seat = lapsed ? null : account;
  provideReplicas(t, heldReplicas('journal', engine, { signedIn: Boolean(seat), account: seat }));
  const { JournalSettingsSection } = await loadScreen('products/journal/settings/JournalSettingsSection.jsx');
  const write = (body) => savePage(engine, { ...emptyPage(day), document: new PageDocument({ body, mood: 3 }) });
  const told = { events: [], reports: [] };
  const track = (name, props) => told.events.push([name, props]);
  const report = (...args) => told.reports.push(args);
  const draw = () => {
    const view = renderHook(t, () => JournalSettingsSection({ id: 'journal', title: 'Journal', track, report }), { live: true, context: { account: seat && { id: seat } } });
    const content = () => elementsOf(view.tree.props.children);
    const button = () => content().find((element) => element.props.variant === 'secondary') ?? null;
    const exportRow = () => content().find((element) => element.type?.name === 'Row').props;
    return {
      title: () => view.tree.props.title,
      purpose: () => view.tree.props.purpose,
      // The export row's purpose line, which says there is nothing to export where the journal holds no page.
      words: () => [exportRow().description],
      button: () => button() && { label: textOf(button().props.children), disabled: button().props.disabled, busy: button().props.ariaBusy },
      // The line the export left in its row, and its tone.
      outcome: () => (exportRow().note ? [[textOf(exportRow().note.props.children), exportRow().note.props.tone]] : []),
      // A click, the first of a double click unless `detail` counts it further.
      press: (detail = 1) => button().props.onClick({ detail }),
      // Two clicks before the page draws the first one's: the same handler, twice.
      pressTwice: () => { const { onClick } = button().props; onClick({ detail: 1 }); onClick({ detail: 1 }); },
      redraw: () => view.redraw(),
    };
  };
  return { phone, write, draw, told };
}

test('signed out with nothing written, the section offers no export and says there is nothing to export', async (t) => {
  const { draw } = await section(t);
  const screen = draw();
  await settle();
  assert.deepEqual({ title: screen.title(), purpose: screen.purpose(), words: screen.words(), button: screen.button() },
    { title: 'Journal', purpose: 'The pages written in this browser.', words: ['No pages to export yet.'], button: null });
});

test('signed out, the export takes the browser\'s own pages, waits as Preparing… and says how many it wrote to which file', async (t) => {
  const { write, draw } = await section(t);
  await write('written on this browser');
  const files = downloads(t);
  const screen = draw();
  await settle();
  const atRest = { button: { label: 'Export pages', disabled: false, busy: false },
    words: ['One Markdown file, oldest page first.'] };
  assert.deepEqual({ button: screen.button(), words: screen.words() }, atRest);
  screen.press();
  assert.deepEqual({ button: screen.button(), words: screen.words() },
    { button: { label: 'Preparing…', disabled: true, busy: true }, words: atRest.words });
  await settle();
  assert.deepEqual({ button: screen.button(), outcome: screen.outcome() },
    { button: atRest.button, outcome: [['Exported 1 page to windmill-journal.md.', 'saved']] });
  assert.equal(await files[0].text(), '# Windmill journal\n\n## 2026-09-27\n\n_mood 3/10_\n\nwritten on this browser\n');
});

test('an export the browser refuses to hand over says it failed, under the button that is back', async (t) => {
  const { write, draw } = await section(t);
  await write('written on this browser');
  downloads(t);
  t.mock.method(URL, 'createObjectURL', () => { throw new DOMException('blocked', 'SecurityError'); });
  const screen = draw();
  await settle();
  screen.press();
  await settle();
  assert.deepEqual({ button: screen.button(), outcome: screen.outcome() }, {
    button: { label: 'Export pages', disabled: false, busy: false },
    outcome: [["Couldn't build your export just now — try again.", 'failed']],
  });
});

test('signed in, the export stands in today\'s words until the first pull says the account holds no page', async (t) => {
  const { phone, draw } = await section(t, { account: 'A' });
  const screen = draw();
  await settle();
  assert.deepEqual({ button: screen.button(), words: screen.words() }, {
    button: { label: 'Export pages', disabled: false, busy: false },
    words: ['One Markdown file, oldest page first.'],
  });
  await phone.hear();
  await settle();
  assert.deepEqual({ button: screen.button(), words: screen.words() }, { button: null, words: ['No pages to export yet.'] });
});

test('over an account\'s replica with no account settled, the section says the pages are the account\'s and its export tells signed_in', async (t) => {
  const { phone, draw, told } = await section(t, { account: 'A', lapsed: true });
  downloads(t);
  const screen = draw();
  await settle();
  assert.deepEqual({ button: screen.button(), words: screen.words() }, {
    button: { label: 'Export pages', disabled: false, busy: false },
    words: ['One Markdown file, oldest page first.'],
  });
  screen.press();
  await phone.hear();
  await settle();
  assert.deepEqual(told, { events: [['journal_export', { outcome: 'empty', seat: 'signed_in' }]], reports: [] });
});

test('a double click on Export pages exports once, its second click after the first export or during it', async (t) => {
  const { write, draw, told } = await section(t);
  await write('written on this browser');
  const files = downloads(t);
  const screen = draw();
  await settle();
  screen.press(1);
  await settle();
  screen.press(2);
  await settle();
  assert.deepEqual({ files: files.length, told }, { files: 1, told: { events: [['journal_export', { outcome: 'ok', seat: 'signed_out' }]], reports: [] } });
  screen.pressTwice();
  await settle();
  assert.deepEqual({ files: files.length, events: told.events.length }, { files: 2, events: 2 });
});

test('pages the section cannot count leave the export offered, and the count\'s failure is reported once', async (t) => {
  const { phone, write, draw, told } = await section(t);
  await write('written on this browser');
  await phone.engine.commit(SCOPE, [{ op: 'write', t: 'page', id: '2026-02-30', x: { body: { text: 'on no day', from: '' } } }]);
  const screen = draw();
  await settle();
  screen.redraw();
  await settle();
  assert.deepEqual({ button: screen.button(), words: screen.words() }, {
    button: { label: 'Export pages', disabled: false, busy: false },
    words: ['One Markdown file, oldest page first.'],
  });
  assert.deepEqual(told.reports.map(([kind, operation, stack, route, tags]) => [kind, operation, stack.startsWith('Error: page.id'), route, tags]),
    [['journal', 'journal-export', true, '/app/settings', { step: 'count' }]]);
  screen.press();
  await settle();
  assert.deepEqual({ outcome: screen.outcome(), events: told.events, steps: told.reports.map((report) => report[4].step) }, {
    outcome: [["Couldn't build your export just now — try again.", 'failed']],
    events: [['journal_export', { outcome: 'failed', seat: 'signed_out' }]],
    steps: ['count', 'pages'],
  });
});
