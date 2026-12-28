import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { createTreeSwitcherHost, openMenu } from './treeSwitcherHost.js';

const { withSwitcher, close } = createTreeSwitcherHost('interactions');
after(close);

// The title menu read top to bottom as I.12 draws it: its name, the heading its rows are labelled by, its rows and hairlines in
// order, the frame, a roadmap's row and the glyphs that lead New roadmap and Planted in public.
const titleMenu = (page) => page.locator('.st-switcher-menu').evaluate((surface) => {
  const resolved = (token) => {
    const probe = document.createElement('span');
    probe.style.color = `var(${token})`;
    document.body.append(probe);
    const value = getComputedStyle(probe).color;
    probe.remove();
    return value;
  };
  const style = getComputedStyle(surface);
  const menu = surface.querySelector('[role="menu"]');
  const [current, other] = menu.querySelectorAll('.st-switcher-row');
  const [name, meta] = current.querySelectorAll('span > span');
  const font = (element) => `${getComputedStyle(element).fontWeight} ${getComputedStyle(element).fontSize}/${getComputedStyle(element).lineHeight}`;
  return {
    name: menu.getAttribute('aria-label'),
    label: document.getElementById(menu.querySelector('[role="group"]').getAttribute('aria-labelledby')).textContent,
    parts: [...menu.querySelectorAll('[role="menuitem"], [role="separator"]')].map((part) => (part.getAttribute('role') === 'separator'
      ? '—' : part.getAttribute('aria-label') ?? part.textContent)),
    frame: { width: surface.getBoundingClientRect().width, radius: style.borderRadius, padding: style.padding, edge: [style.borderTopWidth, style.borderTopColor === resolved('--border-default')] },
    row: { radius: getComputedStyle(current).borderRadius, name: font(name), meta: font(meta), height: current.getBoundingClientRect().height,
      current: getComputedStyle(current).backgroundColor === resolved('--surface-hover'), other: getComputedStyle(other).backgroundColor,
      check: getComputedStyle(current.querySelector('.lucide-check')).color === resolved('--color-brand') },
    glyphs: [...menu.querySelectorAll('button[role="menuitem"] > svg')].map((glyph) => glyph.getAttribute('class')),
  };
});

// The searching title menu as the next frame draws it, when WebKit applies an inline style's change: [matched] letters, ↵.
const searchMenu = (page) => page.locator('.st-switcher-menu').evaluate(async (surface) => {
  await new Promise((drawn) => requestAnimationFrame(() => requestAnimationFrame(drawn)));
  const probe = document.createElement('span');
  probe.style.color = 'var(--surface-hover)';
  document.body.append(probe);
  const tint = getComputedStyle(probe).color;
  probe.remove();
  const group = surface.querySelector('[role="group"]');
  const rows = [...group.querySelectorAll('.st-switcher-row')];
  const title = (row) => row.querySelector('.st-switcher-name')?.textContent ?? (row.querySelector('input') ? 'renaming' : 'asking');
  const hint = (row) => row.querySelector('kbd');
  const focused = document.activeElement;
  const focus = () => {
    if (focused.matches('input[type="search"]')) return 'field';
    if (focused.matches('[aria-haspopup="menu"]')) return 'title';
    return focused.matches('.st-switcher-row') ? title(focused) : focused.getAttribute('aria-label') ?? focused.textContent;
  };
  return {
    field: surface.querySelector('input[type="search"]')?.value ?? null,
    heading: document.getElementById(group.getAttribute('aria-labelledby')).textContent,
    rows: rows.map((row) => (row.querySelector('.st-switcher-name') ? [...row.querySelector('.st-switcher-name').childNodes]
      .map((node) => (node.nodeName === 'MARK' ? `[${node.textContent}]` : node.textContent)).join('')
      + (hint(row) && getComputedStyle(hint(row)).opacity === '1' ? ' ↵' : '') : title(row))),
    tinted: rows.filter((row) => getComputedStyle(row).backgroundColor === tint).map(title),
    line: group.querySelector('[role="status"]')?.textContent ?? null,
    focus: focus(),
  };
});

test('Chromium: the title menu reads as I.12 draws it, its guide last after a hairline, and choosing the guide closes the menu', async () => {
  const rows = [
    { id: 'sail', title: 'Learn to sail', origin: 'server', done: 16, total: 45 },
    { id: 'run', title: 'Run a 10k', origin: 'server', done: 2, total: 4 },
  ];
  const drawn = (parts) => ({
    name: 'Roadmaps', label: 'YOURS', parts,
    frame: { width: 320, radius: '12px', padding: '6px', edge: ['1px', true] },
    row: { radius: '6px', name: '400 14px/20px', meta: '400 12px/16px', height: 48, current: true, other: 'rgba(0, 0, 0, 0)', check: true },
    glyphs: ['lucide lucide-plus', 'lucide lucide-globe'],
  });
  const roadmaps = ['Learn to sail16 of 45 · synced', 'Run a 10k2 of 4 · synced', '—', 'New roadmap', 'Browse trees planted in public'];
  await withSwitcher(rows, async (page) => {
    await openMenu(page);
    await page.getByRole('menuitem').filter({ hasText: 'Run a 10k' }).waitFor();
    assert.deepEqual(await titleMenu(page), drawn([...roadmaps, '—', 'Add guide']));
    await page.locator('#guide-row').click();
    await page.getByRole('menu').waitFor({ state: 'detached' });
    assert.deepEqual(await page.evaluate(() => [window.guideOpened, window.events]), [1, [{ name: 'roadmap_sheet', props: { step: 'open', door: 'switcher' } }]]);
  }, { guide: 'Add guide' });
  await withSwitcher(rows, async (page) => {
    await openMenu(page);
    await page.getByRole('menuitem').filter({ hasText: 'Run a 10k' }).waitFor();
    assert.deepEqual(await titleMenu(page), drawn(roadmaps));
    // Eight or fewer: no field, and nothing scrolls; the menu stands as tall as I.12 draws it without the guide's row.
    assert.deepEqual(await page.locator('.st-switcher-menu').evaluate((surface) => ({
      fields: surface.querySelectorAll('input').length,
      height: surface.getBoundingClientRect().height,
      scrolls: [surface, surface.querySelector('[role="group"]')].some((part) => part.scrollHeight > part.clientHeight),
    })), { fields: 0, height: 229, scrolls: false });
  });
});

