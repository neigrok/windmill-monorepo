import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { createTreeSwitcherHost, openMenu } from './treeSwitcherHost.js';

const { withSwitcher, close } = createTreeSwitcherHost('delete-confirmation');
after(close);

async function confirmDeleting(page, title) {
  await page.getByRole('menuitem').filter({ hasText: title }).hover();
  await page.getByRole('button', { name: `Delete ${title}` }).click();
  await page.getByRole('button', { name: 'Delete', exact: true }).waitFor();
}

// The confirming row as a person meets it: the question, the line, what Delete is described by, the titles in bold, where
// the ring sits against the question's first line, whether any of its text is cut, and how wide the menu stands.
const confirmingRow = (page) => page.getByRole('button', { name: 'Delete', exact: true }).evaluate((del) => {
  const row = del.closest('[role="menuitem"]');
  const question = row.querySelector('span > span');
  const line = row.querySelector('[id]');
  const ring = row.firstElementChild.getBoundingClientRect();
  const first = question.getBoundingClientRect();
  const cut = [...row.querySelectorAll('span')].some((span) => getComputedStyle(span).textOverflow === 'ellipsis'
    || (getComputedStyle(span).display !== 'inline' && span.scrollWidth > span.clientWidth));
  return {
    question: question.textContent,
    line: line?.textContent ?? null,
    bold: [...(line?.querySelectorAll('strong') ?? [])].map((strong) => strong.textContent),
    describedBy: del.getAttribute('aria-describedby') && document.getElementById(del.getAttribute('aria-describedby')).textContent,
    ring: Math.round(ring.top - first.top) === 2 ? 'first line' : Math.round(ring.top + ring.height / 2 - (row.getBoundingClientRect().top + row.getBoundingClientRect().height / 2)) === 0 ? 'centred' : 'elsewhere',
    cut,
    menu: Math.round(row.closest('.st-switcher-menu').getBoundingClientRect().width),
  };
});

const server28 = (row) => ({ done: 1, total: 4, dominantKind: 'sky', updatedAt: '2026-11-01T00:00:00Z', origin: 'server', ...row });
// What the device's copy reads of a tree's death: a tree of the person's whose steps open it, `null` for a hidden one.
const opener = (treeId, title, steps, subtrees = false) => ({ treeId, title, steps, subtrees });

test('Chromium: the confirmation names the steps in the person’s other trees that go with the tree, in each of its four forms, and counts the trees it cannot name', async () => {
  const rows = ['Learn to sail', 'My year', 'My life', 'Summer plans', 'Reading list', 'Spanish basics', 'Stay healthy', 'Coast trip']
    .map((title, at) => server28({ id: ['sail', 't_year', 't_life', 't_summer', 't_read', 't_spanish', 't_health', 't_coast'][at], title }));
  const openers = {
    sail: [opener('t_summer', 'Summer plans', 1), opener('t_year', 'My year', 1)],
    t_read: [opener('t_year', 'My year', 1)],
    t_spanish: [opener('t_summer', 'Summer plans', 2)],
    t_health: [opener('t_spanish', 'Spanish basics', 1), opener('t_summer', 'Summer plans', 1), opener('t_life', 'My life', 1), opener('t_read', 'Reading list', 1)],
    t_coast: [opener('t_gone', null, 3), opener('t_year', 'My year', 1)],
  };
  await withSwitcher(rows, async (page) => {
    await openMenu(page);
    const seen = [];
    for (const title of ['Reading list', 'Spanish basics', 'Learn to sail', 'Stay healthy', 'Coast trip']) {
      await confirmDeleting(page, title);
      seen.push(await confirmingRow(page));
      await page.getByRole('button', { name: 'Keep' }).click();
    }
    const formed = (title, line, bold) => ({ question: `Delete ${title}? This can’t be undone`, line, bold, describedBy: line, ring: 'first line', cut: false, menu: 320 });
    assert.deepEqual(seen, [
      formed('Reading list', 'Also removes the step that opens it in My year', ['My year']),
      formed('Spanish basics', 'Also removes 2 steps that open it in Summer plans', ['Summer plans']),
      formed('Learn to sail', 'Also removes 2 steps that open it, in My year and Summer plans', ['My year', 'Summer plans']),
      formed('Stay healthy', 'Also removes 4 steps that open it, in My life, Summer plans and 2 more trees', ['My life', 'Summer plans']),
      formed('Coast trip', 'Also removes 4 steps that open it in 2 of your other trees', []),
    ]);
    assert.deepEqual(await page.evaluate(() => window.events), [{ name: 'roadmap_sheet', props: { step: 'open', door: 'switcher' } }]);
  }, { openers });
});

