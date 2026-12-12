import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { catalogImports } from '../../../../scripts/catalogs.js';

const root = fileURLToPath(new URL('../../../../', import.meta.url));
const entry = `
import React, { useEffect, useMemo, useState } from 'react';
import { createRoot } from 'react-dom/client';
import '/src/styles/global.css';
import { StepDetail } from '/src/products/roadmap/step/StepDetail.jsx';
import { SkillTree } from '/src/products/roadmap/model/SkillTree.js';
import { Openings } from '/src/products/roadmap/model/Opening.js';
import { TreeDoor } from '/src/products/roadmap/room/useTreeVisit.js';

const noop = () => {};
const call = (line) => (window.calls ??= []).push(line);
const bandOf = (width) => (width < 744 ? 'phone' : width < 1024 ? 'tablet' : 'desktop');

// My year with the step Learn to sail open. \`holder\` hands the step its tree acts among the trees of \`place\`; \`facts\` is
// what a read would answer of each tree once a pointer is read, and a tree it lacks stays unread.
window.openStep = ({ steps, completed, opens = {}, facts = {}, holder = true, place = 'account', signedIn = true, editable = true, rows = [], cards = {}, step = 'sail' }) => {
  window.rows = rows;
  window.cards = cards;
  function App() {
    const [nodes, setNodes] = useState(steps);
    const [read, setRead] = useState(opens);
    const [open, setOpen] = useState(true);
    const [where, setWhere] = useState(place);
    window.setPlace = setWhere;
    const [breakpoint, setBreakpoint] = useState(() => bandOf(window.innerWidth));
    useEffect(() => {
      const follow = () => setBreakpoint(bandOf(window.innerWidth));
      window.addEventListener('resize', follow);
      return () => window.removeEventListener('resize', follow);
    }, []);
    const tree = useMemo(() => new SkillTree(Openings.fromWire(read).onto({ id: 't_year', title: 'My year', nodes }, { joined: true })), [nodes, read]);
    const marks = useMemo(() => new Set(completed), []);
    const treeActs = holder ? {
      view: 'board',
      trees: {
        place: where,
        signedIn,
        openable: async (from) => {
          call('list ' + from);
          if (window.listFails > 0) {
            window.listFails -= 1;
            return { rows: [], authoritative: false };
          }
          return { rows: window.rows, authoritative: true };
        },
        read: async (id) => {
          call('read ' + id);
          const card = window.cards[id];
          if (card === 'unread') throw Object.assign(new Error('unread'), { status: 0 });
          return card ?? null;
        },
      },
      set: (id, chosen) => {
        const treeId = chosen?.id ?? '';
        call('set ' + id + ' ' + (treeId || 'none') + (chosen?.parent ? ' subtree' : ''));
        if (window.setRefused) return { ok: false };
        setNodes((current) => current.map((node) => (node.id === id ? { ...node, opens: treeId || undefined } : node)));
        setRead((current) => {
          const { [id]: gone, ...rest } = current;
          return treeId && facts[treeId] ? { ...rest, [id]: { treeId, ...facts[treeId] } } : rest;
        });
        return { ok: true };
      },
    } : null;
    return React.createElement('div', { style: { position: 'fixed', inset: 0 } },
      React.createElement('button', { id: 'beneath' }, 'Beneath'),
      open && React.createElement(TreeDoor.Provider, { value: (id, door) => call('tree ' + id + ' ' + door) }, React.createElement(StepDetail, {
        tree, completed: marks, completedAt: {}, address: { id: step, trail: [step], door: 'card' }, breakpoint, roadmapTitle: 'My year',
        editable, deletable: true, stepLink: null, workspace: { subtasks: [], note: '', links: [] },
        workspaceActions: { onToggleSubtask: noop, onAddSubtask: noop, onEditSubtask: noop, onDeleteSubtask: noop, onSetNote: noop, onAddLink: noop, onDeleteLink: noop },
        history: [], onEdit: editable ? noop : undefined, onOpenStep: noop, onBack: () => { call('back'); setOpen(false); },
        onClose: () => { call('close'); setOpen(false); }, onComplete: noop, onReset: noop, onRestore: noop, onOpenInGraph: null, onViewBranch: noop,
        onDelete: noop, onNotify: noop, treeActs,
      })));
  }
  createRoot(document.getElementById('root')).render(React.createElement(App));
};
window.entryReady = true;
`;

let server, browser, origin;
let ready;
function start() {
  ready ??= (async () => {
    server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-tree-picker-test`,
      plugins: [catalogImports(), { name: 'tree-picker-test', enforce: 'pre',
        resolveId(id) {
          if (id === '/tree-picker-entry.js') return '\0tree-picker-entry';
          if (id.endsWith('/telemetry/beacon.js')) return '\0tree-picker-beacon';
          if (id.endsWith('/telemetry/sentry.js')) return '\0tree-picker-sentry';
        },
        load(id) {
          if (id === '\0tree-picker-entry') return entry;
          if (id === '\0tree-picker-beacon') {
            return 'export function track(name, props) { (window.events ??= []).push(`${name} ${JSON.stringify(props)}`); }\n'
              + 'export function reportError() {}\nexport function routeFamily(route) { return route; }';
          }
          if (id === '\0tree-picker-sentry') {
            return 'export function captureError(kind, operation, stack, route, tags) { (window.reports ??= []).push(`${operation} ${JSON.stringify(tags)}`); }';
          }
        },
        configureServer(server) {
          server.middlewares.use('/tree-picker-test', (_request, response) => {
            response.setHeader('Content-Type', 'text/html');
            response.end('<!doctype html><meta name="viewport" content="width=device-width"><title>Tree picker test</title><div id="root"></div><script type="module" src="/tree-picker-entry.js"></script>');
          });
        },
      }], optimizeDeps: { include: ['react', 'react-dom/client', 'lucide-react'] },
      server: { host: '127.0.0.1', port: 0, fs: { allow: [fileURLToPath(new URL('../../../../../', import.meta.url))] } } });
    await server.listen(0);
    origin = `http://127.0.0.1:${server.httpServer.address().port}`;
    browser = await chromium.launch({ headless: true });
  })();
  return ready;
}
after(async () => {
  try { await ready; } finally { await browser?.close(); await server?.close(); }
});