test('Chromium: with folders the title menu groups its rows, the open roadmap’s folder first and No folder last, and a search lists them flat, each saying its folder', async () => {
  const windmill = { id: 'f_windmill', name: 'Windmill' };
  const home = { id: 'f_home', name: 'Home' };
  const tree = (id, title, folder) => ({ id, title, origin: 'server', done: 1, total: 4, folder });
  const rows = [tree('bike', 'Fix the bike', home), tree('garden', 'Plant a garden', home), tree('sail', 'Learn to sail', windmill), tree('site', 'Ship the website', windmill),
    tree('store', 'Launch on the store', windmill), tree('run', 'Run a 10k', null), tree('cook', 'Cook dinners', null), tree('read', 'Read more', null), tree('trip', 'Plan the trip', null)];
  await withSwitcher(rows, async (page) => {
    await openMenu(page);
    await page.getByRole('menuitem').filter({ hasText: 'Plan the trip' }).waitFor();
    const read = () => page.locator('.st-switcher-menu').evaluate((surface) => ({
      groups: [...surface.querySelectorAll('.st-folder-label')].map((label) => [label.textContent,
        [...label.closest('[role="group"]').querySelectorAll('.st-switcher-name')].map((name) => name.textContent)]),
      rows: [...surface.querySelectorAll('.st-switcher-row')].map((row) => row.querySelector('.st-switcher-name').parentElement.textContent),
    }));
    assert.deepEqual((await read()).groups, [
      ['Windmill', ['Learn to sail', 'Ship the website', 'Launch on the store']],
      ['Home', ['Fix the bike', 'Plant a garden']],
      ['No folder', ['Run a 10k', 'Cook dinners', 'Read more', 'Plan the trip']],
    ]);

    await page.locator('.st-switcher-menu input[type="search"]').fill('the');
    assert.deepEqual(await read(), { groups: [], rows: ['Fix the bikeHome · 1 of 4 · synced', 'Ship the websiteWindmill · 1 of 4 · synced',
      'Launch on the storeWindmill · 1 of 4 · synced', 'Plan the trip1 of 4 · synced'] });
  });
});

