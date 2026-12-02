import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { fileURLToPath } from 'node:url';
import { chromium, webkit } from 'playwright';
import { createServer } from 'vite';
import { beacon, withBrowserErrors } from '../browserFixture.js';

// The Share popover as the head hangs it: a 52px head whose Share icon is the anchor, a room below it with a control of
// its own and bare ground, and the dialog's visibility written into the page instead of to a server.
const root = fileURLToPath(new URL('../../../../', import.meta.url));
const entry = `
import React, { useState } from 'react';
import { createRoot } from 'react-dom/client';
import { flushSync } from 'react-dom';
import { Share2 } from 'lucide-react';
import '/src/styles/global.css';
import { ShareDialog } from '/src/products/roadmap/share/ShareDialog.jsx';
const e = React.createElement;
function Room({ visibility: first, mine, menu }) {
  const [shown, setShown] = useState(null);
  const [visibility, setVisibility] = useState(first);
  const select = (anchor) => { window.selects += 1; setShown({ anchor }); };
  return e(React.Fragment, null,
    e('header', { style: { position: 'fixed', inset: '0 0 auto 0', height: 52, display: 'flex', justifyContent: 'flex-end', alignItems: 'center', padding: '0 233px 0 16px', boxSizing: 'border-box', background: 'var(--surface-canvas)' } },
      e('button', { id: 'share', type: 'button', 'aria-label': 'Share roadmap', style: { width: 32, height: 32 }, onClick: (event) => select(menu ? null : event.currentTarget) }, e(Share2, { size: 16 }))),
    e('main', { style: { paddingTop: 300 } }, e('button', { id: 'outside', type: 'button' }, 'A step'), e('p', { id: 'ground', style: { height: 200 } }, 'Ground')),
    e(ShareDialog, { open: shown !== null, anchor: shown?.anchor ?? null, onClose: () => setShown(null), treeId: 't_sail', visibility, mine, title: 'Learn to sail',
      onStanceChange: setVisibility,
      writeVisibility: async (_id, next) => {
        window.writes.push(next);
        if (window.hold) await new Promise((resolve, reject) => { window.release = (refused) => (refused ? reject(new Error('Private refusal text')) : resolve()); });
        if (window.refuse) throw new Error('Private refusal text');
      } }));
}
const app = createRoot(document.getElementById('root'));
window.mount = (props) => {
  window.selects = 0;
  window.writes = [];
  window.copied = [];
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async (text) => { window.copied.push(text); } } });
  flushSync(() => app.render(e(Room, props)));
};
window.entryReady = true;
`;

let server, origin;
const browsers = new Map();
const ready = (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-share-popover-test`,
    plugins: [{ name: 'share-popover-test', enforce: 'pre',
      resolveId(id) {
        if (id === '/share-popover-entry.js') return '\0share-popover-entry';
        if (id.endsWith('/telemetry/beacon.js')) return '\0share-popover-events';
        if (id.endsWith('/telemetry/sentry.js')) return '\0share-popover-issues';
      },
      load(id) {
        if (id === '\0share-popover-entry') return entry;
        if (id === '\0share-popover-events') return beacon;
        if (id === '\0share-popover-issues') return 'export function captureError(...args) { (window.issues ??= []).push(args[1]); }';
      },
      configureServer(vite) {
        vite.middlewares.use('/share-popover-test', (_request, response) => {
          response.setHeader('Content-Type', 'text/html');
          response.end('<!doctype html><html data-brand="roadmap"><meta name="viewport" content="width=device-width"><title>Share test</title><div id="root"></div><script type="module" src="/share-popover-entry.js"></script></html>');
        });
      },
    }], optimizeDeps: { include: ['react', 'react-dom/client', 'lucide-react'] }, server: { host: '127.0.0.1', port: 0 } });
  const listening = once(server.httpServer, 'listening');
  server.httpServer.listen(0, '127.0.0.1');
  await listening;
  origin = `http://127.0.0.1:${server.httpServer.address().port}`;
})();
ready.catch(() => {});
after(async () => {
  for (const browser of browsers.values()) await browser.close();
  await server?.close();
});

async function visit(t, props, run, { engine = chromium, theme = 'light' } = {}) {
  await ready;
  if (!browsers.has(engine)) browsers.set(engine, await engine.launch({ headless: true }));
  const page = await browsers.get(engine).newPage({ viewport: { width: 1440, height: 900 }, reducedMotion: 'reduce' });
  page.setDefaultTimeout(10000);
  t.after(() => page.close());
  await withBrowserErrors(page, async () => {
    await page.goto(`${origin}/share-popover-test`);
    await page.waitForFunction(() => window.entryReady);
    await page.evaluate((value) => document.documentElement.setAttribute('data-theme', value), theme);
    await page.evaluate((mounted) => window.mount(mounted), props);
    await run(page);
  });
}