const DESKTOP = { width: 1440, height: 960 };
const PHONE = { width: 390, height: 844 };
const myYear = (sail = {}) => [
  { id: 'plan', label: 'Plan the year', prerequisites: [], color: 'gold' },
  { id: 'sail', label: 'Learn to sail', prerequisites: ['plan'], color: 'sky', ...sail },
  { id: 'coast', label: 'Sail the coast', prerequisites: ['sail'], color: 'sky' },
  { id: 'maya', label: 'Take Maya sailing', prerequisites: ['sail'], color: 'gold' },
];
// The person's trees as the device's copy lists what a step of My year may open: My year itself among them, as a loop.
const topTree = (id, title, done, total, loops = false) => ({ id, title, parent: null, depth: 0, done, total, loops });
const ownTrees = () => [
  topTree('t_sail', 'Learn to sail', 3, 8),
  topTree('t_7ead000000000002', 'Reading list', 12, 12),
  topTree('t_year', 'My year', 3, 6, true),
  topTree('t_empty', '  ', 0, 0),
];
const FACTS = {
  t_sail: { title: 'Learn to sail', state: 'open', done: 3, total: 8, loop: false },
  t_7ead000000000002: { title: 'Reading list', state: 'complete', done: 12, total: 12, loop: false },
};
const opened = (treeId) => ({ sail: { treeId, ...FACTS[treeId] } });

async function openStep(viewport, options, errors) {
  await start();
  const context = await browser.newContext({ viewport, hasTouch: viewport === PHONE });
  const page = await context.newPage();
  page.on('pageerror', (error) => errors.push(error.message));
  page.on('console', (message) => { if (message.type() === 'error') errors.push(message.text()); });
  await page.goto(`${origin}/tree-picker-test`);
  await page.waitForFunction(() => window.entryReady);
  await page.evaluate((given) => window.openStep(given), { steps: myYear(), completed: ['plan', 'sail'], rows: ownTrees(), facts: FACTS, ...options });
  await page.locator('.st-board-step-layer article').first().waitFor();
  return page;
}

const calls = (page) => page.evaluate(() => window.calls ?? []);
const events = (page) => page.evaluate(() => (window.events ?? []).filter((line) => line.startsWith('roadmap_tree_attach')));
const reports = (page) => page.evaluate(() => window.reports ?? []);
const focused = (page) => page.evaluate(() => document.activeElement.getAttribute('aria-label') ?? document.activeElement.textContent.trim().slice(0, 40));
// The tree a step opens as its page says it: the meta line's count, the step's verb, and the tree's rows in ⋯.
const treeSection = async (page) => {
  const parts = await page.evaluate(() => ({
    count: document.querySelector('.st-step-count')?.textContent ?? null,
    verb: document.querySelector('.st-step-verb')?.textContent ?? null,
  }));
  const more = page.getByRole('button', { name: 'More', exact: true });
  if (await more.count() === 0) return { ...parts, menu: null };
  await more.click();
  const menu = (await page.getByRole('menuitem').allTextContents()).filter((item) => /tree/i.test(item));
  await page.keyboard.press('Escape');
  await page.getByRole('menu').waitFor({ state: 'detached' });
  return { ...parts, menu };
};
const treeMenu = async (page, item) => {
  await page.getByRole('button', { name: 'More', exact: true }).click();
  await page.getByRole('menuitem', { name: item, exact: true }).click();
};
const picker = (page) => page.evaluate(() => {
  const region = document.querySelector('.st-board-tree-picker');
  if (!region) return null;
  const text = (selector) => [...region.querySelectorAll(selector)].map((node) => node.textContent);
  // A row as it reads: indented by its depth, its chevron open or shut, chosen or not, its count, and the note of a loop.
  const row = (radio) => {
    const item = radio.closest('.st-tree-picker-item');
    const disclosure = item.querySelector('button.st-tree-picker-disclosure');
    const chevron = disclosure ? `${disclosure.getAttribute('aria-expanded') === 'true' ? '▾' : '▸'} ` : '';
    const note = item.querySelector('.st-tree-picker-note')?.textContent;
    return `${'  '.repeat(Number(item.style.getPropertyValue('--st-tree-depth') || 0))}${chevron}${radio.getAttribute('aria-checked') === 'true' ? '●' : '○'} `
      + `${radio.querySelector('.st-tree-picker-name').textContent} · ${radio.querySelector('.st-tree-picker-count').textContent}`
      + `${note ? ` · ${note}` : ''}${item.classList.contains('is-blocked') ? ' · blocked' : ''}`;
  };
  return {
    title: region.querySelector('h2').textContent,
    context: region.querySelector('.st-board-picker-context').textContent,
    rows: [...region.querySelectorAll('[role="radio"]')].map(row),
    lines: text('.st-board-tree-picker-line'),
    said: text('.st-board-picker-empty h3, .st-board-picker-empty p, .st-board-tree-picker-unread p'),
    fork: text('.st-board-tree-picker-fork'),
    commit: [...region.querySelectorAll('.st-board-picker-actions .st-board-step-action--primary')].map((button) => `${button.textContent}${button.disabled ? ' (disabled)' : ''}`),
  };
});
const attachATree = (page) => treeMenu(page, 'Attach a tree');
const listed = (page) => page.locator('.st-board-tree-picker [role="radio"]').first().waitFor();
const SAIL_ROWS = ['○ Learn to sail · 3 of 8 done', '○ Reading list · 12 of 12 done', '○ My year · 3 of 6 done · This tree', '○ Untitled roadmap · No steps'];
const FORK_LINE = ['Someone else’s roadmap? Fork it first — the copy is yours.'];