test('Chromium: where a step it counts opens a subtree, the line says the subtrees too, in each of its four forms', async () => {
  const rows = ['Learn to sail', 'My year', 'Holidays', 'Work', 'Summer plans', 'Coast trip']
    .map((title, at) => server28({ id: ['sail', 't_year', 't_holidays', 't_work', 't_summer', 't_coast'][at], title }));
  const openers = {
    t_year: [opener('t_work', 'Work', 2, true), opener('t_holidays', 'Holidays', 1)],
    t_summer: [opener('t_holidays', 'Holidays', 1, true)],
    t_coast: [opener('t_work', 'Work', 1, true), opener('t_holidays', 'Holidays', 1), opener('t_year', 'My year', 1)],
    sail: [opener('t_hidden', null, 2, true)],
  };
  await withSwitcher(rows, async (page) => {
    await openMenu(page);
    const seen = [];
    for (const title of ['My year', 'Summer plans', 'Coast trip', 'Learn to sail']) {
      await confirmDeleting(page, title);
      const { line, bold } = await confirmingRow(page);
      seen.push({ line, bold });
      await page.getByRole('button', { name: 'Keep' }).click();
    }
    assert.deepEqual(seen, [
      { line: 'Also removes 3 steps that open it or its subtrees, in Holidays and Work', bold: ['Holidays', 'Work'] },
      { line: 'Also removes the step that opens one of its subtrees in Holidays', bold: ['Holidays'] },
      { line: 'Also removes 3 steps that open it or its subtrees, in My year, Holidays and 1 more tree', bold: ['My year', 'Holidays'] },
      { line: 'Also removes 2 steps that open it or its subtrees in another of your trees', bold: [] },
    ]);
  }, { openers });
});

test('Chromium: a tree nothing opens, and any tree the device cannot say of, asks the question alone, wrapped and centred', async () => {
  const rows = [
    server28({ id: 't_summer', title: 'Summer plans' }),
    server28({ id: 't_old', title: 'A tree the server says nothing about' }),
  ];
  await withSwitcher(rows, async (page) => {
    await openMenu(page);
    const seen = [];
    for (const title of ['Summer plans', 'A tree the server says nothing about']) {
      await confirmDeleting(page, title);
      seen.push(await confirmingRow(page));
      await page.getByRole('button', { name: 'Keep' }).click();
    }
    assert.deepEqual(seen, [
      { question: 'Delete Summer plans? This can’t be undone', line: null, bold: [], describedBy: null, ring: 'centred', cut: false, menu: 320 },
      { question: 'Delete A tree the server says nothing about? This can’t be undone', line: null, bold: [], describedBy: null, ring: 'centred', cut: false, menu: 320 },
    ]);
  }, { openers: { t_summer: [] } });
});

test('Chromium: a delete says whether steps opened the tree, or that the copy could not say yet, and where the tree lived', async () => {
  const rows = [
    server28({ id: 't_year', title: 'My year' }),
    server28({ id: 't_summer', title: 'Summer plans' }),
    server28({ id: 't_coast', title: 'Coast trip' }),
    server28({ id: 't_old', title: 'Old server row' }),
    { id: 't_draft', title: 'Draft on the device', updatedAt: 0, origin: 'device', claimed: false },
  ];
  const openers = { t_summer: [opener('t_year', 'My year', 1)], t_coast: [], t_draft: [opener('t_year', 'My year', 2)] };
  await withSwitcher(rows, async (page) => {
    await openMenu(page);
    const lines = [];
    for (const title of ['Summer plans', 'Coast trip', 'Old server row', 'Draft on the device']) {
      await confirmDeleting(page, title);
      lines.push((await confirmingRow(page)).line);
      await page.getByRole('button', { name: 'Delete', exact: true }).click();
      await page.getByRole('menuitem').filter({ hasText: title }).waitFor({ state: 'detached' });
    }
    assert.deepEqual(lines, ['Also removes the step that opens it in My year', null, null, 'Also removes 2 steps that open it in My year']);
    assert.deepEqual(await page.evaluate(() => window.events), [
      { name: 'roadmap_sheet', props: { step: 'open', door: 'switcher' } },
      { name: 'roadmap_sheet', props: { step: 'delete', door: 'switcher', openers: 'some', place: 'account' } },
      { name: 'roadmap_sheet', props: { step: 'delete', door: 'switcher', openers: 'none', place: 'account' } },
      { name: 'roadmap_sheet', props: { step: 'delete', door: 'switcher', openers: 'unknown', place: 'account' } },
      { name: 'roadmap_sheet', props: { step: 'delete', door: 'switcher', openers: 'some', place: 'device' } },
    ]);
  }, { openers });
});

// The row's Delete as the accessibility tree hands it to a screen reader once a key has put focus on it.
async function focusedButton(page) {
  const cdp = await page.context().newCDPSession(page);
  const { nodes } = await cdp.send('Accessibility.getFullAXTree');
  const focused = nodes.find((node) => node.role?.value === 'button' && node.properties?.some((property) => property.name === 'focused' && property.value.value));
  return { name: focused?.name?.value, description: focused?.description?.value };
}

test('Chromium: from the keyboard, Delete is reached and a screen reader hears the line as its description', async () => {
  const rows = [server28({ id: 'sail', title: 'Learn to sail' }), server28({ id: 't_year', title: 'My year' }), server28({ id: 't_summer', title: 'Summer plans' })];
  await withSwitcher(rows, async (page) => {
    await page.locator('#fixture [aria-haspopup="menu"]').focus();
    await page.keyboard.press('Enter');
    await page.getByRole('menu').waitFor();
    for (const key of ['Tab', 'Tab', 'Tab']) await page.keyboard.press(key);
    assert.deepEqual(await focusedButton(page), { name: 'Delete Learn to sail', description: undefined });
    await page.keyboard.press('Enter');
    await page.getByRole('button', { name: 'Delete', exact: true }).waitFor();
    assert.deepEqual(await focusedButton(page), { name: 'Delete', description: 'Also removes 2 steps that open it, in My year and Summer plans' });
  }, { openers: { sail: [opener('t_summer', 'Summer plans', 1), opener('t_year', 'My year', 1)] } });
});