const share = (page) => page.locator('#share');
const popover = (page) => page.getByRole('dialog', { name: 'Share roadmap', exact: true });
const focused = (page) => page.evaluate(() => document.activeElement.getAttribute('aria-label') || document.activeElement.id || document.activeElement.textContent);
const events = (page) => page.evaluate(() => window.events ?? []);

// The popover as a person meets it: where it hangs from the icon, its frame, what it says and offers, and what holds focus.
const reading = (page) => popover(page).evaluate((dialog) => {
  const box = dialog.getBoundingClientRect();
  const icon = document.getElementById('share').getBoundingClientRect();
  const style = getComputedStyle(dialog);
  const status = dialog.querySelector('[role="status"]');
  return {
    modal: dialog.getAttribute('aria-modal'),
    below: box.top - icon.bottom,
    flush: box.right - icon.right,
    width: box.width,
    radius: style.borderRadius,
    heading: document.getElementById(dialog.getAttribute('aria-labelledby')).tagName,
    said: dialog.querySelector('p').textContent,
    link: dialog.querySelector('input')?.value ?? null,
    buttons: [...dialog.querySelectorAll('button')].map((button) => [button.getAttribute('aria-label') ?? button.textContent, button.disabled]),
    status: status?.textContent ?? null,
    focus: document.activeElement.getAttribute('aria-label') ?? document.activeElement.textContent,
  };
});

for (const engine of [chromium, webkit]) {
  test(`${engine.name()}: the head's Share icon hangs a popover under itself for a private roadmap's owner, with focus on its first button`, async (t) => {
    await visit(t, { visibility: 'private', mine: true }, async (page) => {
      await share(page).click();
      await popover(page).waitFor();
      assert.deepEqual(await reading(page), {
        modal: 'true', below: 6, flush: 0, width: 360, radius: '12px', heading: 'H2',
        said: 'Publishing makes this roadmap public. Anyone can view and fork it, and it can appear in the public gallery.',
        link: null, buttons: [['Close', false], ['Publish and copy link', false]], status: '', focus: 'Close',
      });
      const tab = engine === webkit ? 'Alt+Tab' : 'Tab';
      const stops = [];
      for (let press = 0; press < 3; press += 1) {
        await page.keyboard.press(tab);
        stops.push(await focused(page));
      }
      await page.keyboard.press(engine === webkit ? 'Alt+Shift+Tab' : 'Shift+Tab');
      stops.push(await focused(page));
      assert.deepEqual(stops, ['Publish and copy link', 'Close', 'Publish and copy link', 'Close']);
      assert.deepEqual(await page.evaluate(() => [window.selects, window.writes]), [1, []]);
    }, { engine });
  });
}

test('Chromium: publishing from the popover copies the link, says so in the row and widens it to hold the link; Make private says the roadmap is private', async (t) => {
  await visit(t, { visibility: 'private', mine: true }, async (page) => {
    await share(page).click();
    await popover(page).getByRole('button', { name: 'Publish and copy link' }).click();
    await popover(page).getByRole('status').filter({ hasText: 'Link copied.' }).waitFor();
    assert.deepEqual(await reading(page), {
      modal: 'true', below: 6, flush: 0, width: 388, radius: '12px', heading: 'H2',
      said: 'This roadmap is public. Anyone can view and fork it, and it can appear in the public gallery.',
      link: `${origin}/t/t_sail`, buttons: [['Close', false], ['Copy link', false], ['Make private', false]], status: 'Link copied.', focus: 'Copy link',
    });
    assert.deepEqual(await page.evaluate(() => [window.writes, window.copied]), [['public'], [`${origin}/t/t_sail`]]);
    await popover(page).getByRole('button', { name: 'Make private' }).click();
    await popover(page).getByRole('status').filter({ hasText: 'Roadmap is private. Only you can view it.' }).waitFor();
    assert.deepEqual({
      link: await popover(page).locator('input').count(),
      width: (await popover(page).boundingBox()).width,
      focusHeld: await popover(page).evaluate((dialog) => dialog.contains(document.activeElement)),
    }, { link: 0, width: 360, focusHeld: true });
    assert.deepEqual(await events(page), [
      { name: 'roadmap_verb', props: { verb: 'share', step: 'publish', outcome: 'ok' } },
      { name: 'link_copy', props: {} },
      { name: 'roadmap_verb', props: { verb: 'share', step: 'private', outcome: 'ok' } },
    ]);
  });
});