for (const viewport of [DESKTOP, PHONE]) {
  const band = viewport === PHONE ? 'phone' : 'desktop';

  test(`${band}: the holder’s ordinary step offers Attach a tree in ⋯; its picker lists their other trees, one choice, and Attach sets the tree`, async () => {
    const errors = [];
    const page = await openStep(viewport, {}, errors);
    assert.deepEqual(await treeSection(page), { count: null, verb: 'Reset', menu: ['Attach a tree'] });

    await attachATree(page);
    await listed(page);
    assert.deepEqual(await picker(page), {
      title: 'Attach a tree', context: 'For Learn to sail · 4 trees', rows: SAIL_ROWS,
      lines: ['Your Done mark is set aside while it opens a tree, so 2 steps lock again.'], said: [], fork: FORK_LINE, commit: ['Attach (disabled)'],
    });
    assert.equal(await page.getByRole('dialog', { name: 'Attach a tree' }).count(), 1);
    assert.equal(await page.evaluate(() => document.activeElement.getAttribute('aria-label') ?? document.activeElement.className), band === 'phone'
      ? 'st-board-picker st-board-tree-picker st-board-picker--phone' : 'Find a tree');

    await page.getByRole('radio', { name: /Reading list/ }).click();
    assert.deepEqual((await picker(page)).lines, ['Your Done mark is set aside while it opens a tree.'], 'a complete tree keeps the step done');
    await page.getByRole('radio', { name: /My year/ }).click({ force: true });
    assert.deepEqual((await picker(page)).rows[2], '○ My year · 3 of 6 done · This tree', 'the tree the step stands in takes no choice');
    assert.equal(await page.getByRole('radio', { name: /My year/ }).evaluate((radio) => document.getElementById(radio.getAttribute('aria-describedby')).textContent), 'This tree');
    await page.getByRole('radio', { name: /Learn to sail/ }).click();
    assert.deepEqual({ rows: (await picker(page)).rows, commit: (await picker(page)).commit, lines: (await picker(page)).lines }, {
      rows: ['● Learn to sail · 3 of 8 done', '○ Reading list · 12 of 12 done', '○ My year · 3 of 6 done · This tree', '○ Untitled roadmap · No steps'], commit: ['Attach'],
      lines: ['Your Done mark is set aside while it opens a tree, so 2 steps lock again.'],
    });

    await page.getByRole('button', { name: 'Attach', exact: true }).click();
    await page.locator('.st-board-tree-picker').waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement.getAttribute('aria-label') === 'More');
    assert.deepEqual(await treeSection(page), { count: '3 of 8 done', verb: 'Open tree', menu: ['Change tree', 'Detach tree'] });
    assert.deepEqual(await calls(page), ['list t_year', 'set sail t_sail']);
    assert.deepEqual(await events(page), [`roadmap_tree_attach {"step":"open","band":"${band}","view":"board","place":"account"}`]);
    assert.deepEqual(errors, []);
    await page.context().close();
  });

  test(`${band}: Escape, Cancel and a press beside the modal leave the picker before the step, and focus returns to ⋯`, async () => {
    const errors = [];
    const page = await openStep(viewport, {}, errors);

    await attachATree(page);
    await listed(page);
    await page.keyboard.press('Escape');
    await page.locator('.st-board-tree-picker').waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement.getAttribute('aria-label') === 'More');
    assert.equal(await page.locator('.st-board-step-layer').count(), 1);

    await attachATree(page);
    await listed(page);
    await page.getByRole('button', { name: band === 'phone' ? 'Cancel' : 'Back to Learn to sail' }).click();
    await page.locator('.st-board-tree-picker').waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement.getAttribute('aria-label') === 'More');
    if (band === 'desktop') {
      await attachATree(page);
      await listed(page);
      await page.getByRole('button', { name: 'Cancel', exact: true }).click();
      await page.locator('.st-board-tree-picker').waitFor({ state: 'detached' });
      await attachATree(page);
      await listed(page);
      await page.mouse.click(20, 400);
      await page.locator('.st-board-tree-picker').waitFor({ state: 'detached' });
      await page.waitForFunction(() => document.activeElement.getAttribute('aria-label') === 'More');
      assert.equal(await page.locator('.st-board-step-layer').count(), 1);
    }
    assert.deepEqual((await calls(page)).filter((line) => line !== 'list t_year'), []);

    await page.keyboard.press('Escape');
    await page.locator('.st-board-step-layer').waitFor({ state: 'detached' });
    assert.deepEqual((await calls(page)).at(-1), 'close');
    assert.deepEqual(errors, []);
    await page.context().close();
  });

  test(`${band}: ⋯ changes the tree from the picker with the current one chosen, and detaches with nothing asked`, async () => {
    const errors = [];
    const page = await openStep(viewport, { steps: myYear({ opens: 't_sail' }), opens: opened('t_sail') }, errors);
    assert.deepEqual(await treeSection(page), { count: '3 of 8 done', verb: 'Open tree', menu: ['Change tree', 'Detach tree'] });

    await treeMenu(page, 'Change tree');
    await listed(page);
    assert.deepEqual({ rows: (await picker(page)).rows, commit: (await picker(page)).commit, lines: (await picker(page)).lines }, {
      rows: ['● Learn to sail · 3 of 8 done', '○ Reading list · 12 of 12 done', '○ My year · 3 of 6 done · This tree', '○ Untitled roadmap · No steps'], commit: ['Attach (disabled)'],
      lines: ['Your Done mark is set aside while it opens a tree.'],
    });
    await page.getByRole('radio', { name: /Reading list/ }).click();
    await page.getByRole('button', { name: 'Attach', exact: true }).click();
    await page.locator('.st-board-tree-picker').waitFor({ state: 'detached' });
    assert.equal((await treeSection(page)).count, '12 of 12 done');

    await treeMenu(page, 'Detach tree');
    await page.waitForFunction(() => document.activeElement.getAttribute('aria-label') === 'More');
    assert.deepEqual(await treeSection(page), { count: null, verb: 'Reset', menu: ['Attach a tree'] });
    assert.deepEqual(await calls(page), ['list t_year', 'set sail t_7ead000000000002', 'set sail none']);
    assert.deepEqual(await events(page), [`roadmap_tree_attach {"step":"open","band":"${band}","view":"board","place":"account"}`]);
    assert.deepEqual(errors, []);
    await page.context().close();
  });

  test(`${band}: a pasted address of the person’s own tree selects its row; one they can only read is the blocked row, forked first, and the copy is then theirs to choose`, async () => {
    const errors = [];
    const card = { id: 't_7eef000000000004', title: 'Reefing course', author: null, steps: 4, mine: false };
    const page = await openStep(viewport, { cards: { t_7eef000000000004: card } }, errors);
    await page.route('**/v1/trees/t_7eef000000000004/fork', async (route) => {
      await page.evaluate(() => { window.rows = [{ id: 't_c09e000000000006', title: 'Reefing course', parent: null, depth: 0, done: 0, total: 4, loops: false }, ...window.rows]; });
      await route.fulfill({ status: 200, contentType: 'application/json', headers: { 'access-control-allow-origin': origin, 'access-control-allow-credentials': 'true' }, body: JSON.stringify({ data: { id: 't_c09e000000000006' } }) });
    });
    await attachATree(page);
    await listed(page);

    await page.getByLabel('Find a tree').fill(`${origin}/#/app/t_7ead000000000002`);
    assert.deepEqual({ context: (await picker(page)).context, rows: (await picker(page)).rows, commit: (await picker(page)).commit },
      { context: 'For Learn to sail · 1 match', rows: ['● Reading list · 12 of 12 done'], commit: ['Attach'] });
    await page.waitForTimeout(400);

    await page.getByLabel('Find a tree').fill(`${origin}/t/t_7eef000000000004`);
    await page.locator('.st-board-tree-picker .is-blocked').waitFor();
    assert.deepEqual(await picker(page), {
      title: 'Attach a tree', context: 'For Learn to sail · 1 match', rows: ['○ Reefing course · Someone else’s · you can read it · blocked'],
      lines: ['Steps open only your own trees. Fork this, then choose the copy.'], said: [], fork: [], commit: ['Fork tree'],
    });

    await page.getByRole('button', { name: 'Fork tree' }).click();
    await page.getByRole('dialog', { name: 'Make it yours' }).getByRole('button', { name: 'Fork this tree' }).click();
    await page.locator('.st-board-tree-picker .is-blocked').waitFor({ state: 'detached' });
    await listed(page);
    assert.deepEqual(await picker(page), {
      title: 'Attach a tree', context: 'For Learn to sail · 5 trees', rows: ['○ Reefing course · 0 of 4 done', '○ Learn to sail · 3 of 8 done', '● Reading list · 12 of 12 done', '○ My year · 3 of 6 done · This tree', '○ Untitled roadmap · No steps'],
      lines: ['Your Done mark is set aside while it opens a tree.'], said: [], fork: FORK_LINE, commit: ['Attach'],
    });
    assert.equal(await page.getByLabel('Find a tree').inputValue(), '');
    assert.deepEqual((await calls(page)).filter((line) => line.startsWith('set')), [], 'Fork attaches nothing by itself');
    assert.deepEqual(await events(page), [
      `roadmap_tree_attach {"step":"open","band":"${band}","view":"board","place":"account"}`,
      `roadmap_tree_attach {"step":"paste","outcome":"own","band":"${band}","view":"board","place":"account"}`,
      `roadmap_tree_attach {"step":"paste","outcome":"readable","band":"${band}","view":"board","place":"account"}`,
      `roadmap_tree_attach {"step":"fork","band":"${band}","view":"board","place":"account"}`,
    ]);
    assert.deepEqual(await reports(page), []);
    assert.deepEqual(errors, []);
    await page.context().close();
  });
}