for (const engine of ['Chromium', 'WebKit']) {
  test(`${engine}: a long title menu ends 16px above the window's edge, its field, heading and foot standing while the rows scroll to the last, and a search shrinks it to what it finds`, async () => {
    const rows = Array.from({ length: 40 }, (_, index) => ({ id: `tree-${index}`, title: `Roadmap ${index + 1}`, origin: 'server', done: 1, total: 4 }));
    await withSwitcher(rows, async (page) => {
      await openMenu(page);
      await page.getByRole('menuitem').filter({ hasText: 'Roadmap 40' }).waitFor();
      const fit = () => page.locator('.st-switcher-menu').evaluate((surface) => {
        const box = surface.getBoundingClientRect();
        const rowsView = surface.querySelector('[role="group"]');
        const view = rowsView.getBoundingClientRect();
        const roadmapRows = [...rowsView.querySelectorAll('.st-switcher-row')];
        const within = (element, frame) => {
          const rect = element.getBoundingClientRect();
          return rect.top >= frame.top && rect.bottom <= frame.bottom && rect.bottom <= innerHeight;
        };
        const standing = [surface.querySelector('input[type="search"]'), document.getElementById(rowsView.getAttribute('aria-labelledby')),
          ...[...surface.querySelectorAll('[role="menu"] [role="menuitem"]')].filter((item) => !rowsView.contains(item))];
        return {
          gap: innerHeight - Math.round(box.bottom),
          scrolls: { menu: surface.scrollHeight > surface.clientHeight, rows: rowsView.scrollHeight > rowsView.clientHeight },
          atEnd: Math.ceil(rowsView.scrollTop + rowsView.clientHeight) >= rowsView.scrollHeight,
          heights: [...new Set(roadmapRows.map((row) => row.getBoundingClientRect().height))],
          first: within(roadmapRows[0], view),
          last: within(roadmapRows.at(-1), view),
          standing: standing.map((part) => [part.getAttribute('aria-label') ?? part.textContent, within(part, box) && Math.round(part.getBoundingClientRect().top)]),
        };
      });
      const opened = await fit();
      assert.deepEqual({ ...opened, standing: opened.standing.map(([name, top]) => [name, typeof top]) }, {
        gap: 16, scrolls: { menu: false, rows: true }, atEnd: false, heights: [48], first: true, last: false,
        standing: [['Find a roadmap', 'number'], ['Your roadmaps · 41', 'number'], ['New roadmap', 'number'], ['Browse trees planted in public', 'number'], ['Add guide', 'number']],
      });
      await page.locator('.st-switcher-menu [role="group"]').hover();
      await page.mouse.wheel(0, 5000);
      await page.waitForFunction(() => {
        const rowsView = document.querySelector('.st-switcher-menu [role="group"]');
        return Math.ceil(rowsView.scrollTop + rowsView.clientHeight) >= rowsView.scrollHeight;
      });
      assert.deepEqual(await fit(), { ...opened, atEnd: true, first: false, last: true });
      await page.setViewportSize({ width: 1440, height: 480 });
      await page.waitForFunction(() => innerHeight - Math.round(document.querySelector('.st-switcher-menu').getBoundingClientRect().bottom) === 16);
      assert.deepEqual((({ gap, scrolls, heights, standing }) => ({ gap, scrolls, heights, standing: standing.map(([name, top]) => [name, typeof top]) }))(await fit()), {
        gap: 16, scrolls: { menu: false, rows: true }, heights: [48], standing: opened.standing.map(([name]) => [name, 'number']),
      });
      await page.getByRole('searchbox', { name: 'Find a roadmap' }).fill('Roadmap 4');
      await page.getByText('2 of 41 roadmaps', { exact: true }).waitFor();
      assert.deepEqual(await page.locator('.st-switcher-menu').evaluate((surface) => {
        const rowsView = surface.querySelector('[role="group"]');
        const foot = [...surface.querySelectorAll('[role="menu"] [role="menuitem"]')].at(-1);
        return {
          rows: [...rowsView.querySelectorAll('.st-switcher-row')].map((row) => row.getAttribute('aria-label')),
          scrolls: { menu: surface.scrollHeight > surface.clientHeight, rows: rowsView.scrollHeight > rowsView.clientHeight },
          rowsHeight: rowsView.getBoundingClientRect().height,
          hugs: Math.round(surface.getBoundingClientRect().bottom - foot.getBoundingClientRect().bottom),
          clearOfTheEdge: innerHeight - surface.getBoundingClientRect().bottom > 16,
        };
      }), { rows: ['Roadmap 4', 'Roadmap 40'], scrolls: { menu: false, rows: false }, rowsHeight: 110, hugs: 7, clearOfTheEdge: true });
    }, { engine, height: 600, guide: 'Add guide' });
  });

  test(`${engine}: above eight roadmaps the menu opens on Find a roadmap, focused, over a counted heading, the open roadmap first`, async () => {
    const titles = ['Run a 10k', 'Road cycling base', 'Spanish for travel', 'Home espresso', 'Broadway audition prep', 'Bouldering V4', 'Sourdough baking', 'Off-road driving'];
    for (const others of [7, 8]) {
      const rows = [...titles.slice(0, others), 'Learn to sail'].map((title, index) => ({ id: title === 'Learn to sail' ? 'sail' : `t${index}`, title, origin: 'server', done: 1, total: 4 }));
      await withSwitcher(rows, async (page) => {
        await page.locator('#fixture [aria-haspopup="menu"]').focus();
        await page.keyboard.press('Enter');
        await page.getByRole('menuitem').filter({ hasText: titles[others - 1] }).waitFor();
        if (others === 8) await page.waitForFunction(() => document.activeElement?.matches('input[type="search"]'));
        assert.deepEqual(await searchMenu(page), {
          field: others === 8 ? '' : null,
          heading: others === 8 ? 'Your roadmaps · 9' : 'YOURS',
          rows: ['Learn to sail', ...titles.slice(0, others)],
          tinted: ['Learn to sail'],
          line: null,
          focus: others === 8 ? 'field' : 'title',
        });
      }, { engine });
    }
    await withSwitcher([...titles, 'Learn to sail'].map((title, index) => ({ id: `t${index}`, title, origin: 'server' })), async (page) => {
      await openMenu(page);
      const field = page.getByRole('searchbox', { name: 'Find a roadmap' });
      await field.waitFor();
      assert.deepEqual(await field.evaluate((input) => {
        const probe = document.createElement('span');
        probe.style.color = 'var(--field-focus-edge)';
        document.body.append(probe);
        const focusEdge = getComputedStyle(probe).color;
        probe.remove();
        const pill = input.parentElement;
        const style = getComputedStyle(pill);
        return {
          placeholder: input.placeholder, width: pill.getBoundingClientRect().width, height: pill.getBoundingClientRect().height,
          radius: style.borderTopLeftRadius, edge: [style.borderTopWidth, style.borderTopColor === focusEdge],
          text: `${getComputedStyle(input).fontSize}/${getComputedStyle(input).lineHeight}`, glyph: pill.querySelector('svg').getAttribute('class'),
        };
      }), { placeholder: 'Find a roadmap', width: 306, height: 32, radius: '999px', edge: ['1px', true], text: '13px/18px', glyph: 'lucide lucide-search st-board-find-glyph' });
    }, { engine });
  });

  test(`${engine}: typing finds roadmaps by title, marked and counted, and Enter opens the first match or, with nothing typed, closes the menu`, async () => {
    const rows = ['Run a 10k', 'Road cycling base', 'Spanish for travel', 'Home espresso', 'Broadway audition prep', 'Bouldering V4', 'Sourdough baking',
      'Off-road driving', 'Learn piano', 'Garden from seed', 'Model railroad layout', 'Watercolour basics', 'Learn to sail']
      .map((title, index) => ({ id: title === 'Learn to sail' ? 'sail' : `t${index}`, title, origin: 'server', done: 1, total: 4 }));
    await withSwitcher(rows, async (page) => {
      const trigger = page.locator('#fixture [aria-haspopup="menu"]');
      const opened = async () => {
        await openMenu(page);
        await page.waitForFunction(() => document.activeElement?.matches('input[type="search"]'));
      };
      await opened();
      await page.keyboard.type('road');
      await page.getByText('4 of 13 roadmaps', { exact: true }).waitFor();
      assert.deepEqual(await searchMenu(page), {
        field: 'road',
        heading: '4 of 13 roadmaps',
        rows: ['[Road] cycling base ↵', 'B[road]way audition prep', 'Off-[road] driving', 'Model rail[road] layout'],
        tinted: ['Road cycling base'],
        line: null,
        focus: 'field',
      });
      assert.deepEqual(await Promise.all(['Road cycling base', 'Broadway audition prep', 'Off-road driving', 'Model railroad layout']
        .map((name) => page.getByRole('menuitem', { name, exact: true }).count())), [1, 1, 1, 1]);
      if (process.env.WM_SWITCHER_SCREENSHOTS) await page.screenshot({ path: `${process.env.WM_SWITCHER_SCREENSHOTS}/${engine.toLowerCase()}-search-typing.png` });
      await page.keyboard.press('Enter');
      await page.getByRole('menu').waitFor({ state: 'detached' });
      assert.equal(await page.evaluate(() => location.hash), '#/app/t1');
      await opened();
      await page.keyboard.press('Enter');
      await page.getByRole('menu').waitFor({ state: 'detached' });
      assert.deepEqual([await trigger.evaluate((button) => document.activeElement === button), await page.evaluate(() => location.hash)], [true, '#/app/t1']);
      await opened();
      await page.keyboard.type('ba');
      await page.getByText('3 of 13 roadmaps', { exact: true }).waitFor();
      assert.deepEqual(await page.evaluate(() => window.events), ['open', 'search', 'switch', 'open', 'open', 'search']
        .map((step) => ({ name: 'roadmap_sheet', props: { step, door: 'switcher' } })));
    }, { engine });
  });

  test(`${engine}: ↓ and ↑ walk between the field and the rows, and a character typed on a row goes to the field`, async () => {
    const rows = ['Run a 10k', 'Road cycling base', 'Spanish for travel', 'Home espresso', 'Broadway audition prep', 'Bouldering V4', 'Sourdough baking',
      'Off-road driving', 'Learn piano', 'Garden from seed', 'Model railroad layout', 'Watercolour basics', 'Learn to sail']
      .map((title, index) => ({ id: title === 'Learn to sail' ? 'sail' : `t${index}`, title, origin: 'server', done: 1, total: 4 }));
    await withSwitcher(rows, async (page) => {
      await openMenu(page);
      await page.waitForFunction(() => document.activeElement?.matches('input[type="search"]'));
      const walked = [];
      for (const key of ['ArrowDown', 'ArrowDown', 'ArrowUp', 'ArrowUp', 'ArrowDown']) {
        await page.keyboard.press(key);
        walked.push(await page.evaluate(() => (document.activeElement.matches('input[type="search"]')
          ? 'field' : document.activeElement.querySelector('.st-switcher-name')?.textContent)));
      }
      assert.deepEqual(walked, ['Learn to sail', 'Run a 10k', 'Learn to sail', 'field', 'Learn to sail']);
      await page.keyboard.type('ki');
      await page.getByText('1 of 13 roadmaps', { exact: true }).waitFor();
      assert.deepEqual(await searchMenu(page), {
        field: 'ki', heading: '1 of 13 roadmaps', rows: ['Sourdough ba[ki]ng ↵'], tinted: ['Sourdough baking'], line: null, focus: 'field',
      });
    }, { engine });
  });

  test(`${engine}: no match offers Clear search, and Escape clears what is typed before it closes the menu onto the title`, async () => {
    const rows = ['Run a 10k', 'Road cycling base', 'Spanish for travel', 'Home espresso', 'Broadway audition prep', 'Bouldering V4', 'Sourdough baking',
      'Off-road driving', 'Learn piano', 'Garden from seed', 'Model railroad layout', 'Watercolour basics', 'Learn to sail']
      .map((title, index) => ({ id: title === 'Learn to sail' ? 'sail' : `t${index}`, title, origin: 'server', done: 1, total: 4 }));
    await withSwitcher(rows, async (page) => {
      const field = page.getByRole('searchbox', { name: 'Find a roadmap' });
      await openMenu(page);
      await page.waitForFunction(() => document.activeElement?.matches('input[type="search"]'));
      await page.keyboard.type('kayak');
      await page.getByText('0 of 13 roadmaps', { exact: true }).waitFor();
      assert.deepEqual(await searchMenu(page), { field: 'kayak', heading: '0 of 13 roadmaps', rows: [], tinted: [], line: 'No roadmaps match “kayak”', focus: 'field' });
      assert.deepEqual(await page.locator('.st-switcher-menu [role="group"] [role="menuitem"]').evaluateAll((items) => items.map((item) => ({
        name: item.textContent, glyph: item.querySelector('svg').getAttribute('class'), height: item.getBoundingClientRect().height,
      }))), [{ name: 'Clear search', glyph: 'lucide lucide-x', height: 36 }]);
      if (process.env.WM_SWITCHER_SCREENSHOTS) await page.screenshot({ path: `${process.env.WM_SWITCHER_SCREENSHOTS}/${engine.toLowerCase()}-search-no-match.png` });
      await page.keyboard.press('ArrowDown');
      assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Clear search');
      await page.keyboard.press('Enter');
      await page.getByText('Your roadmaps · 13', { exact: true }).waitFor();
      assert.deepEqual([await field.inputValue(), await field.evaluate((input) => input === document.activeElement)], ['', true]);
      for (const from of ['field', 'row']) {
        await page.keyboard.type('road');
        await page.getByText('4 of 13 roadmaps', { exact: true }).waitFor();
        if (from === 'row') await page.keyboard.press('ArrowDown');
        await page.keyboard.press('Escape');
        await page.getByText('Your roadmaps · 13', { exact: true }).waitFor();
        assert.deepEqual([from, await field.inputValue(), await field.evaluate((input) => input === document.activeElement)], [from, '', true]);
      }
      await page.keyboard.press('Escape');
      await page.getByRole('menu').waitFor({ state: 'detached' });
      assert.deepEqual(await page.evaluate(() => ({ title: document.activeElement.matches('#fixture [aria-haspopup="menu"]'), hash: location.hash, events: window.events })), {
        title: true, hash: '', events: ['open', 'search'].map((step) => ({ name: 'roadmap_sheet', props: { step, door: 'switcher' } })),
      });
    }, { engine });
  });

  test(`${engine}: a renamed match stays until the query changes, and a deleted match counts down and hands focus to the next match, then the field`, async () => {
    const rows = ['Run a 10k', 'Road cycling base', 'Spanish for travel', 'Home espresso', 'Broadway audition prep', 'Bouldering V4', 'Sourdough baking',
      'Off-road driving', 'Learn piano', 'Garden from seed', 'Model railroad layout', 'Watercolour basics', 'Learn to sail']
      .map((title, index) => ({ id: title === 'Learn to sail' ? 'sail' : `t${index}`, title, origin: 'server', done: 1, total: 4 }));
    await withSwitcher(rows, async (page) => {
      const focused = (name) => page.waitForFunction((label) => (label === 'field'
        ? document.activeElement?.matches('input[type="search"]')
        : (document.activeElement?.getAttribute('aria-label') ?? document.activeElement?.querySelector('.st-switcher-name')?.textContent) === label), name);
      await openMenu(page);
      await focused('field');
      await page.keyboard.type('road');
      await page.getByText('4 of 13 roadmaps', { exact: true }).waitFor();
      await page.getByRole('button', { name: 'Rename Road cycling base' }).focus();
      await page.waitForFunction(() => getComputedStyle(document.querySelector('.st-switcher-menu kbd')).opacity === '0');
      assert.deepEqual((await searchMenu(page)).rows, ['[Road] cycling base', 'B[road]way audition prep', 'Off-[road] driving', 'Model rail[road] layout']);
      await page.keyboard.press('Enter');
      await page.getByRole('textbox', { name: 'Tree name' }).fill('Cycling base');
      await page.keyboard.press('Enter');
      await focused('Rename Cycling base');
      assert.deepEqual(await searchMenu(page), {
        field: 'road',
        heading: '4 of 13 roadmaps',
        rows: ['Cycling base', 'B[road]way audition prep ↵', 'Off-[road] driving', 'Model rail[road] layout'],
        tinted: ['Broadway audition prep'],
        line: null,
        focus: 'Rename Cycling base',
      });
      await page.getByRole('searchbox', { name: 'Find a roadmap' }).fill('roa');
      await page.getByText('3 of 13 roadmaps', { exact: true }).waitFor();
      assert.deepEqual((await searchMenu(page)).rows, ['B[roa]dway audition prep ↵', 'Off-[roa]d driving', 'Model rail[roa]d layout']);
      const deleted = [];
      for (const [title, heading, next] of [
        ['Broadway audition prep', '2 of 12 roadmaps', 'Off-road driving'],
        ['Off-road driving', '1 of 11 roadmaps', 'Model railroad layout'],
        ['Model railroad layout', '0 of 10 roadmaps', 'field'],
      ]) {
        await page.getByRole('button', { name: `Delete ${title}` }).focus();
        await page.keyboard.press('Enter');
        await page.waitForFunction(() => document.activeElement?.dataset.switcherAction === 'confirm');
        await page.keyboard.press('Enter');
        await page.getByText(heading, { exact: true }).waitFor();
        await focused(next);
        await page.waitForFunction(() => [...document.querySelectorAll('.st-switcher-row:focus-within kbd')].every((kbd) => getComputedStyle(kbd).opacity === '0'));
        const { heading: counted, rows: listed, focus } = await searchMenu(page);
        deleted.push({ heading: counted, listed, focus });
      }
      assert.deepEqual(deleted, [
        { heading: '2 of 12 roadmaps', listed: ['Off-[roa]d driving', 'Model rail[roa]d layout'], focus: 'Off-road driving' },
        { heading: '1 of 11 roadmaps', listed: ['Model rail[roa]d layout'], focus: 'Model railroad layout' },
        { heading: '0 of 10 roadmaps', listed: [], focus: 'field' },
      ]);
      assert.deepEqual(await page.evaluate(() => ({ renames: window.renames, deletes: window.deletes, hash: location.hash, events: window.events })), {
        renames: [['t1', 'Cycling base']],
        deletes: [['t4'], ['t7'], ['t10']],
        hash: '',
        events: [
          ...['open', 'search', 'rename'].map((step) => ({ name: 'roadmap_sheet', props: { step, door: 'switcher' } })),
          ...Array.from({ length: 3 }, () => ({ name: 'roadmap_sheet', props: { step: 'delete', door: 'switcher', openers: 'none', place: 'account' } })),
        ],
      });
    }, { engine });
  });

  test(`${engine}: once its field has shown, the menu keeps it for the opening as the list drops to eight, by a delete or the list's late answer`, async () => {
    const rows = ['Run a 10k', 'Road cycling base', 'Spanish for travel', 'Home espresso', 'Broadway audition prep', 'Bouldering V4', 'Sourdough baking',
      'Off-road driving', 'Learn to sail'].map((title, index) => ({ id: title === 'Learn to sail' ? 'sail' : `t${index}`, title, origin: 'server', done: 1, total: 4 }));
    await withSwitcher(rows, async (page) => {
      await openMenu(page);
      await page.waitForFunction(() => document.activeElement?.matches('input[type="search"]'));
      await page.keyboard.type('espresso');
      await page.getByText('1 of 9 roadmaps', { exact: true }).waitFor();
      await page.getByRole('button', { name: 'Delete Home espresso' }).focus();
      await page.keyboard.press('Enter');
      await page.waitForFunction(() => document.activeElement?.dataset.switcherAction === 'confirm');
      await page.keyboard.press('Enter');
      await page.getByText('0 of 8 roadmaps', { exact: true }).waitFor();
      await page.waitForFunction(() => document.activeElement?.matches('input[type="search"]'));
      assert.deepEqual(await searchMenu(page), { field: 'espresso', heading: '0 of 8 roadmaps', rows: [], tinted: [], line: 'No roadmaps match “espresso”', focus: 'field' });
    }, { engine });
    await withSwitcher(rows, async (page) => {
      await openMenu(page);
      await page.waitForFunction(() => document.activeElement?.matches('input[type="search"]'));
      await page.keyboard.press('Escape');
      await page.getByRole('menu').waitFor({ state: 'detached' });
      await page.evaluate(() => { window.holdList = true; });
      await openMenu(page);
      await page.waitForFunction(() => document.activeElement?.matches('input[type="search"]'));
      await page.keyboard.type('ro');
      await page.getByText('3 of 9 roadmaps', { exact: true }).waitFor();
      await page.evaluate((eight) => window.answerList(eight), rows.slice(1));
      await page.getByText('3 of 8 roadmaps', { exact: true }).waitFor();
      assert.deepEqual(await searchMenu(page), {
        field: 'ro', heading: '3 of 8 roadmaps', rows: ['[Ro]ad cycling base ↵', 'B[ro]adway audition prep', 'Off-[ro]ad driving'],
        tinted: ['Road cycling base'], line: null, focus: 'field',
      });
    }, { engine });
  });

  test(`${engine}: one Escape takes back one thing, and typing puts a delete's question away`, async () => {
    const rows = ['Run a 10k', 'Road cycling base', 'Spanish for travel', 'Home espresso', 'Broadway audition prep', 'Bouldering V4', 'Sourdough baking',
      'Off-road driving', 'Learn piano', 'Garden from seed', 'Model railroad layout', 'Watercolour basics', 'Learn to sail']
      .map((title, index) => ({ id: title === 'Learn to sail' ? 'sail' : `t${index}`, title, origin: 'server', done: 1, total: 4 }));
    await withSwitcher(rows, async (page) => {
      const field = page.getByRole('searchbox', { name: 'Find a roadmap' });
      const ask = async () => {
        await page.getByRole('button', { name: 'Delete Home espresso' }).focus();
        await page.keyboard.press('Enter');
        await page.waitForFunction(() => document.activeElement?.dataset.switcherAction === 'confirm');
        await field.click();
      };
      const cleared = { field: '', heading: 'Your roadmaps · 13', rows: ['Learn to sail', 'Run a 10k', 'Road cycling base', 'Spanish for travel', 'Home espresso', 'Broadway audition prep', 'Bouldering V4',
          'Sourdough baking', 'Off-road driving', 'Learn piano', 'Garden from seed', 'Model railroad layout', 'Watercolour basics'], tinted: ['Learn to sail'], line: null, focus: 'field' };
      await openMenu(page);
      await page.waitForFunction(() => document.activeElement?.matches('input[type="search"]'));
      await page.keyboard.type('espresso');
      await page.getByText('1 of 13 roadmaps', { exact: true }).waitFor();
      await ask();
      await page.keyboard.press('Escape');
      await page.waitForFunction(() => document.activeElement?.dataset.switcherAction === 'delete');
      assert.deepEqual(await searchMenu(page), {
        field: 'espresso', heading: '1 of 13 roadmaps', rows: ['Home [espresso]'], tinted: ['Home espresso'], line: null, focus: 'Delete Home espresso',
      });
      await ask();
      await field.fill('road');
      await page.getByText('4 of 13 roadmaps', { exact: true }).waitFor();
      await page.getByRole('button', { name: 'Clear search', exact: true }).click();
      await page.getByText('Your roadmaps · 13', { exact: true }).waitFor();
      assert.deepEqual(await searchMenu(page), cleared);
      await ask();
      await field.fill('road');
      await page.getByText('4 of 13 roadmaps', { exact: true }).waitFor();
      await page.keyboard.press('Escape');
      await page.getByText('Your roadmaps · 13', { exact: true }).waitFor();
      assert.deepEqual(await searchMenu(page), cleared);
    }, { engine });
  });

  test(`${engine}: a long query that matches nothing wraps its line inside the menu, never sideways`, async () => {
    const rows = ['Run a 10k', 'Road cycling base', 'Spanish for travel', 'Home espresso', 'Broadway audition prep', 'Bouldering V4', 'Sourdough baking',
      'Off-road driving', 'Learn piano', 'Garden from seed', 'Model railroad layout', 'Watercolour basics', 'Learn to sail']
      .map((title, index) => ({ id: title === 'Learn to sail' ? 'sail' : `t${index}`, title, origin: 'server', done: 1, total: 4 }));
    await withSwitcher(rows, async (page) => {
      await openMenu(page);
      await page.getByRole('searchbox', { name: 'Find a roadmap' }).fill('x'.repeat(80));
      await page.getByText('0 of 13 roadmaps', { exact: true }).waitFor();
      assert.deepEqual(await page.locator('.st-switcher-menu').evaluate((surface) => {
        const rowsView = surface.querySelector('[role="group"]');
        const line = rowsView.querySelector('[role="status"]').getBoundingClientRect();
        return {
          sideways: [surface, rowsView].some((part) => part.scrollWidth > part.clientWidth),
          inside: line.right <= surface.getBoundingClientRect().right,
          wraps: line.height > 20,
        };
      }), { sideways: false, inside: true, wraps: true });
    }, { engine });
  });

  test(`${engine}: the field takes focus as a late list arrives only while focus stays on the title`, async () => {
    const rows = ['Run a 10k', 'Road cycling base', 'Spanish for travel', 'Home espresso', 'Broadway audition prep', 'Bouldering V4', 'Sourdough baking',
      'Off-road driving', 'Learn piano', 'Garden from seed', 'Model railroad layout', 'Watercolour basics', 'Learn to sail']
      .map((title, index) => ({ id: title === 'Learn to sail' ? 'sail' : `t${index}`, title, origin: 'server', done: 1, total: 4 }));
    for (const moved of [false, true]) {
      await withSwitcher(rows, async (page) => {
        await page.evaluate(() => { window.holdList = true; });
        await page.locator('#fixture [aria-haspopup="menu"]').focus();
        await page.keyboard.press('Enter');
        await page.getByRole('menu').waitFor();
        if (moved) await page.getByRole('menuitem', { name: 'New roadmap', exact: true }).focus();
        await page.evaluate((list) => window.answerList(list), rows);
        await page.getByText('Your roadmaps · 13', { exact: true }).waitFor();
        if (!moved) await page.waitForFunction(() => document.activeElement?.matches('input[type="search"]'));
        assert.deepEqual(await searchMenu(page), {
          field: '', heading: 'Your roadmaps · 13', rows: ['Learn to sail', 'Run a 10k', 'Road cycling base', 'Spanish for travel', 'Home espresso', 'Broadway audition prep', 'Bouldering V4',
          'Sourdough baking', 'Off-road driving', 'Learn piano', 'Garden from seed', 'Model railroad layout', 'Watercolour basics'], tinted: ['Learn to sail'], line: null, focus: moved ? 'New roadmap' : 'field',
        });
      }, { engine });
    }
  });

  test(`${engine}: a hovered row the query hides loses its tint when it is listed again`, async () => {
    const rows = ['Run a 10k', 'Road cycling base', 'Spanish for travel', 'Home espresso', 'Broadway audition prep', 'Bouldering V4', 'Sourdough baking',
      'Off-road driving', 'Learn piano', 'Garden from seed', 'Model railroad layout', 'Watercolour basics', 'Learn to sail']
      .map((title, index) => ({ id: title === 'Learn to sail' ? 'sail' : `t${index}`, title, origin: 'server', done: 1, total: 4 }));
    await withSwitcher(rows, async (page) => {
      await openMenu(page);
      await page.waitForFunction(() => document.activeElement?.matches('input[type="search"]'));
      await page.locator('.st-switcher-row', { hasText: 'Spanish for travel' }).hover();
      await page.getByRole('searchbox', { name: 'Find a roadmap' }).focus();
      await page.keyboard.type('road');
      await page.getByText('4 of 13 roadmaps', { exact: true }).waitFor();
      await page.keyboard.press('Escape');
      await page.getByText('Your roadmaps · 13', { exact: true }).waitFor();
      await page.mouse.move(700, 700);
      await page.waitForFunction(() => [...document.querySelectorAll('.st-switcher-row')].filter((row) => row.getAttribute('style').includes('--surface-hover')).length === 1);
      assert.deepEqual(await searchMenu(page), {
        field: '', heading: 'Your roadmaps · 13', rows: ['Learn to sail', 'Run a 10k', 'Road cycling base', 'Spanish for travel', 'Home espresso', 'Broadway audition prep', 'Bouldering V4',
          'Sourdough baking', 'Off-road driving', 'Learn piano', 'Garden from seed', 'Model railroad layout', 'Watercolour basics'], tinted: ['Learn to sail'], line: null, focus: 'field',
      });
    }, { engine });
  });

  test(`${engine}: a renamed row that no longer matches stays listed and counted, while ↵ and Enter go to the first row that matches`, async () => {
    const rows = ['Run a 10k', 'Road cycling base', 'Spanish for travel', 'Home espresso', 'Broadway audition prep', 'Bouldering V4', 'Sourdough baking',
      'Off-road driving', 'Learn piano', 'Garden from seed', 'Model railroad layout', 'Watercolour basics', 'Learn to sail']
      .map((title, index) => ({ id: title === 'Learn to sail' ? 'sail' : `t${index}`, title, origin: 'server', done: 1, total: 4 }));
    await withSwitcher(rows, async (page) => {
      await openMenu(page);
      await page.waitForFunction(() => document.activeElement?.matches('input[type="search"]'));
      await page.keyboard.type('road');
      await page.getByText('4 of 13 roadmaps', { exact: true }).waitFor();
      await page.getByRole('button', { name: 'Rename Road cycling base' }).focus();
      await page.keyboard.press('Enter');
      await page.getByRole('textbox', { name: 'Tree name' }).fill('Cycling base');
      await page.keyboard.press('Enter');
      await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === 'Rename Cycling base');
      await page.getByRole('searchbox', { name: 'Find a roadmap' }).focus();
      assert.deepEqual(await searchMenu(page), {
        field: 'road', heading: '4 of 13 roadmaps', rows: ['Cycling base', 'B[road]way audition prep ↵', 'Off-[road] driving', 'Model rail[road] layout'],
        tinted: ['Broadway audition prep'], line: null, focus: 'field',
      });
      await page.keyboard.press('Enter');
      await page.getByRole('menu').waitFor({ state: 'detached' });
      assert.deepEqual(await page.evaluate(() => ({ hash: location.hash, renames: window.renames })), { hash: '#/app/t4', renames: [['t1', 'Cycling base']] });
    }, { engine });
  });

  test(`${engine}: tablet touch exposes 44px switcher actions before hover`, async () => {
    await withSwitcher([{ id: 'sail', title: 'Learn to sail', origin: 'server' }], async (page) => {
      await page.locator('#fixture [aria-haspopup="menu"]').tap();
      const rename = page.getByRole('button', { name: 'Rename Learn to sail' });
      await rename.waitFor();
      assert.deepEqual(await rename.evaluate((button) => ({
        coarse: matchMedia('(pointer: coarse)').matches,
        opacity: getComputedStyle(button.parentElement).opacity,
        pointerEvents: getComputedStyle(button).pointerEvents,
        width: button.getBoundingClientRect().width,
        height: button.getBoundingClientRect().height,
      })), { coarse: true, opacity: '1', pointerEvents: 'auto', width: 44, height: 44 });
    }, { engine, width: 744, touch: true });
  });

  test(`${engine}: keyboard focus reveals the switcher actions without hover`, async () => {
    await withSwitcher([{ id: 'sail', title: 'Learn to sail', origin: 'server' }], async (page) => {
      await page.locator('#fixture [aria-haspopup="menu"]').focus();
      await page.keyboard.press('Enter');
      await page.getByRole('menuitem').first().waitFor();
      await page.keyboard.press(engine === 'WebKit' ? 'Alt+Tab' : 'Tab');
      await page.keyboard.press(engine === 'WebKit' ? 'Alt+Tab' : 'Tab');
      const rename = page.getByRole('button', { name: 'Rename Learn to sail' });
      await page.waitForFunction(() => getComputedStyle(document.activeElement.parentElement).opacity === '1');
      assert.deepEqual(await rename.evaluate((button) => ({
        focused: document.activeElement === button,
        opacity: getComputedStyle(button.parentElement).opacity,
        pointerEvents: getComputedStyle(button).pointerEvents,
        outline: getComputedStyle(button).outlineStyle,
      })), { focused: true, opacity: '1', pointerEvents: 'auto', outline: 'solid' });
      if (process.env.WM_SWITCHER_SCREENSHOTS) await page.screenshot({ path: `${process.env.WM_SWITCHER_SCREENSHOTS}/${engine.toLowerCase()}-keyboard-focus.png` });
    }, { engine, width: 744 });
  });

  test(`${engine}: tablet actions keep titles clear, hit their full targets, and respect row permissions`, async () => {
    const title = 'A very long roadmap title that must leave both row actions available';
    for (const width of [744, 834, 1023]) {
      await withSwitcher([
        { id: 'sail', title: 'Learn to sail', origin: 'server' },
        { id: 'long', title, origin: 'server' },
        { id: 'device', title: 'Device roadmap', origin: 'device', claimed: false },
        { id: 'claimed', title: 'Claimed roadmap', origin: 'device', claimed: true },
        { id: 'readonly', title: 'Read only roadmap' },
      ], async (page) => {
        await page.locator('#fixture [aria-haspopup="menu"]').tap();
        await page.getByRole('button', { name: `Rename ${title}` }).waitFor();
        assert.deepEqual(await page.locator('.st-switcher-actions button').evaluateAll((buttons) => buttons.map((button) => {
          const { x, y, width, height } = button.getBoundingClientRect();
          return {
            name: button.getAttribute('aria-label'), width, height,
            edges: [[2, height / 2], [width - 2, height / 2], [width / 2, 2], [width / 2, height - 2]]
              .every(([dx, dy]) => button.contains(document.elementFromPoint(x + dx, y + dy))),
          };
        })), ['Learn to sail', title, 'Device roadmap'].flatMap((name) => ['Rename', 'Delete'].map((action) => ({ name: `${action} ${name}`, width: 44, height: 44, edges: true }))));
        const longRow = page.getByRole('menuitem').filter({ hasText: title });
        assert.deepEqual(await longRow.evaluate((row) => {
          const name = row.querySelector('[title]');
          return { truncated: name.scrollWidth > name.clientWidth, clear: name.getBoundingClientRect().right < row.querySelector('button').getBoundingClientRect().left };
        }), { truncated: true, clear: true });
        if (process.env.WM_SWITCHER_SCREENSHOTS && width === 744) {
          await page.screenshot({ path: `${process.env.WM_SWITCHER_SCREENSHOTS}/${engine.toLowerCase()}-touch-light.png` });
          await page.evaluate(() => {
            document.documentElement.setAttribute('data-brand', 'roadmap');
            document.documentElement.setAttribute('data-theme', 'dark');
          });
          await page.waitForFunction(() => getComputedStyle(document.querySelector('.st-switcher-menu')).backgroundColor === 'rgb(23, 23, 25)');
          await page.screenshot({ path: `${process.env.WM_SWITCHER_SCREENSHOTS}/${engine.toLowerCase()}-touch-dark.png` });
        }
        assert.deepEqual(await page.evaluate(() => ({ renames: window.renames ?? [], deletes: window.deletes ?? [], hash: location.hash })), { renames: [], deletes: [], hash: '' });
      }, { engine, width, touch: true });
    }
  });

  test(`${engine}: rename and delete cancellation restore the row action before outer Escape closes`, async () => {
    await withSwitcher([{ id: 'sail', title: 'Learn to sail', origin: 'server' }], async (page) => {
      const tab = engine === 'WebKit' ? 'Alt+Tab' : 'Tab';
      const trigger = page.locator('#fixture [aria-haspopup="menu"]');
      await trigger.focus();
      await page.keyboard.press('Enter');
      await page.getByRole('menuitem').first().waitFor();
      await page.keyboard.press(tab);
      await page.keyboard.press(tab);
      await page.keyboard.press('Enter');
      const input = page.getByRole('textbox', { name: 'Tree name' });
      await input.waitFor();
      assert.deepEqual(await input.evaluate((field) => ({ focused: document.activeElement === field, start: field.selectionStart, end: field.selectionEnd })), { focused: true, start: 0, end: 13 });
      await input.fill('Cancelled title');
      if (process.env.WM_SWITCHER_SCREENSHOTS) await page.screenshot({ path: `${process.env.WM_SWITCHER_SCREENSHOTS}/${engine.toLowerCase()}-rename.png` });
      await page.keyboard.press('Escape');
      assert.equal(await page.getByRole('button', { name: 'Rename Learn to sail' }).evaluate((button) => document.activeElement === button), true);
      await page.keyboard.press(tab);
      await page.keyboard.press('Enter');
      assert.equal(await page.getByRole('button', { name: 'Delete', exact: true }).evaluate((button) => document.activeElement === button), true);
      assert.deepEqual(await page.locator('.st-switcher-confirm-actions button').evaluateAll((buttons) => buttons.map((button) => ({ name: button.textContent, width: button.getBoundingClientRect().width, height: button.getBoundingClientRect().height }))), [{ name: 'Delete', width: 84, height: 44 }, { name: 'Keep', width: 84, height: 44 }]);
      assert.equal(await page.getByRole('menuitem').first().textContent(), 'Delete Learn to sail? This can’t be undoneDeleteKeep');
      if (process.env.WM_SWITCHER_SCREENSHOTS) await page.screenshot({ path: `${process.env.WM_SWITCHER_SCREENSHOTS}/${engine.toLowerCase()}-delete-confirmation.png` });
      await page.keyboard.press(tab);
      await page.keyboard.press('Enter');
      const del = page.getByRole('button', { name: 'Delete Learn to sail' });
      assert.equal(await del.evaluate((button) => document.activeElement === button), true);
      await page.keyboard.press('Enter');
      await page.getByRole('button', { name: 'Keep' }).waitFor();
      await page.keyboard.press('Escape');
      assert.equal(await del.evaluate((button) => document.activeElement === button), true);
      assert.deepEqual(await page.evaluate(() => ({ renames: window.renames ?? [], deletes: window.deletes ?? [], hash: location.hash, events: window.events })), {
        renames: [], deletes: [], hash: '', events: [{ name: 'roadmap_sheet', props: { step: 'open', door: 'switcher' } }],
      });
      await page.keyboard.press('Escape');
      await page.getByRole('menu').waitFor({ state: 'detached' });
      assert.equal(await trigger.evaluate((button) => document.activeElement === button), true);
    }, { engine, width: 834 });
  });

  test(`${engine}: fine pointer reveal and existing desktop and phone action sizes stay intact`, async () => {
    for (const width of [743, 744, 1024, 1440]) {
      await withSwitcher([{ id: 'sail', title: 'Learn to sail', origin: 'server' }], async (page) => {
        await openMenu(page);
        const actions = page.locator('.st-switcher-actions');
        await actions.waitFor();
        assert.equal(await actions.evaluate((element) => getComputedStyle(element).opacity), '0');
        await page.getByRole('menuitem').first().hover();
        await page.waitForFunction(() => getComputedStyle(document.querySelector('.st-switcher-actions')).opacity === '1');
        assert.deepEqual(await page.getByRole('button', { name: 'Rename Learn to sail' }).evaluate((button) => ({ width: button.getBoundingClientRect().width, height: button.getBoundingClientRect().height })), { width: width === 744 ? 44 : 22, height: width === 744 ? 44 : 22 });
        await page.locator('#blank').hover();
        await page.waitForFunction(() => getComputedStyle(document.querySelector('.st-switcher-actions')).opacity === '0');
      }, { engine, width });
    }
  });

  test(`${engine}: row click and double click retain navigation and rename without an action activating the row`, async () => {
    await withSwitcher([{ id: 'other', title: 'Another roadmap', origin: 'server' }], async (page) => {
      await openMenu(page);
      const row = page.getByRole('menuitem').filter({ hasText: 'Another roadmap' });
      await row.locator('[title]').dblclick();
      await page.getByRole('textbox', { name: 'Tree name' }).waitFor();
      await page.waitForTimeout(250);
      assert.equal(await page.evaluate(() => location.hash), '');
      await page.keyboard.press('Escape');
      await row.locator('[title]').click();
      await page.getByRole('button', { name: 'Delete Another roadmap' }).click();
      await page.waitForTimeout(250);
      assert.equal(await page.getByRole('button', { name: 'Keep' }).count(), 1);
      assert.equal(await page.evaluate(() => location.hash), '');
      await page.getByRole('button', { name: 'Keep' }).click();
      await row.locator('[title]').click();
      await page.waitForFunction(() => location.hash === '#/app/other');
      assert.deepEqual(await page.evaluate(() => ({ renames: window.renames ?? [], deletes: window.deletes ?? [], events: window.events })), {
        renames: [], deletes: [], events: ['open', 'switch'].map((step) => ({ name: 'roadmap_sheet', props: { step, door: 'switcher' } })),
      });
    }, { engine, width: 834 });
  });
}