test('Chromium: a refused publish says why in the popover and leaves Publish to try again', async (t) => {
  await visit(t, { visibility: 'private', mine: true }, async (page) => {
    await page.evaluate(() => { window.refuse = true; });
    await share(page).click();
    await popover(page).getByRole('button', { name: 'Publish and copy link' }).click();
    const alert = popover(page).getByRole('alert');
    await alert.waitFor();
    assert.deepEqual({ alert: await alert.textContent(), ...(await reading(page)) }, {
      alert: 'Private refusal text. Try again.',
      modal: 'true', below: 6, flush: 0, width: 360, radius: '12px', heading: 'H2',
      said: 'Publishing makes this roadmap public. Anyone can view and fork it, and it can appear in the public gallery.',
      link: null, buttons: [['Close', false], ['Publish and copy link', false]], status: '', focus: 'Publish and copy link',
    });
    assert.deepEqual(await events(page), [{ name: 'roadmap_verb', props: { verb: 'share', step: 'publish', outcome: 'failed' } }]);
    assert.deepEqual(await page.evaluate(() => window.issues), ['roadmap-share']);
  });
});

test('Chromium: Escape, the × and a press on the ground close the popover and hand focus back to the Share icon', async (t) => {
  await visit(t, { visibility: 'public', mine: true }, async (page) => {
    const closed = [];
    for (const way of ['Escape', 'close', 'ground']) {
      await share(page).click();
      await popover(page).waitFor();
      if (way === 'Escape') await page.keyboard.press('Escape');
      if (way === 'close') await popover(page).getByRole('button', { name: 'Close' }).click();
      if (way === 'ground') await page.locator('#ground').click();
      await popover(page).waitFor({ state: 'detached' });
      await page.waitForFunction(() => document.activeElement.id === 'share');
      closed.push(way);
    }
    assert.deepEqual(closed, ['Escape', 'close', 'ground']);
    assert.deepEqual(await page.evaluate(() => [window.selects, window.writes, document.querySelectorAll('[aria-modal="true"]').length]), [3, [], 0]);
  });
});

test('Chromium: while a visibility write is on its way the popover holds against Escape, the ×, the ground and the Share icon, and says its refusal when it comes', async (t) => {
  await visit(t, { visibility: 'public', mine: true }, async (page) => {
    await page.evaluate(() => { window.hold = true; });
    await share(page).click();
    await popover(page).getByRole('button', { name: 'Make private' }).click();
    await page.waitForFunction(() => typeof window.release === 'function');
    await page.keyboard.press('Escape');
    await popover(page).getByRole('button', { name: 'Close' }).click({ force: true });
    await page.locator('#ground').click();
    await share(page).click();
    const held = { open: await popover(page).count(), selects: await page.evaluate(() => window.selects),
      close: await popover(page).getByRole('button', { name: 'Close' }).getAttribute('aria-disabled') };
    await page.evaluate(() => window.release(true));
    const alert = popover(page).getByRole('alert');
    await alert.waitFor();
    assert.deepEqual({ held, alert: await alert.textContent(), writes: await page.evaluate(() => window.writes), events: await events(page),
      close: await popover(page).getByRole('button', { name: 'Close' }).getAttribute('aria-disabled') }, {
      held: { open: 1, selects: 1, close: 'true' }, alert: 'Private refusal text. Try again.', writes: ['private'],
      events: [{ name: 'roadmap_verb', props: { verb: 'share', step: 'private', outcome: 'failed' } }], close: null,
    });
    await page.keyboard.press('Escape');
    await popover(page).waitFor({ state: 'detached' });
  });
});

test('Chromium: the popover closes when its Share icon stops being drawn, as a narrowing head folds it away', async (t) => {
  await visit(t, { visibility: 'public', mine: true }, async (page) => {
    await share(page).click();
    await popover(page).waitFor();
    await page.evaluate(() => { document.getElementById('share').style.display = 'none'; });
    await page.setViewportSize({ width: 1400, height: 900 });
    await popover(page).waitFor({ state: 'detached' });
    assert.deepEqual(await page.evaluate(() => [window.selects, document.querySelectorAll('[aria-modal="true"]').length]), [1, 0]);
  });
});