// My year as a subtree of My life, with subtrees of its own, and the trees around it: what a step of My year may open, the
// trees it is reached from among them, as loops (58.01–58.04).
const nestedTrees = () => [
  topTree('t_life', 'My life', 1, 2, true),
  { id: 't_year', title: 'My year', parent: { tree: 't_life', step: 'year' }, depth: 1, done: 3, total: 6, loops: true },
  { id: 't_rig', title: 'Rig the boat', parent: { tree: 't_year', step: 'coast' }, depth: 2, done: 2, total: 5, loops: false },
  { id: 't_trip', title: 'Plan a coast trip', parent: { tree: 't_year', step: 'maya' }, depth: 2, done: 0, total: 0, loops: false },
  topTree('t_holidays', 'Holidays', 0, 3, true),
  topTree('t_work', 'Work', 1, 5),
  { id: 't_budget', title: 'Sail training budget', parent: { tree: 't_work', step: 'budget' }, depth: 1, done: 1, total: 3, loops: false },
  topTree('t_read', 'Reading list', 12, 12),
];

for (const viewport of [DESKTOP, PHONE]) {
  const band = viewport === PHONE ? 'phone' : 'desktop';

  test(`${band}: the picker folds each tree’s subtrees under a chevron, dims the trees that would close a loop with how, keeps their subtrees choosable and attaches a subtree`, async () => {
    const errors = [];
    const page = await openStep(viewport, { rows: nestedTrees(), completed: ['plan'] }, errors);
    await attachATree(page);
    await listed(page);
    const chevron = (title) => page.getByRole('button', { name: `Subtrees of ${title}`, exact: true });

    assert.deepEqual({ context: (await picker(page)).context, rows: (await picker(page)).rows, size: (await chevron('My life').boundingBox()).width }, {
      context: 'For Learn to sail · 4 trees',
      rows: ['▸ ○ My life · 1 of 2 done · Holds this tree', '○ Holidays · 0 of 3 done · Opens this tree', '▸ ○ Work · 1 of 5 done', '○ Reading list · 12 of 12 done'],
      size: band === 'phone' ? 44 : 24,
    });
    await chevron('My life').click();
    await chevron('My year').click();
    await page.getByRole('radio', { name: /Holidays/ }).click({ force: true });
    assert.deepEqual({ rows: (await picker(page)).rows, marks: await page.locator('.st-tree-picker-mark').count(), commit: (await picker(page)).commit }, {
      rows: ['▾ ○ My life · 1 of 2 done · Holds this tree', '  ▾ ○ My year · 3 of 6 done · This tree', '    ○ Rig the boat · 2 of 5 done',
        '    ○ Plan a coast trip · No steps yet', '○ Holidays · 0 of 3 done · Opens this tree', '▸ ○ Work · 1 of 5 done', '○ Reading list · 12 of 12 done'],
      marks: 3, commit: ['Attach (disabled)'],
    }, 'a dimmed tree opens to its subtrees and takes no choice');

    await page.getByRole('radio', { name: /Rig the boat/ }).click();
    await page.getByRole('radio', { name: /Work/ }).focus();
    await page.keyboard.press('ArrowRight');
    assert.deepEqual((await picker(page)).rows.slice(-3), ['▾ ○ Work · 1 of 5 done', '  ○ Sail training budget · 1 of 3 done', '○ Reading list · 12 of 12 done'], '→ opens a tree');
    await page.keyboard.press('ArrowLeft');
    assert.deepEqual((await picker(page)).rows.slice(-2), ['▸ ○ Work · 1 of 5 done', '○ Reading list · 12 of 12 done'], '← closes it');

    await page.getByLabel('Find a tree').fill('boat');
    assert.deepEqual({ context: (await picker(page)).context, rows: (await picker(page)).rows }, { context: 'For Learn to sail · 1 match',
      rows: ['▾ ○ My life · 1 of 2 done · Holds this tree', '  ▾ ○ My year · 3 of 6 done · This tree', '    ● Rig the boat · 2 of 5 done'] });
    await page.getByLabel('Find a tree').fill('budget');
    assert.deepEqual((await picker(page)).rows, ['▾ ○ Work · 1 of 5 done', '  ○ Sail training budget · 1 of 3 done']);
    await page.getByLabel('Find a tree').fill('');
    assert.deepEqual((await picker(page)).rows.slice(0, 3), ['▾ ○ My life · 1 of 2 done · Holds this tree', '  ▾ ○ My year · 3 of 6 done · This tree', '    ● Rig the boat · 2 of 5 done'],
      'the list opens again to the tree chosen');

    await page.getByRole('button', { name: 'Attach', exact: true }).click();
    await page.locator('.st-board-tree-picker').waitFor({ state: 'detached' });
    assert.deepEqual(await calls(page), ['list t_year', 'set sail t_rig subtree']);
    assert.deepEqual(errors, []);
    await page.context().close();
  });
}

