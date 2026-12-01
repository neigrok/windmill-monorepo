import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { catalogImports } from '../../../../scripts/catalogs.js';

const root = fileURLToPath(new URL('../../../../', import.meta.url));
const entry = `
import React, { useState } from 'react';
import { createRoot } from 'react-dom/client';
import '/src/styles/global.css';
import '/src/products/roadmap/skilltree.css';
import { StepDetail } from '/src/products/roadmap/step/StepDetail.jsx';
import { SkillTree } from '/src/products/roadmap/model/SkillTree.js';
import * as workspace from '/src/products/roadmap/model/NodeWorkspace.js';
const noop = () => {};
window.openWorkspace = (initial, history = []) => {
  function App() {
    const [space, setSpace] = useState(initial);
    const actions = {};
    for (const [action, operation] of Object.entries({ onAddSubtask: 'addSubtask', onToggleSubtask: 'toggleSubtask', onDeleteSubtask: 'deleteSubtask', onSetNote: 'setNote', onAddLink: 'addLink', onDeleteLink: 'deleteLink' })) {
      actions[action] = (id, value) => {
        (window.writes ??= []).push({ action, id, value });
        setSpace((current) => workspace[operation](current, value));
      };
    }
    window.space = space;
    window.replaceSpace = setSpace;
    return React.createElement('div', { style: { position: 'fixed', inset: 0 } }, React.createElement(StepDetail, {
      tree: new SkillTree({ id: 'sail', title: 'Learn to sail', nodes: [{ id: 'wind', label: 'Read the wind', prerequisites: [] }] }),
      completed: new Set(), completedAt: {}, address: { id: 'wind', trail: ['wind'], door: 'card' },
      breakpoint: innerWidth < 744 ? 'phone' : 'desktop', roadmapTitle: 'Learn to sail', editable: true,
      workspace: space, workspaceActions: actions, history,
      onOpenStep: noop, onBack: () => { window.closed = true; }, onClose: () => { window.closed = true; },
      onComplete: noop, onReset: noop, onRestore: noop, onOpenInGraph: noop, onViewBranch: noop, onEdit: noop,
    }));
  }
  createRoot(document.getElementById('root')).render(React.createElement(App));
};
window.entryReady = true;
`;
let server, browser, origin;
const ready = (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-step-workspace-test`,
    plugins: [catalogImports(), { name: 'step-workspace-test', enforce: 'pre',
      resolveId(id) {
        if (id === '/workspace-entry.js') return '\0workspace-entry';
        if (id.endsWith('/telemetry/beacon.js')) return '\0workspace-beacon';
      },
      load(id) {
        if (id === '\0workspace-entry') return entry;
        if (id === '\0workspace-beacon') return 'export function track(name, props) { (window.events ??= []).push({name, props}); } export function reportError() {} export function routeFamily(route) { return route; }';
      },
      configureServer(server) {
        server.middlewares.use('/workspace-test', (_request, response) => {
          response.setHeader('Content-Type', 'text/html');
          response.end('<!doctype html><meta name="viewport" content="width=device-width"><div id="root"></div><script type="module" src="/workspace-entry.js"></script>');
        });
      },
    }], optimizeDeps: { include: ['react', 'react-dom/client', 'lucide-react'] },
    server: { host: '127.0.0.1', port: 0, fs: { allow: [fileURLToPath(new URL('../../../../../', import.meta.url))] } } });
  await server.listen(0);
  origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  browser = await chromium.launch({ headless: true });
})();
after(async () => { try { await ready; } finally { await browser?.close(); await server?.close(); } });
const initial = { subtasks: [{ id: 'turn', label: 'Try a small turn', done: false }], note: 'Watch the telltales.\n\nEase the sail.', links: [{ id: 'guide', url: 'https://example.com', title: 'Wind guide', domain: 'example.com' }] };
async function open(width, space = initial, history = []) {
  await ready;
  const page = await browser.newPage({ viewport: { width, height: 900 } });
  await page.clock.install({ time: new Date('2026-11-03T12:00:00Z') });
  await page.clock.pauseAt(new Date('2026-11-03T12:00:01Z'));
  await page.goto(`${origin}/workspace-test`);
  await page.waitForFunction(() => window.entryReady);
  await page.evaluate(({ space, history }) => window.openWorkspace(space, history), { space, history });
  await page.locator('.st-step-section-links').getByRole('button', { name: /workspace/i }).click();
  return page;
}

async function selectText(writing, start, end) {
  await writing.evaluate((element, offsets) => {
    const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
    const nodes = [];
    while (walker.nextNode()) nodes.push(walker.currentNode);
    const locate = (offset, preferPrevious) => {
      for (const node of nodes) {
        if (offset < node.length || (offset === node.length && preferPrevious)) return { node, offset };
        offset -= node.length;
      }
      return { node: element, offset: element.childNodes.length };
    };
    const from = locate(offsets.start, offsets.start === offsets.end);
    const to = locate(offsets.end, true);
    const range = document.createRange();
    range.setStart(from.node, from.offset);
    range.setEnd(to.node, to.offset);
    window.getSelection().removeAllRanges();
    window.getSelection().addRange(range);
    element.dispatchEvent(new MouseEvent('mouseup', { bubbles: true }));
  }, { start, end });
}

for (const width of [390, 1024]) {
  test(`workspace ${width}: note draft Save once and focus returns to Edit`, async () => {
    const page = await open(width);
    try {
      await page.getByRole('button', { name: 'Edit', exact: true }).click();
      const editor = page.getByRole('textbox', { name: 'Note', exact: true });
      await editor.fill('A new note');
      await page.getByRole('button', { name: 'Save', exact: true }).click();
      await page.clock.runFor(20);
      await page.waitForFunction(() => document.activeElement?.textContent === 'Edit');
      assert.deepEqual(await page.evaluate(() => window.writes), [{ action: 'onSetNote', id: 'wind', value: 'A new note' }]);
      assert.equal(await page.locator('.st-board-workspace-note').textContent(), 'A new note');
      assert.equal(await page.evaluate(() => window.closed ?? false), false);
    } finally { await page.close(); }
  });

  test(`workspace ${width}: untouched rich notes survive selection and Save exactly`, async () => {
    const note = 'First **bold** and *italic*.\n\n- a\n- b\n\n[Guide](https://example.com) \uE000\uE001';
    const page = await open(width, { ...initial, note });
    try {
      await page.getByRole('button', { name: 'Edit', exact: true }).click();
      await page.getByRole('textbox', { name: 'Note', exact: true }).evaluate((element) => {
        const selection = window.getSelection();
        const range = document.createRange();
        range.selectNodeContents(element);
        selection.removeAllRanges();
        selection.addRange(range);
        element.dispatchEvent(new MouseEvent('mouseup', { bubbles: true }));
      });
      await page.getByRole('button', { name: 'Save', exact: true }).click();
      await page.clock.runFor(20);
      assert.deepEqual(await page.evaluate(() => window.writes ?? []), []);
      assert.equal(await page.evaluate(() => window.space.note), note);
      assert.deepEqual(await page.evaluate(() => window.events.filter((event) => event.name === 'roadmap_board_workspace')), []);
    } finally { await page.close(); }
  });

  test(`workspace ${width}: changed Cancel focuses and traps Discard above inert layers, then restores focus`, async () => {
    const page = await open(width);
    try {
      await page.getByRole('button', { name: 'Edit', exact: true }).click();
      await page.getByRole('textbox', { name: 'Note', exact: true }).fill('Changed');
      await page.getByRole('button', { name: 'Cancel', exact: true }).click();
      await page.getByRole('dialog', { name: 'Discard draft?' }).waitFor();
      await page.waitForFunction(() => document.activeElement?.matches('.st-board-discard'));
      assert.deepEqual(await page.evaluate(() => ({
        portal: document.querySelector('.st-board-composer-layer').parentElement === document.body,
        detailCovered: Boolean(document.querySelector('.st-board-step-layer').closest('[inert]')),
        cancelCovered: Boolean([...document.querySelectorAll('.st-board-note-editor button')].find((button) => button.textContent === 'Cancel').closest('[inert]')),
        sheetCovered: Boolean(document.querySelector('.st-board-discard').closest('[inert]')),
      })), { portal: true, detailCovered: true, cancelCovered: true, sheetCovered: false });
      await page.keyboard.press('Tab');
      assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Keep editing');
      await page.keyboard.press('Shift+Tab');
      assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Discard');
      await page.keyboard.press('Tab');
      assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Keep editing');
      await page.keyboard.press('Escape');
      await page.getByRole('dialog', { name: 'Discard draft?' }).waitFor({ state: 'hidden' });
      await page.clock.runFor(20);
      await page.waitForFunction(() => document.activeElement?.textContent === 'Cancel');
      assert.equal(await page.locator('.st-board-step-layer').evaluate((element) => Boolean(element.closest('[inert]'))), false);
      assert.equal(await page.evaluate(() => window.closed ?? false), false);
      await page.getByRole('button', { name: 'Cancel', exact: true }).click();
      await page.getByRole('button', { name: 'Keep editing', exact: true }).click();
      await page.clock.runFor(20);
      await page.waitForFunction(() => document.activeElement?.textContent === 'Cancel');
      await page.getByRole('button', { name: 'Cancel', exact: true }).click();
      await page.getByRole('button', { name: 'Discard', exact: true }).click();
      await page.locator('.st-board-workspace-note').waitFor();
      await page.clock.runFor(20);
      await page.waitForFunction(() => document.activeElement?.textContent === 'Edit');
      assert.equal(await page.locator('.st-board-step-layer').evaluate((element) => Boolean(element.closest('[inert]'))), false);
      assert.deepEqual(await page.evaluate(() => window.writes ?? []), []);
      assert.deepEqual(await page.evaluate(() => window.events.filter((event) => event.name === 'roadmap_board_workspace')), [{ name: 'roadmap_board_workspace', props: { action: 'noteDiscard' } }]);
    } finally { await page.close(); }
  });

  test(`workspace ${width}: personal link Text survives Apply and focus returns`, async () => {
    const page = await open(width);
    try {
      await page.getByRole('button', { name: 'Add link', exact: true }).click();
      await page.getByLabel('Text', { exact: true }).fill('My guide');
      await page.getByLabel('URL', { exact: true }).fill('javascript:alert(1)');
      assert.equal(await page.getByRole('button', { name: 'Apply' }).isDisabled(), true);
      await page.getByLabel('URL', { exact: true }).fill('https://www.example.org/guide');
      await page.getByRole('button', { name: 'Apply' }).click();
      await page.clock.runFor(20);
      await page.getByRole('link', { name: 'My guide' }).waitFor();
      await page.waitForFunction(() => document.activeElement?.hasAttribute('data-add-link'));
      assert.deepEqual(await page.evaluate(() => window.writes), [{ action: 'onAddLink', id: 'wind', value: { title: 'My guide', url: 'https://www.example.org/guide' } }]);
    } finally { await page.close(); }
  });
}

test('phone checklist toast stays in the page, Undo toggles back, expiry is six seconds', async () => {
  const page = await open(390);
  try {
    await page.locator('.st-board-step-checked-announcement').evaluate((element) => { window.announcement = element; });
    assert.equal(await page.locator('.st-board-step-checked-announcement').textContent(), '');
    await page.getByRole('checkbox', { name: 'Try a small turn' }).check();
    await page.locator('.st-board-step-checked').waitFor();
    assert.equal(await page.locator('.st-board-step-checked-announcement').textContent(), 'Try a small turn checked');
    assert.equal(await page.locator('.st-board-step-checked-announcement').evaluate((element) => element === window.announcement), true);
    assert.equal(await page.locator('.st-board-step-checked > svg').count(), 1);
    await page.locator('.st-board-step-checked').getByRole('button', { name: 'Undo' }).click();
    assert.equal(await page.getByRole('checkbox').isChecked(), false);
    await page.getByRole('checkbox').check();
    await page.clock.runFor(5999);
    assert.equal(await page.locator('.st-board-step-checked').count(), 1);
    await page.clock.runFor(1);
    await page.locator('.st-board-step-checked').waitFor({ state: 'hidden' });
    assert.deepEqual(await page.evaluate(() => window.writes.map((write) => write.action)), ['onToggleSubtask', 'onToggleSubtask', 'onToggleSubtask']);
  } finally { await page.close(); }
});

test('desktop never shows checked toast; deleted task cannot be undone', async () => {
  const page = await open(1024);
  try {
    await page.getByRole('checkbox').check();
    assert.equal(await page.locator('.st-board-step-checked').count(), 0);
    await page.mouse.move(0, 0);
    await page.evaluate(() => document.activeElement.blur());
    assert.equal(await page.getByRole('button', { name: 'Remove subtask' }).evaluate((element) => getComputedStyle(element).opacity), '0');
    await page.locator('.st-board-workspace-task').hover();
    assert.equal(await page.getByRole('button', { name: 'Remove subtask' }).evaluate((element) => getComputedStyle(element).opacity), '1');
    await page.getByRole('button', { name: 'Remove subtask' }).click();
    assert.equal(await page.getByRole('checkbox').count(), 0);
  } finally { await page.close(); }
});

test('empty and partial workspaces only offer missing types; History groups use shared day labels', async () => {
  const page = await open(390, { subtasks: [], note: '', links: [] }, [
    { id: 'today', nodeId: 'wind', actor: 'You', verb: 'renamed', label: 'Read the wind', at: Date.parse('2026-11-03T11:00:00Z') },
    { id: 'yesterday', nodeId: 'wind', actor: 'You', verb: 'added', label: 'Read the wind', at: Date.parse('2026-11-02T12:00:00Z') },
  ]);
  try {
    assert.equal(await page.getByText('Add something for this step.').count(), 1);
    assert.deepEqual(await page.locator('.st-board-workspace-missing button').allTextContents(), ['Add subtask', 'Add note', 'Add link']);
    await page.locator('.st-step-section-links').getByRole('button', { name: /history/i }).click();
    assert.deepEqual(await page.locator('.st-board-workspace-day').allTextContents(), ['Today', 'Yesterday']);
    assert.deepEqual(await page.locator('.st-board-workspace-event time').allTextContents(), ['1h', '1d']);
    assert.deepEqual(await page.locator('.st-board-workspace-event .st-event-obj').evaluateAll((labels) => labels.map((label) => ({
      text: label.textContent,
      decoration: getComputedStyle(label).textDecorationLine,
      matchesRowColor: getComputedStyle(label).color === getComputedStyle(label.closest('.st-board-workspace-event')).color,
      kindDots: label.querySelectorAll('i').length,
    }))), [
      { text: 'Read the wind', decoration: 'none', matchesRowColor: true, kindDots: 0 },
      { text: 'Read the wind', decoration: 'none', matchesRowColor: true, kindDots: 0 },
    ]);
  } finally { await page.close(); }
});

test('note formatting and link sheet edit only the draft, with Escape confined to the sheet', async () => {
  const page = await open(390, { ...initial, note: 'Watch wind' });
  try {
    await page.getByRole('button', { name: 'Edit', exact: true }).click();
    const writing = page.getByRole('textbox', { name: 'Note', exact: true });
    const select = (start, end) => selectText(writing, start, end);
    await select(0, 5);
    await page.getByRole('button', { name: 'Bold', exact: true }).click();
    assert.equal(await writing.locator('strong').textContent(), 'Watch');
    assert.deepEqual(await page.evaluate(() => window.writes ?? []), []);
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await page.clock.runFor(20);
    assert.equal(await page.evaluate(() => window.space.note), '**Watch** wind');
    await page.evaluate(() => window.replaceSpace({ ...window.space, note: 'Watch wind' }));
    await page.getByRole('button', { name: 'Edit', exact: true }).click();
    await select(6, 10);
    await page.getByRole('button', { name: 'Link', exact: true }).click();
    assert.equal(await page.getByLabel('Text', { exact: true }).inputValue(), 'wind');
    await page.keyboard.press('Escape');
    await page.getByLabel('URL', { exact: true }).waitFor({ state: 'hidden' });
    assert.equal(await page.evaluate(() => window.closed ?? false), false);
    await page.getByRole('button', { name: 'Link', exact: true }).click();
    await page.getByLabel('URL', { exact: true }).fill('https://example.org');
    await page.getByRole('button', { name: 'Apply' }).click();
    await page.clock.runFor(20);
    assert.equal(await writing.locator('a').getAttribute('href'), 'https://example.org');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await page.clock.runFor(20);
    assert.equal(await page.evaluate(() => window.space.note), 'Watch [wind](https://example.org)');
    await page.evaluate(() => window.replaceSpace({ ...window.space, note: 'one\ntwo' }));
    await page.getByRole('button', { name: 'Edit', exact: true }).click();
    await writing.evaluate((element) => {
      const range = document.createRange();
      range.selectNodeContents(element);
      window.getSelection().removeAllRanges();
      window.getSelection().addRange(range);
      element.dispatchEvent(new MouseEvent('mouseup', { bubbles: true }));
    });
    await page.getByRole('button', { name: 'List', exact: true }).click();
    assert.deepEqual(await writing.locator('li').allTextContents(), ['one', 'two']);
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await page.clock.runFor(20);
    assert.equal(await page.evaluate(() => window.space.note), '- one\n- two');
  } finally { await page.close(); }
});

test('phone Add note saves to its workspace Edit note opener and empty History is explicit', async () => {
  const page = await open(390, { subtasks: [], note: '', links: [] });
  try {
    await page.locator('.st-board-workspace-missing').getByRole('button', { name: 'Add note', exact: true }).click();
    await page.getByRole('textbox', { name: 'Note', exact: true }).fill('First note');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await page.clock.runFor(20);
    await page.waitForFunction(() => document.activeElement?.textContent === 'Edit' && Boolean(document.activeElement.closest('.st-board-workspace-note-heading')));
    await page.locator('.st-step-section-links').getByRole('button', { name: /history/i }).click();
    assert.equal(await page.locator('.st-board-workspace-empty-history').textContent(), 'No changes yet');
  } finally { await page.close(); }
});

for (const width of [390, 1024]) {
  test(`workspace ${width}: keyboard input preserves literal markers and every blank line from empty`, async () => {
    const page = await open(width, { subtasks: [], note: '', links: [] });
    try {
      await page.locator('.st-board-workspace-missing').getByRole('button', { name: 'Add note', exact: true }).click();
      await page.keyboard.type('first');
      await page.keyboard.press('Enter');
      await page.keyboard.type('second');
      await page.keyboard.press('Enter');
      await page.keyboard.press('Enter');
      await page.keyboard.type('*literal* 2*3');
      await page.keyboard.press('Shift+Enter');
      await page.keyboard.type('last');
      await page.getByRole('button', { name: 'Save', exact: true }).click();
      assert.deepEqual(await page.evaluate(() => window.writes), [{
        action: 'onSetNote', id: 'wind', value: 'first\nsecond\n\n*literal* 2*3\nlast',
      }]);
    } finally { await page.close(); }
  });

  test(`workspace ${width}: caret starts at source end and undo redo preserve untouched bytes`, async () => {
    const source = '\n[x](javascript:bad)\n\n  - item\n\n\n';
    const page = await open(width, { ...initial, note: source });
    try {
      await page.getByRole('button', { name: 'Edit', exact: true }).click();
      await page.keyboard.type('ab');
      await page.keyboard.press('ControlOrMeta+z');
      await page.keyboard.press('ControlOrMeta+Shift+z');
      await page.keyboard.press('Backspace');
      await page.getByRole('button', { name: 'Save', exact: true }).click();
      assert.equal(await page.evaluate(() => window.space.note), `${source}a`);
    } finally { await page.close(); }
  });
}

test('unmodified Save cannot overwrite a newer external note', async () => {
  const page = await open(390);
  try {
    await page.getByRole('button', { name: 'Edit', exact: true }).click();
    await page.evaluate(() => window.replaceSpace({ ...window.space, note: 'A newer remote note' }));
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    assert.equal(await page.evaluate(() => window.space.note), 'A newer remote note');
    assert.deepEqual(await page.evaluate(() => window.writes ?? []), []);
    assert.deepEqual(await page.evaluate(() => window.events.filter((event) => event.name === 'roadmap_board_workspace')), []);
  } finally { await page.close(); }
});

test('keyboard edits preserve unsafe URLs, list indentation and blank runs outside the selection', async () => {
  const source = '\n\nbefore [label](javascript:label) after\n\n\n  - item\n';
  const page = await open(1024, { ...initial, note: source });
  try {
    await page.getByRole('button', { name: 'Edit', exact: true }).click();
    const writing = page.getByRole('textbox', { name: 'Note', exact: true });
    await selectText(writing, 0, 6);
    await page.keyboard.type('first');
    await selectText(writing, 6, 11);
    await page.keyboard.type('name');
    await selectText(writing, 11, 16);
    await page.keyboard.type('last');
    await selectText(writing, 15, 19);
    await page.keyboard.type('task');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    assert.equal(await page.evaluate(() => window.space.note), '\n\nfirst [name](javascript:label) last\n\n\n  - task\n');
  } finally { await page.close(); }
});

for (const note of ['[same](javascript:same)', '[same](javascript:same) same']) {
  test(`keyboard Select All replaces all source syntax: ${note}`, async () => {
    const page = await open(1024, { ...initial, note });
    try {
      await page.getByRole('button', { name: 'Edit', exact: true }).click();
      await page.keyboard.press('ControlOrMeta+a');
      await page.keyboard.type('same');
      await page.getByRole('button', { name: 'Save', exact: true }).click();
      assert.equal(await page.evaluate(() => window.space.note), 'same');
    } finally { await page.close(); }
  });
}

for (const url of ['javascript:bad', 'https://example.org']) {
  for (const boundary of ['start', 'end']) {
    test(`Enter at ${boundary} of ${url} preserves the existing link source`, async () => {
      const source = `[label](${url})`;
      const page = await open(390, { ...initial, note: source });
      try {
        await page.getByRole('button', { name: 'Edit', exact: true }).click();
        const offset = boundary === 'start' ? 0 : 5;
        await selectText(page.getByRole('textbox', { name: 'Note', exact: true }), offset, offset);
        await page.keyboard.press('Enter');
        await page.getByRole('button', { name: 'Save', exact: true }).click();
        const expected = boundary === 'start' ? `\n${source}` : `${source}\n`;
        assert.equal(await page.evaluate(() => window.space.note), expected);
      } finally { await page.close(); }
    });
  }
}

test('paragraph input continues an indented list and exits its empty item', async () => {
  const page = await open(1024, { ...initial, note: '  - first' });
  try {
    await page.getByRole('button', { name: 'Edit', exact: true }).click();
    await page.keyboard.press('Enter');
    await page.keyboard.type('second');
    await page.keyboard.press('Enter');
    await page.keyboard.press('Enter');
    await page.keyboard.type('tail');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    assert.equal(await page.evaluate(() => window.space.note), '  - first\n  - second\n\ntail');
  } finally { await page.close(); }
});

test('Enter in a nested formatted link splits its source without exposing or duplicating its URL', async () => {
  const page = await open(1024, { ...initial, note: '**[label](javascript:bad)**' });
  try {
    await page.getByRole('button', { name: 'Edit', exact: true }).click();
    await selectText(page.getByRole('textbox', { name: 'Note', exact: true }), 2, 2);
    await page.keyboard.press('Enter');
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    assert.equal(await page.evaluate(() => window.space.note), '**[la](javascript:bad)**\n**[bel](javascript:bad)**');
  } finally { await page.close(); }
});

test('phone History heading wears the one text face', async () => {
  const page = await open(390);
  try {
    await page.locator('.st-step-section-links').getByRole('button', { name: /history/i }).click();
    const heading = page.locator('.st-step-history-section > h3');
    assert.equal(await heading.evaluate((element) => {
      const sample = document.createElement('span');
      sample.style.fontFamily = 'var(--font-text)';
      element.append(sample);
      const matches = getComputedStyle(element).fontFamily === getComputedStyle(sample).fontFamily;
      sample.remove();
      return matches;
    }), true);
  } finally { await page.close(); }
});