test('Chromium: Enter and Escape an input method composes with stay with it, and once it commits Enter opens the first match', async () => {
  const rows = ['Run a 10k', 'Road cycling base', 'Spanish for travel', 'Home espresso', 'Broadway audition prep', 'Bouldering V4', 'Sourdough baking',
    'Off-road driving', 'Learn piano', 'Garden from seed', 'Model railroad layout', 'Watercolour basics', 'Learn to sail']
    .map((title, index) => ({ id: title === 'Learn to sail' ? 'sail' : `t${index}`, title, origin: 'server', done: 1, total: 4 }));
  await withSwitcher(rows, async (page) => {
    await openMenu(page);
    await page.waitForFunction(() => document.activeElement?.matches('input[type="search"]'));
    const ime = await page.context().newCDPSession(page);
    await ime.send('Input.imeSetComposition', { text: 'road', selectionStart: 4, selectionEnd: 4 });
    await page.getByText('4 of 13 roadmaps', { exact: true }).waitFor();
    for (const key of ['Enter', 'Escape']) {
      await ime.send('Input.dispatchKeyEvent', { type: 'rawKeyDown', key, code: key, windowsVirtualKeyCode: 229, nativeVirtualKeyCode: 229 });
    }
    assert.deepEqual({ ...await searchMenu(page), hash: await page.evaluate(() => location.hash) }, {
      field: 'road', heading: '4 of 13 roadmaps', rows: ['[Road] cycling base ↵', 'B[road]way audition prep', 'Off-[road] driving', 'Model rail[road] layout'],
      tinted: ['Road cycling base'], line: null, focus: 'field', hash: '',
    });
    await ime.send('Input.insertText', { text: 'road' });
    await page.keyboard.press('Enter');
    await page.getByRole('menu').waitFor({ state: 'detached' });
    assert.deepEqual(await page.evaluate(() => ({ hash: location.hash, steps: window.events.map(({ props }) => props.step) })), {
      hash: '#/app/t1', steps: ['open', 'search', 'switch'],
    });
  });
});