for (const viewport of [DESKTOP, PHONE]) {
  const band = viewport === PHONE ? 'phone' : 'desktop';

  test(`${band}: a pasted address of the person’s own tree that would close a loop chooses nothing: its dimmed row is shown under its trees and focused with its reason`, async () => {
    const errors = [];
    const rows = [
      topTree('t_3a2b000000000006', 'Work', 1, 5),
      { id: 't_b0d9000000000007', title: 'Sail training budget', parent: { tree: 't_3a2b000000000006', step: 'budget' }, depth: 1, done: 1, total: 3, loops: true },
      topTree('t_year', 'My year', 3, 6, true),
      topTree('t_read', 'Reading list', 12, 12),
    ];
    const page = await openStep(viewport, { rows }, errors);
    await attachATree(page);
    await listed(page);
    await page.getByRole('radio', { name: /Reading list/ }).click();
    const field = page.getByLabel('Find a tree');
    await field.evaluate((input) => input.dispatchEvent(new ClipboardEvent('paste', { bubbles: true })));
    await field.fill(`${origin}/t/t_b0d9000000000007`);
    await page.waitForFunction(() => (window.events ?? []).some((line) => line.includes('"step":"paste"')));
    const focusedRow = () => page.evaluate(() => {
      const row = document.activeElement;
      return `${row.dataset.treeId} · ${document.getElementById(row.getAttribute('aria-describedby'))?.textContent}`;
    });

    assert.deepEqual({ ...await picker(page), focused: await focusedRow() }, {
      title: 'Attach a tree', context: 'For Learn to sail · 1 match',
      rows: ['▾ ○ Work · 1 of 5 done', '  ○ Sail training budget · 1 of 3 done · Opens this tree'],
      lines: ['Your Done mark is set aside while it opens a tree.'], said: [], fork: FORK_LINE, commit: ['Attach (disabled)'],
      focused: 't_b0d9000000000007 · Opens this tree',
    });
    await field.fill('');
    assert.deepEqual({ rows: (await picker(page)).rows, commit: (await picker(page)).commit }, {
      rows: ['▸ ○ Work · 1 of 5 done', '○ My year · 3 of 6 done · This tree', '● Reading list · 12 of 12 done'], commit: ['Attach'],
    });
    assert.deepEqual(await events(page), [
      `roadmap_tree_attach {"step":"open","band":"${band}","view":"board","place":"account"}`,
      `roadmap_tree_attach {"step":"paste","outcome":"own","band":"${band}","view":"board","place":"account"}`,
    ]);
    assert.deepEqual(errors, []);
    await page.context().close();
  });
}

test('Find a tree narrows by title, / reaches it, the arrows walk the rows, and a search that matches nothing says so with the way out', async () => {
  const errors = [];
  const page = await openStep(DESKTOP, {}, errors);
  await attachATree(page);
  await listed(page);

  await page.getByRole('radio', { name: /Learn to sail/ }).click();
  await page.keyboard.press('ArrowDown');
  assert.equal(await focused(page), 'Reading list12 of 12 done');
  await page.keyboard.press('Enter');
  assert.equal((await picker(page)).rows[1], '● Reading list · 12 of 12 done');
  await page.keyboard.press('/');
  assert.equal(await focused(page), 'Find a tree');

  await page.keyboard.type('  SAIL');
  assert.deepEqual({ context: (await picker(page)).context, rows: (await picker(page)).rows }, { context: 'For Learn to sail · 1 match', rows: ['○ Learn to sail · 3 of 8 done'] });
  await page.getByLabel('Find a tree').fill('bike');
  assert.deepEqual(await picker(page), {
    title: 'Attach a tree', context: 'For Learn to sail · 0 matches', rows: [], lines: [],
    said: ['No trees match “bike”', 'Your selection is kept.'], fork: FORK_LINE, commit: ['Attach (disabled)'],
  });
  await page.locator('.st-board-picker-empty').getByRole('button', { name: 'Clear search' }).click();
  assert.equal(await focused(page), 'Find a tree');
  assert.deepEqual((await picker(page)).rows, ['○ Learn to sail · 3 of 8 done', '● Reading list · 12 of 12 done', '○ My year · 3 of 6 done · This tree', '○ Untitled roadmap · No steps']);
  assert.deepEqual(errors, []);
  await page.context().close();
});

test('the person owns no other tree: the picker shows the one the step stands in, dimmed, says so, Attach stays disabled and the fork line stays', async () => {
  const errors = [];
  const page = await openStep(DESKTOP, { rows: [topTree('t_year', 'My year', 3, 6, true)] }, errors);
  await attachATree(page);
  await page.locator('.st-board-tree-picker-line').waitFor();

  assert.deepEqual(await picker(page), {
    title: 'Attach a tree', context: 'For Learn to sail · 1 tree', rows: ['○ My year · 3 of 6 done · This tree'], lines: ['You have no other trees yet.'], said: [], fork: FORK_LINE,
    commit: ['Attach (disabled)'],
  });
  assert.deepEqual(errors, []);
  await page.context().close();
});