test('Chromium: held for a write while its Share icon folds away, the popover moves inside the window at its top right and says the refusal there', async (t) => {
  await visit(t, { visibility: 'public', mine: true }, async (page) => {
    await page.evaluate(() => { window.hold = true; });
    await share(page).click();
    await popover(page).getByRole('button', { name: 'Make private' }).click();
    await page.waitForFunction(() => typeof window.release === 'function');
    const top = await popover(page).evaluate((box) => box.getBoundingClientRect().top);
    await page.evaluate(() => { document.getElementById('share').style.display = 'none'; });
    await page.setViewportSize({ width: 700, height: 900 });
    const inside = () => popover(page).evaluate((box, inset) => {
      const { left, right, top: at } = box.getBoundingClientRect();
      return { left: left >= inset, right: Math.round(innerWidth - right), top: at };
    }, 16);
    await page.waitForFunction(() => document.querySelector('[aria-modal="true"]').getBoundingClientRect().right <= innerWidth - 16);
    const held = await inside();
    await page.evaluate(() => window.release(true));
    const alert = popover(page).getByRole('alert');
    await alert.waitFor();
    assert.deepEqual({ held, refused: await inside(), alert: await alert.textContent(), focus: await popover(page).evaluate((box) => box.contains(document.activeElement)) }, {
      held: { left: true, right: 16, top }, refused: { left: true, right: 16, top }, alert: 'Private refusal text. Try again.', focus: true,
    });
    await page.setViewportSize({ width: 701, height: 900 });
    await popover(page).waitFor({ state: 'detached' });
  });
});

test('Chromium: a press on the Share icon while the popover stands closes it without opening it again, and a press on another control keeps that control', async (t) => {
  await visit(t, { visibility: 'public', mine: true }, async (page) => {
    await share(page).click();
    await popover(page).waitFor();
    await share(page).click();
    await popover(page).waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement.id === 'share');
    assert.equal(await page.evaluate(() => window.selects), 1);
    await share(page).click();
    await popover(page).waitFor();
    await page.locator('#outside').click();
    await popover(page).waitFor({ state: 'detached' });
    assert.deepEqual(await page.evaluate(() => [window.selects, document.activeElement.id]), [2, 'outside']);
  });
});

test('Chromium: a visitor\'s public roadmap offers Copy link alone, and a roadmap that is not public offers nothing to copy', async (t) => {
  await visit(t, { visibility: 'public', mine: false }, async (page) => {
    await share(page).click();
    assert.deepEqual((await reading(page)).buttons, [['Close', false], ['Copy link', false]]);
    await popover(page).getByRole('button', { name: 'Copy link' }).click();
    await popover(page).getByRole('status').filter({ hasText: 'Link copied.' }).waitFor();
  });
  await visit(t, { visibility: 'private', mine: false }, async (page) => {
    await share(page).click();
    const read = await reading(page);
    assert.deepEqual([read.said, read.buttons, read.focus], ['This roadmap is private. Only its owner can publish it.', [['Close', false], ['Copy link', true]], 'Close']);
  });
});

test('Chromium: from a menu row, which hands no anchor, Share is the centred dialog it was', async (t) => {
  await visit(t, { visibility: 'public', mine: true, menu: true }, async (page) => {
    await share(page).click();
    await popover(page).waitFor();
    const box = await popover(page).boundingBox();
    assert.deepEqual({ centred: Math.round(box.x + box.width / 2), width: box.width, popover: await page.locator('.st-share-popover').count() }, { centred: 720, width: 640, popover: 0 });
  });
});

for (const theme of ['light', 'dark']) {
  test(`Chromium: the popover's ${theme === 'light' ? 'Day' : 'Night'} face, private and public, for the record beside I.07`, async (t) => {
    for (const visibility of ['private', 'public']) {
      await visit(t, { visibility, mine: true }, async (page) => {
        await share(page).click();
        if (visibility === 'public') {
          await popover(page).getByRole('button', { name: 'Copy link' }).click();
          await popover(page).getByRole('status').filter({ hasText: 'Link copied.' }).waitFor();
        }
        await page.mouse.move(0, 899);
        const frame = await popover(page).evaluate((dialog) => {
          const resolved = (property, token) => {
            const probe = document.createElement('span');
            probe.style[property] = `var(${token})`;
            document.body.append(probe);
            const value = getComputedStyle(probe)[property];
            probe.remove();
            return value;
          };
          const style = getComputedStyle(dialog);
          return {
            ground: style.backgroundColor === resolved('backgroundColor', '--surface-card'),
            edge: [style.borderTopWidth, style.borderTopColor === resolved('color', '--border-default')],
            ink: getComputedStyle(dialog.querySelectorAll('button')[1]).backgroundColor === resolved('backgroundColor', '--text-primary'),
          };
        });
        assert.deepEqual(frame, { ground: true, edge: ['1px', true], ink: true });
        if (process.env.SHARE_ARTIFACT_DIR) {
          const box = await popover(page).boundingBox();
          await page.screenshot({ path: `${process.env.SHARE_ARTIFACT_DIR}/share-${visibility}-${theme}.png`,
            clip: { x: box.x - 40, y: 0, width: box.width + 80, height: box.y + box.height + 40 } });
        }
      }, { theme });
    }
  });
}