for (const via of ['blank', 'escape']) {
  test(`Chromium: the identity TreeSwitcher returns focus on ${via} dismissal`, async () => {
    await withSwitcher([], async (page) => {
      const trigger = page.locator('#fixture [aria-haspopup="menu"]');
      await openMenu(page);
      const open = await trigger.evaluate((button) => ({
        fill: getComputedStyle(button).backgroundColor,
        gap: document.querySelector('.st-switcher-menu').getBoundingClientRect().top - button.getBoundingClientRect().bottom,
        left: document.querySelector('.st-switcher-menu').getBoundingClientRect().left - button.getBoundingClientRect().left,
      }));
      await page.getByRole('menuitem').first().focus();
      if (via === 'blank') await page.locator('#blank').click();
      if (via === 'escape') await page.keyboard.press('Escape');
      await page.getByRole('menu').waitFor({ state: 'detached' });
      // The title as I.01 and I.12 draw it: 20px semibold in a 32px pill with a 16px chevron, filled while its menu stands
      // 6px beneath it, flush with its left edge.
      assert.deepEqual(await trigger.evaluate((button, open) => {
        const style = getComputedStyle(button);
        const probe = document.createElement('i');
        probe.style.color = 'var(--surface-hover)';
        document.body.append(probe);
        const hover = getComputedStyle(probe).color;
        probe.remove();
        return {
          focused: document.activeElement === button,
          expanded: button.getAttribute('aria-expanded'),
          height: button.getBoundingClientRect().height,
          font: `${style.fontWeight} ${style.fontSize}/${style.lineHeight}`,
          radius: style.borderTopLeftRadius,
          resting: style.backgroundColor,
          open: { fill: open.fill === hover, gap: open.gap, left: open.left },
          caret: button.querySelector('svg').getBoundingClientRect().width,
        };
      }, open), { focused: true, expanded: 'false', height: 32, font: '600 20px/28px', radius: '999px', resting: 'rgba(0, 0, 0, 0)', open: { fill: true, gap: 6, left: 0 }, caret: 16 });
    });
  });
}