test('a list that could not be loaded says so with Try again, never the empty state, and reports which read failed, once', async () => {
  const errors = [];
  const page = await openStep(DESKTOP, {}, errors);
  await page.evaluate(() => { window.listFails = 2; });
  await attachATree(page);
  await page.locator('.st-board-tree-picker-unread').waitFor();

  assert.deepEqual(await picker(page), {
    title: 'Attach a tree', context: 'For Learn to sail', rows: [], lines: [], said: ['Couldn’t load your trees'], fork: FORK_LINE, commit: ['Attach (disabled)'],
  });
  await page.getByRole('button', { name: 'Try again' }).click();
  await page.waitForFunction(() => window.calls.filter((line) => line === 'list t_year').length === 2);
  assert.deepEqual((await picker(page)).said, ['Couldn’t load your trees']);
  await page.getByRole('button', { name: 'Try again' }).click();
  await listed(page);
  assert.deepEqual((await picker(page)).rows, SAIL_ROWS);
  assert.deepEqual(await reports(page), ['roadmap-tree-picker-load {"read":"list","reason":"network"}']);
  assert.deepEqual((await events(page)).slice(1), [
    'roadmap_tree_attach {"step":"retry","read":"list","band":"desktop","view":"board","place":"account"}',
    'roadmap_tree_attach {"step":"retry","read":"list","band":"desktop","view":"board","place":"account"}',
  ]);
  assert.deepEqual(errors, []);
  await page.context().close();
});

test('a list the copy could not answer reports while someone waits on it, and reports nothing offline', async () => {
  for (const [given, reported] of [
    [{}, ['roadmap-tree-picker-load {"read":"list","reason":"network"}']],
    [{ offline: true }, []],
  ]) {
    const errors = [];
    const page = await openStep(DESKTOP, {}, errors);
    await page.evaluate(({ offline, ...options }) => {
      if (offline) Object.defineProperty(Navigator.prototype, 'onLine', { configurable: true, get: () => false });
      Object.assign(window, { listFails: 1 }, options);
    }, given);
    await attachATree(page);
    await page.locator('.st-board-tree-picker-unread').waitFor();

    assert.deepEqual({ said: (await picker(page)).said, retry: await page.getByRole('button', { name: 'Try again' }).count(), reports: await reports(page) },
      { said: ['Couldn’t load your trees'], retry: 1, reports: reported });
    assert.deepEqual(errors, []);
    await page.context().close();
  }
});

test('a pasted address that names no roadmap the person can read says so, and Attach waits; one whose read failed says so in its place, keeps the picker and tries that address again', async () => {
  const errors = [];
  const page = await openStep(DESKTOP, { cards: { t_d000000000000008: 'unread' } }, errors);
  await attachATree(page);
  await listed(page);
  await page.getByRole('radio', { name: /Learn to sail/ }).click();

  await page.getByLabel('Find a tree').fill(`${origin}/t/t_0000000000000007`);
  await page.locator('.st-board-tree-picker-line').waitFor();
  assert.deepEqual(await picker(page), {
    title: 'Attach a tree', context: 'For Learn to sail · 0 matches', rows: [], lines: ['No roadmap you can read is at that address.'], said: [], fork: FORK_LINE, commit: ['Attach (disabled)'],
  });
  await page.getByRole('button', { name: 'Attach', exact: true }).click({ force: true });
  await page.getByLabel('Find a tree').fill('');
  assert.deepEqual({ first: (await picker(page)).rows[0], commit: (await picker(page)).commit }, { first: '● Learn to sail · 3 of 8 done', commit: ['Attach'] });

  await page.getByLabel('Find a tree').fill(`${origin}/t/t_d000000000000008`);
  await page.locator('.st-board-tree-picker-unread').waitFor();
  assert.deepEqual(await picker(page), {
    title: 'Attach a tree', context: 'For Learn to sail', rows: [], lines: [], said: ['Couldn’t load this roadmap'], fork: FORK_LINE, commit: ['Attach (disabled)'],
  });
  await page.evaluate(() => { window.cards.t_d000000000000008 = null; });
  await page.getByRole('button', { name: 'Try again' }).click();
  await page.locator('.st-board-tree-picker-line').waitFor();
  assert.deepEqual((await picker(page)).lines, ['No roadmap you can read is at that address.']);
  assert.deepEqual(await calls(page), ['list t_year', 'read t_0000000000000007', 'read t_d000000000000008', 'read t_d000000000000008']);
  assert.deepEqual((await events(page)).slice(1), [
    'roadmap_tree_attach {"step":"paste","outcome":"unreadable","band":"desktop","view":"board","place":"account"}',
    'roadmap_tree_attach {"step":"retry","read":"paste","band":"desktop","view":"board","place":"account"}',
    'roadmap_tree_attach {"step":"paste","outcome":"unreadable","band":"desktop","view":"board","place":"account"}',
  ]);
  assert.deepEqual(await reports(page), ['roadmap-tree-picker-load {"read":"paste","reason":"network"}']);
  assert.deepEqual(errors, []);
  await page.context().close();
});

test('only this app’s address or a tree id is read: other text filters and asks nothing, an address typed asks once when the field is still, a paste asks at once, and an address seen before asks nothing', async () => {
  const errors = [];
  const page = await openStep(DESKTOP, { cards: { t_7eef000000000004: { id: 't_7eef000000000004', title: 'Reefing course', author: null, steps: 4, mine: false }, t_9eef000000000009: null } }, errors);
  await attachATree(page);
  await listed(page);
  await page.clock.install();
  const field = page.getByLabel('Find a tree');
  const pause = () => new Promise((resolve) => setTimeout(resolve, 20));
  const read = async (line) => {
    for (let tries = 0; tries < 100 && !(await calls(page)).includes(line); tries += 1) await pause();
    return (await calls(page)).includes(line);
  };
  // The page's time moves only here, in steps, until what is awaited stands: its effects may set their timers late.
  const advanceUntil = async (stands) => {
    for (let steps = 0; steps < 20 && !(await stands()); steps += 1) {
      await pause();
      await page.clock.runFor(100);
    }
    return stands();
  };
  const blocked = () => page.locator('.st-board-tree-picker .is-blocked').count().then((count) => count === 1);

  for (const text of ['https://example.com/t/my-secret-plan', 'notes/t/dentist', `${origin}/t/reefing-course`, 't_7eef']) {
    await field.fill(text);
    await page.clock.runFor(450);
  }
  assert.deepEqual(await calls(page), ['list t_year']);

  await field.fill('');
  await field.click();
  await page.keyboard.type(`${origin}/t/t_7eef000000000004`);
  await pause();
  await page.clock.runFor(250);
  assert.deepEqual(await calls(page), ['list t_year'], 'nothing is read before the field has been still for 300 ms');
  assert.equal(await advanceUntil(blocked), true);
  assert.deepEqual(await calls(page), ['list t_year', 'read t_7eef000000000004']);

  await field.fill('');
  await field.fill('t_7eef000000000004');
  assert.equal(await advanceUntil(blocked), true);
  assert.deepEqual(await calls(page), ['list t_year', 'read t_7eef000000000004'], 'an address seen before is not read again');

  await field.fill('');
  await field.evaluate((input) => input.dispatchEvent(new ClipboardEvent('paste', { bubbles: true })));
  await field.fill(`  ${origin}/#/app/t_9eef000000000009?step=rig `);
  assert.equal(await read('read t_9eef000000000009'), true, 'a paste is read with no time passing on the page');
  await page.locator('.st-board-tree-picker-line').waitFor();
  assert.deepEqual((await events(page)).filter((line) => line.includes('paste')), [
    'roadmap_tree_attach {"step":"paste","outcome":"readable","band":"desktop","view":"board","place":"account"}',
    'roadmap_tree_attach {"step":"paste","outcome":"unreadable","band":"desktop","view":"board","place":"account"}',
  ]);
  assert.deepEqual(errors, []);
  await page.context().close();
});

for (const viewport of [DESKTOP, PHONE]) {
  const band = viewport === PHONE ? 'phone' : 'desktop';

  test(`${band}: a double press on Attach writes once and opens nothing`, async () => {
    const errors = [];
    const page = await openStep(viewport, {}, errors);
    await attachATree(page);
    await listed(page);
    await page.getByRole('radio', { name: /Learn to sail/ }).click();
    await page.getByRole('button', { name: 'Attach', exact: true }).dblclick();
    await page.waitForTimeout(600);

    assert.deepEqual({ calls: await calls(page), step: await page.locator('.st-board-step-layer').count(), count: (await treeSection(page)).count },
      { calls: ['list t_year', 'set sail t_sail'], step: 1, count: '3 of 8 done' });
    await page.getByRole('button', { name: 'Open tree', exact: true }).click();
    assert.deepEqual((await calls(page)).at(-1), 'tree sail step', 'a single press after the double one acts as ever');
    assert.deepEqual(errors, []);
    await page.context().close();
  });
}

test('a step with no mark has no hand-mark line', async () => {
  const errors = [];
  const page = await openStep(DESKTOP, { completed: ['plan'] }, errors);
  await attachATree(page);
  await listed(page);
  await page.getByRole('radio', { name: /Learn to sail/ }).click();
  assert.deepEqual((await picker(page)).lines, []);
  await page.getByRole('button', { name: 'Attach', exact: true }).click();
  await page.locator('.st-board-tree-picker').waitFor({ state: 'detached' });
  assert.deepEqual(await treeSection(page), { count: '3 of 8 done', verb: 'Open tree', menu: ['Change tree', 'Detach tree'] });
  assert.deepEqual(errors, []);
  await page.context().close();
});

test('an attach the session would not take leaves the picker open for another try', async () => {
  const errors = [];
  const page = await openStep(DESKTOP, {}, errors);
  await page.evaluate(() => { window.setRefused = true; });
  await attachATree(page);
  await listed(page);
  await page.getByRole('radio', { name: /Learn to sail/ }).click();
  await page.getByRole('button', { name: 'Attach', exact: true }).click();

  assert.deepEqual((await picker(page)).commit, ['Attach']);
  await page.evaluate(() => { window.setRefused = false; });
  await page.getByRole('button', { name: 'Attach', exact: true }).click();
  await page.locator('.st-board-tree-picker').waitFor({ state: 'detached' });
  assert.deepEqual(await calls(page), ['list t_year', 'set sail t_sail', 'set sail t_sail']);
  assert.deepEqual(errors, []);
  await page.context().close();
});

test('the meta line says how far a tree is, a loop and a missing tree included, and the holder changes or detaches it from ⋯; a tree not read yet says nothing', async () => {
  const errors = [];
  const loop = { sail: { treeId: 't_sail', title: 'Learn to sail', state: 'open', done: 3, total: 8, loop: true } };
  const looped = await openStep(DESKTOP, { steps: myYear({ opens: 't_sail' }), opens: loop }, errors);
  assert.deepEqual(await treeSection(looped), { count: '3 of 8 done · opens My year back', verb: 'Open tree', menu: ['Change tree', 'Detach tree'] });
  await looped.context().close();

  const missing = await openStep(DESKTOP, { steps: myYear({ opens: 't_gone' }), opens: { sail: { treeId: 't_gone', missing: true } } }, errors);
  assert.deepEqual(await treeSection(missing), { count: 'Nothing at the other end', verb: null, menu: ['Change tree', 'Detach tree'] });
  await missing.context().close();

  const unread = await openStep(DESKTOP, { steps: myYear({ opens: 't_unread' }) }, errors);
  assert.deepEqual(await treeSection(unread), { count: null, verb: 'Open tree', menu: ['Change tree', 'Detach tree'] });
  await unread.context().close();
  assert.deepEqual(errors, []);
});

test('nobody but the holder attaches, changes or detaches a tree; the meta line says how far it is to them too', async () => {
  const errors = [];
  for (const who of [{ holder: false }, { editable: false }]) {
    const menu = who.editable === false ? null : [];
    const ordinary = await openStep(DESKTOP, who, errors);
    assert.deepEqual((await treeSection(ordinary)).menu, menu);
    await ordinary.context().close();

    const loop = { sail: { treeId: 't_sail', title: 'Learn to sail', state: 'open', done: 3, total: 8, loop: true } };
    const looped = await openStep(DESKTOP, { ...who, steps: myYear({ opens: 't_sail' }), opens: loop }, errors);
    assert.deepEqual(await treeSection(looped), { count: '3 of 8 done · opens My year back', verb: who.editable === false ? null : 'Open tree', menu });
    await looped.context().close();

    const missing = await openStep(DESKTOP, { ...who, steps: myYear({ opens: 't_gone' }), opens: { sail: { treeId: 't_gone', missing: true } } }, errors);
    assert.deepEqual(await treeSection(missing), { count: 'Nothing at the other end', verb: null, menu });
    await missing.context().close();
  }
  assert.deepEqual(errors, []);
});

const deviceTrees = () => [
  topTree('t_sail', 'Learn to sail', 3, 8),
  topTree('t_7ead000000000002', 'Reading list', 12, 12),
  topTree('t_c0a5700000000003', 'Coast trip', 0, 5),
  topTree('t_year', 'My year', 1, 4, true),
];
const DEVICE_ROWS = ['○ Learn to sail · 3 of 8 done · on this device', '○ Reading list · 12 of 12 done · on this device', '○ Coast trip · 0 of 5 done · on this device',
  '○ My year · 1 of 4 done · on this device · This tree'];

for (const viewport of [DESKTOP, PHONE]) {
  const band = viewport === PHONE ? 'phone' : 'desktop';

  test(`${band}: on a tree that lives only on this device, the picker lists this device's trees, each tagged so, says what signing in adds, and Attach sets the tree`, async () => {
    const errors = [];
    const page = await openStep(viewport, { place: 'device', signedIn: false, rows: deviceTrees(), completed: ['plan'] }, errors);
    await attachATree(page);
    await listed(page);

    assert.deepEqual(await picker(page), {
      title: 'Attach a tree', context: 'For Learn to sail · 4 trees on this device', rows: DEVICE_ROWS, lines: [], said: [],
      fork: ['Counted on this device. Sign in to keep trees or fork one.'], commit: ['Attach (disabled)'],
    });
    await page.getByRole('radio', { name: /Coast trip/ }).click();
    await page.getByRole('button', { name: 'Attach', exact: true }).click();
    await page.locator('.st-board-tree-picker').waitFor({ state: 'detached' });
    assert.deepEqual(await calls(page), ['list t_year', 'set sail t_c0a5700000000003']);
    assert.deepEqual(await events(page), [`roadmap_tree_attach {"step":"open","band":"${band}","view":"board","place":"device"}`]);
    assert.deepEqual(errors, []);
    await page.context().close();
  });
}

test('on the device an address names one of its trees, or none the picker can use; signed in on such a tree no closing line stands', async () => {
  const errors = [];
  const page = await openStep(DESKTOP, { place: 'device', signedIn: true, rows: deviceTrees(), completed: ['plan'] }, errors);
  await attachATree(page);
  await listed(page);
  assert.deepEqual((await picker(page)).fork, []);

  await page.getByLabel('Find a tree').fill(`${origin}/#/app/t_c0a5700000000003`);
  await page.waitForFunction(() => document.querySelectorAll('.st-board-tree-picker [role="radio"]').length === 1);
  assert.deepEqual((await picker(page)).rows, ['● Coast trip · 0 of 5 done · on this device']);
  await page.waitForFunction(() => (window.events ?? []).some((line) => line.includes('"outcome":"own"')));
  await page.getByLabel('Find a tree').fill(`${origin}/t/t_5e7e700000000009`);
  await page.locator('.st-board-tree-picker-line').waitFor();
  assert.deepEqual(await picker(page), {
    title: 'Attach a tree', context: 'For Learn to sail · 0 matches', rows: [], lines: ['No roadmap you can read is at that address.'], said: [], fork: [], commit: ['Attach (disabled)'],
  });
  assert.deepEqual(await calls(page), ['list t_year', 'read t_5e7e700000000009']);
  assert.deepEqual((await events(page)).slice(1), [
    'roadmap_tree_attach {"step":"paste","outcome":"own","band":"desktop","view":"board","place":"device"}',
    'roadmap_tree_attach {"step":"paste","outcome":"unreadable","band":"desktop","view":"board","place":"device"}',
  ]);
  assert.deepEqual(errors, []);
  await page.context().close();
});

test('on the device, a list the copy could not answer could not be loaded, with Try again, and reports once', async () => {
  const errors = [];
  const page = await openStep(DESKTOP, { place: 'device', signedIn: false, rows: deviceTrees() }, errors);
  await page.evaluate(() => { window.listFails = 1; });
  await attachATree(page);
  await page.locator('.st-board-tree-picker-unread').waitFor();

  assert.deepEqual(await picker(page), {
    title: 'Attach a tree', context: 'For Learn to sail', rows: [], lines: [], said: ['Couldn’t load your trees'],
    fork: ['Counted on this device. Sign in to keep trees or fork one.'], commit: ['Attach (disabled)'],
  });
  await page.getByRole('button', { name: 'Try again' }).click();
  await listed(page);
  assert.deepEqual((await picker(page)).rows, DEVICE_ROWS);
  assert.deepEqual({ calls: await calls(page), reports: await reports(page) }, { calls: ['list t_year', 'list t_year'], reports: ['roadmap-tree-picker-load {"read":"list","reason":"network"}'] });
  assert.deepEqual(errors, []);
  await page.context().close();
});

test('a picker open as the room’s trees move from the device to the account reads its list again: the account\'s rows, the fork line, and an address of one of them is that row', async () => {
  const errors = [];
  const page = await openStep(DESKTOP, { place: 'device', signedIn: true, rows: deviceTrees(), completed: ['plan'] }, errors);
  await attachATree(page);
  await listed(page);

  await page.evaluate((rows) => { window.rows = rows; window.setPlace('account'); }, ownTrees());
  await page.waitForFunction(() => document.querySelector('.st-board-tree-picker-fork')?.textContent.startsWith('Someone else'));
  // The account's list, read again, is drawn: its untitled roadmap is none of this device's.
  await page.locator('.st-board-tree-picker [role="radio"]', { hasText: 'Untitled roadmap' }).waitFor();
  assert.deepEqual((await picker(page)).rows, SAIL_ROWS);
  await page.getByLabel('Find a tree').fill(`${origin}/t/t_7ead000000000002`);
  await page.waitForFunction(() => (window.events ?? []).some((line) => line.includes('"outcome":"own"')));
  assert.deepEqual({ rows: (await picker(page)).rows, calls: await calls(page) }, { rows: ['● Reading list · 12 of 12 done'], calls: ['list t_year', 'list t_year'] });
  assert.deepEqual(errors, []);
  await page.context().close();
});
