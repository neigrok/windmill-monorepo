import { SYNC_STATUS, SYNC_OFFLINE_SHORT, ANONYMOUS_OWNER, ANONYMOUS_OWNER_SHORT } from '../../../src/products/roadmap/copy.js';
import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { chromium, webkit } from 'playwright';
import { createServer } from 'vite';
import { beacon, withBrowserErrors } from '../../products/roadmap/browserFixture.js';
import { catalogImports } from '../../../scripts/catalogs.js';

const root = fileURLToPath(new URL('../../../', import.meta.url));
const offline = { line: SYNC_STATUS.offline, short: SYNC_OFFLINE_SHORT, icon: 'offline', narrow: 'icon' };
const deviceLine = { line: ANONYMOUS_OWNER, short: ANONYMOUS_OWNER_SHORT };
const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import { Shell } from '/src/shell/chrome/Shell.jsx';
import { registerRoomStatus } from '/src/shell/roomStatus.js';
import { registerRoomActions } from '/src/shell/roomActions.jsx';
import { PRODUCTS } from '/src/shell/products.js';
import { Activity, Download, GitFork, Keyboard, Plus, Share2, Sparkles } from 'lucide-react';
import { focusRoomAction } from '/src/shell/roomActions.jsx';
import '/src/styles/global.css';
window.publish = (status) => {
  window.statusLease ??= registerRoomStatus();
  window.statusLease.publish(status);
  return () => { window.statusLease.release(); window.statusLease = null; };
};
const icons = { Activity, Download, GitFork, Keyboard, Plus, Share2, Sparkles };
window.focusRoomAction = focusRoomAction;
window.chosen = [];
window.publishActions = (actions) => {
  window.actionsLease ??= registerRoomActions();
  window.actionsLease.publish(actions.map((action) => ({ ...action, icon: icons[action.icon],
    onSelect: (opener) => window.chosen.push([action.id, opener?.getAttribute('aria-label') ?? opener?.textContent ?? null]) })));
};
const outside = () => React.createElement('button', { id: 'outside' }, 'Outside');
const query = new URLSearchParams(location.search);
const room = query.get('room') ?? (query.has('shared') ? 'roadmap' : null);
const props = { location: { pathname: room ? '/app/' + room : '/app', hash: '', search: '' } };
if (room === 'roadmap') {
  props.location = { pathname: '/', hash: '#/demo', search: '' };
  props.roomProduct = PRODUCTS.find((product) => product.id === 'roadmap');
} else if (room === 'home') {
  props.location.pathname = '/app';
} else if (!room) {
  props.neutral = { Component: outside };
}
createRoot(document.getElementById('root')).render(React.createElement(Shell, props));
`;
let server, origin;
const browsers = new Map();
const ready = (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-shell-status-test`,
    plugins: [catalogImports(), { name: 'shell-status-test', enforce: 'pre',
      resolveId(id, importer) {
        if (id === '/shell-status-entry.js') return '\0shell-status-entry';
        if (id === './ShellHome.jsx' && importer?.endsWith('/shell/chrome/Shell.jsx')) return '\0shell-status-room';
        if (importer?.endsWith('/routes.js') && ['./index.js', './JournalApp.jsx', './GymApp.jsx', './CanvasGhost.jsx', './RoutinesGhost.jsx'].includes(id)) return '\0shell-status-room';
        if (id.endsWith('/auth/AuthProvider.jsx')) return '\0shell-status-auth';
        if (id.endsWith('/auth/SignInDoor.jsx')) return '\0shell-status-door';
        if (id.endsWith('/telemetry/beacon.js')) return '\0shell-status-events';
      },
      load(id) {
        if (id === '\0shell-status-entry') return entry;
        if (id === '\0shell-status-room') return `import React from 'react'; const Room = () => React.createElement('button', { id: 'outside' }, 'Outside'); export { Room as SkillTreeApp, Room as JournalApp, Room as GymApp, Room as ShellHome, Room as CanvasGhost, Room as RoutinesGhost };`;
        if (id === '\0shell-status-auth') return `export const useAuth = () => ({ status: location.search.includes('ghost') ? 'ghost' : 'signed-in', user: location.search.includes('ghost') ? null : { name: 'Ada' }, signOut() {} });`;
        if (id === '\0shell-status-door') return `export const useSignInDoor = () => () => { window.signInOpened = true; }; export const useSignInDoorHost = () => () => {};`;
        if (id === '\0shell-status-events') return beacon;
      },
      configureServer(vite) {
        vite.middlewares.use('/shell-status-test', (_request, response) => {
          response.setHeader('Content-Type', 'text/html');
          response.end('<!doctype html><meta name="viewport" content="width=device-width"><div id="root"></div><script type="module" src="/shell-status-entry.js"></script>');
        });
      },
    }], optimizeDeps: { include: ['react', 'react-dom/client', 'lucide-react'] },
    server: { host: '127.0.0.1', port: 0, fs: { allow: [fileURLToPath(new URL('../../../../', import.meta.url))] } },
  });
  await server.listen(0);
  origin = `http://127.0.0.1:${server.httpServer.address().port}`;
})();
ready.catch(() => {});
after(async () => {
  for (const browser of browsers.values()) await browser.then((instance) => instance.close(), () => {});
  await server?.close();
});

async function visit(t, width, run, query = '', engine = chromium) {
  await ready;
  if (!browsers.has(engine)) browsers.set(engine, engine.launch({ headless: true }));
  const browser = await browsers.get(engine);
  const page = await browser.newPage({ viewport: { width, height: 900 }, colorScheme: query.includes('dark') ? 'dark' : 'light' });
  t.after(() => page.close());
  await withBrowserErrors(page, async () => {
    await page.goto(`${origin}/shell-status-test${query}`);
    await page.locator('.wm-head-seat button').waitFor();
    await page.evaluate(async () => {
      const family = getComputedStyle(document.querySelector('.wm-switch-btn')).fontFamily;
      await Promise.all([400, 500].map((weight) => document.fonts.load(`${weight} 12px ${family}`, 'Home Roadmap Journal Gym')));
      await document.fonts.ready;
    });
    await run(page);
  });
}

test('unpublished status leaves the entire header unchanged after a room clears', async (t) => {
  await visit(t, 1440, async (page) => {
    const before = await page.locator('.wm-head').evaluate((element) => element.outerHTML);
    assert.equal(await page.locator('.wm-room-status').count(), 0);
    await page.evaluate((status) => { window.releaseStatus = window.publish(status); }, offline);
    await page.locator('.wm-room-status').waitFor();
    await page.evaluate(() => window.releaseStatus());
    await page.locator('.wm-room-status').waitFor({ state: 'detached' });
    assert.equal(await page.locator('.wm-head').evaluate((element) => element.outerHTML), before);
  });
});

for (const width of [1440, 744, 390, 320]) {
  test(`the Shell status has the drawn form, full announcement and visible seat at ${width}`, async (t) => {
    await visit(t, width, async (page) => {
      await page.evaluate((status) => window.publish(status), offline);
      await page.locator('.wm-room-status').waitFor();
      assert.equal(await page.getByRole('status').getAttribute('aria-label'), null);
      assert.equal(await page.getByRole('status').textContent(), offline.line);
      assert.equal(await page.locator('.wm-room-status-full').isVisible(), width >= 1280);
      assert.equal(await page.locator('.wm-room-status-compact').isVisible(), width >= 360 && width < 1280);
      assert.equal(await page.locator('.wm-room-status-tap').isVisible(), width < 360);
      const seat = await page.locator('.wm-head-seat').boundingBox();
      assert.equal(seat.x >= 0 && seat.x + seat.width <= width, true);
      const nav = await page.locator('.wm-switch').boundingBox();
      const slot = await page.locator('.wm-room-status').boundingBox();
      assert.equal(nav.x + nav.width <= slot.x, true);
      for (const line of [SYNC_STATUS.saving, SYNC_STATUS.saved]) {
        await page.evaluate((line) => window.publish({ line, narrow: 'announce' }), line);
        await page.waitForFunction((line) => document.querySelector('[role="status"]')?.textContent === line, line);
        assert.equal(await page.locator('.wm-room-status-compact').isVisible(), width >= 360 && width < 1280);
        assert.equal(await page.locator('.wm-room-status-full').isVisible(), width >= 1280);
        assert.equal(await page.locator('.wm-room-status-announcement').evaluate((element) => getComputedStyle(element).clipPath), 'inset(50%)');
      }
    });
  });
}

// Where each part of the head stands, and whether they stand apart in order, inside the page.
async function headParts(page) {
  return page.evaluate(() => {
    const box = (selector) => {
      const element = document.querySelector(`.wm-head ${selector}`);
      if (!element || getComputedStyle(element).display === 'none') return null;
      const { left, right, top, bottom } = element.getBoundingClientRect();
      return { left, right, top, bottom };
    };
    // A part that draws nothing here, as a phone's idle status, has no box to keep apart.
    const parts = [box('.wm-head-mark'), box('.wm-switch'), box('.wm-room-status'), box('.wm-head-actions'), box('.wm-head-seat')]
      .filter((part) => part && part.right > part.left);
    return {
      mark: box('.wm-head-mark') !== null,
      parts: parts.length,
      apart: parts.every((part, index) => index === 0 || parts[index - 1].right <= part.left),
      inside: parts.every((part) => part.left >= 0 && part.right <= innerWidth),
      overflow: document.documentElement.scrollWidth > innerWidth,
      seatRight: box('.wm-head-seat').right,
      padding: parseFloat(getComputedStyle(document.querySelector('.wm-head')).paddingRight),
    };
  });
}

const visitorLease = [
  { id: 'share', label: 'Share roadmap', icon: 'Share2' },
  { id: 'fork', label: 'Fork', icon: 'GitFork', labelled: true },
];

for (const width of [390, 320]) {
  test(`a signed-out roadmap room gives the Sign in pill the mark's room and keeps its tabs, its ⋯ and the pill apart at ${width}`, async (t) => {
    await visit(t, width, async (page) => {
      await page.evaluate((lease) => window.publishActions(lease), visitorLease);
      await page.getByRole('button', { name: 'More actions', exact: true }).waitFor();
      const head = await headParts(page);
      assert.deepEqual({ ...head, seatRight: head.seatRight - (width - head.padding) }, {
        mark: false, parts: 3, apart: true, inside: true, overflow: false, seatRight: 0, padding: width > 480 ? 16 : 12,
      });
      assert.deepEqual(await page.locator('.wm-head-sign-in').evaluate((pill) => {
        const style = getComputedStyle(pill);
        return { height: pill.getBoundingClientRect().height, radius: style.borderTopLeftRadius, border: style.borderTopWidth, text: pill.textContent };
      }), { height: 32, radius: '999px', border: '1px', text: 'Sign in' });
      await page.getByRole('button', { name: 'Sign in', exact: true }).click();
      assert.equal(await page.evaluate(() => window.signInOpened), true);
    }, '?ghost&room=roadmap');
  });
}

// Each room's phone head as its people meet it, idle: what it leases, the status it holds and whether its seat is signed in.
const gymLease = [
  { id: 'share', label: 'Share log', icon: 'Share2' },
  { id: 'add', label: 'Add past workout', icon: 'Plus', labelled: true },
];
// The mark stands where nothing takes its room: a status that draws (Offline), the Sign in pill, or under 360 the room's ⋯.
const PHONE_HEADS = [
  ['a signed-in roadmap owner', '?room=roadmap', null, 'owner', (width) => width >= 360],
  ['a signed-in roadmap owner, offline', '?room=roadmap', offline, 'owner', () => false],
  ['a signed-out roadmap owner of a device roadmap', '?ghost&room=roadmap', { narrow: 'device' }, 'owner', () => false],
  ['a signed-in reader', '?room=roadmap', null, 'visitor', (width) => width >= 360],
  ['a signed-out reader', '?ghost&room=roadmap', null, 'visitor', () => false],
  ['gym, signed in', '?room=gym', undefined, 'gym', (width) => width >= 360],
  ['gym, signed out', '?ghost&room=gym', undefined, 'gym', (width) => width >= 360],
  ['home', '?room=home', undefined, null, () => true],
];

for (const width of [320, 360, 375, 390]) {
  for (const [who, query, status, lease, marked] of PHONE_HEADS) {
    // Offline's slot leaves the four tabs whole from 390; narrower they scroll with the current one in view (below).
    if (status === offline && width < 390) continue;
    test(`at ${width} the head shows ${who} all four room tabs whole, beside its other parts, ${marked(width) ? 'after' : 'without'} the mark`, async (t) => {
      await visit(t, width, async (page) => {
        if (lease) await page.evaluate((actions) => window.publishActions(actions), { owner: ownerLease, visitor: visitorLease, gym: gymLease }[lease]);
        if (status !== undefined) await page.evaluate((held) => window.publish(held), status);
        if (lease) await page.getByRole('button', { name: 'More actions', exact: true }).waitFor();
        const head = await headParts(page);
        assert.deepEqual({ mark: head.mark, apart: head.apart, inside: head.inside, overflow: head.overflow, tabs: await page.locator('.wm-switch').evaluate((nav) => {
          const box = nav.getBoundingClientRect();
          return {
            scrolls: nav.scrollWidth > nav.clientWidth,
            whole: [...nav.querySelectorAll('.wm-switch-btn')].map((tab) => {
              const own = tab.getBoundingClientRect();
              return own.left >= box.left && own.right <= box.right;
            }),
          };
        }) }, { mark: marked(width), apart: true, inside: true, overflow: false, tabs: { scrolls: false, whole: [true, true, true, true] } });
      }, query);
    });
  }
}

test('the current room\'s tab stands in view as a window narrows from wide to 320 while its tabs must scroll', async (t) => {
  await visit(t, 1440, async (page) => {
    await page.evaluate((actions) => window.publishActions(actions), visitorLease);
    await page.evaluate((held) => window.publish(held), offline);
    await page.setViewportSize({ width: 320, height: 900 });
    await page.waitForFunction(() => getComputedStyle(document.querySelector('.wm-head-actions-narrow')).display !== 'none');
    await page.waitForTimeout(100);
    assert.deepEqual(await page.locator('.wm-switch').evaluate((nav) => {
      const box = nav.getBoundingClientRect();
      const current = nav.querySelector('[aria-current="page"]').getBoundingClientRect();
      // A scroll position is whole pixels, so the tab may stand a fraction of one past the edge it was scrolled to.
      return { scrolls: nav.scrollWidth > nav.clientWidth, current: Math.round(current.left) >= Math.round(box.left) && Math.round(current.right) <= Math.round(box.right) };
    }), { scrolls: true, current: true });
  }, '?ghost&room=gym');
});

const ownerLease = [
  { id: 'share', label: 'Share roadmap', icon: 'Share2' },
  { id: 'coach', label: 'Coach', icon: 'Sparkles' },
  { id: 'new-step', label: 'New step', icon: 'Plus', labelled: true },
  { id: 'activity', label: 'Activity', icon: 'Activity', overflow: true, keys: 'A' },
];

for (const width of [390, 360, 320]) {
  for (const [who, query, status] of [['signed-out', '?ghost&room=roadmap', { narrow: 'device' }], ['signed-in', '?room=roadmap', offline]]) {
    test(`a ${who} roadmap owner's phone head keeps its tabs, its status slot, its ⋯ and its seat apart at ${width}`, async (t) => {
      await visit(t, width, async (page) => {
        await page.evaluate((lease) => window.publishActions(lease), ownerLease);
        await page.evaluate((status) => window.publish(status), status);
        await page.locator('.wm-room-status').waitFor({ state: 'attached' });
        const head = await headParts(page);
        // The device's line is said below a phone's head, so its status draws nothing there; offline draws its slot.
        assert.deepEqual({ ...head, seatRight: head.seatRight - (width - head.padding) }, {
          mark: false, parts: status === offline ? 4 : 3, apart: true, inside: true, overflow: false, seatRight: 0, padding: 12,
        });
        assert.equal(await page.locator('.wm-switch-btn[aria-current="page"]').evaluate((tab) => {
          const nav = tab.parentElement.getBoundingClientRect();
          const box = tab.getBoundingClientRect();
          return box.left >= nav.left && box.right <= nav.right;
        }), true, 'the current room\'s tab stands in view');
      }, query);
    });
  }
}

for (const width of [760, 1024]) {
  for (const query of ['?room=roadmap', '?room=roadmap&ghost']) {
    test(`at ${width} a room's every verb, its ⋯ and the seat stand apart beside the tabs, inside the page ${query}`, async (t) => {
      await visit(t, width, async (page) => {
        await page.evaluate((lease) => window.publishActions(lease), ownerLease);
        await page.getByRole('button', { name: 'More actions', exact: true }).waitFor();
        const head = await headParts(page);
        assert.deepEqual({ ...head, seatRight: head.seatRight - (width - head.padding) }, {
          mark: true, parts: 4, apart: true, inside: true, overflow: false, seatRight: 0, padding: 16,
        });
        assert.equal(await page.locator('.wm-head-labelled').evaluate((box) => box.getBoundingClientRect().height), 35, 'New step keeps its words on one line');
      }, query);
    });
  }
}

for (const room of ['home', 'roadmap', 'journal', 'gym']) {
  test(`from 744 ${room} shows its mark at the left edge and its tabs at the head's centre`, async (t) => {
    await visit(t, 744, async (page) => {
      assert.deepEqual(await page.evaluate(() => {
        const mark = document.querySelector('.wm-head-mark').getBoundingClientRect();
        const nav = document.querySelector('.wm-switch').getBoundingClientRect();
        return { markLeft: mark.left, markWidth: mark.width, centre: Math.round(nav.left + nav.width / 2) };
      }), { markLeft: 16, markWidth: 32, centre: 372 });
    }, `?room=${room}&ghost`);
  });
}

test('the icon tooltip closes after four seconds, a second tap, and an outside tap', async (t) => {
  await visit(t, 320, async (page) => {
    const start = new Date('2026-11-03T12:00:00Z');
    await page.clock.install({ time: new Date(start.getTime() - 60000) });
    await page.clock.pauseAt(start);
    await page.evaluate((status) => window.publish(status), offline);
    const tap = page.getByRole('button', { name: offline.line, exact: true });
    await tap.click();
    await page.getByRole('tooltip').waitFor();
    assert.equal(await tap.getAttribute('aria-describedby'), null);
    assert.equal(await page.getByRole('tooltip').textContent(), offline.line);
    const box = await page.getByRole('tooltip').boundingBox();
    assert.equal(box.x >= 0 && box.x + box.width <= 320, true);
    await page.clock.runFor(3999);
    assert.equal(await page.getByRole('tooltip').count(), 1);
    await page.clock.runFor(1);
    await page.getByRole('tooltip').waitFor({ state: 'detached' });
    await tap.click();
    await page.getByRole('tooltip').waitFor();
    await tap.click();
    await page.getByRole('tooltip').waitFor({ state: 'detached' });
    await tap.click();
    await page.getByRole('tooltip').waitFor();
    await page.locator('#outside').click();
    await page.getByRole('tooltip').waitFor({ state: 'detached' });
  });
});

const overflowLease = [
  { id: 'share', label: 'Share roadmap', icon: 'Share2' },
  { id: 'coach', label: 'Coach', icon: 'Sparkles' },
  { id: 'new-step', label: 'New step', icon: 'Plus', labelled: true },
  { id: 'activity', label: 'Activity', icon: 'Activity', overflow: true, keys: 'A' },
  { id: 'export', label: 'Export', icon: 'Download', overflow: true },
  { id: 'shortcuts', label: 'Keyboard shortcuts', icon: 'Keyboard', overflow: true, keys: '?' },
];

for (const width of [1440, 390]) {
  test(`a room's overflow verbs open from the head's one ⋯ at ${width}`, async (t) => {
    await visit(t, width, async (page) => {
      await page.evaluate((lease) => window.publishActions(lease), overflowLease);
      const head = page.getByRole('banner');
      const more = head.getByRole('button', { name: 'More actions', exact: true });
      await more.waitFor();
      assert.deepEqual(await head.locator('.wm-head-actions').getByRole('button').evaluateAll((buttons) => buttons.map((button) => ({
        name: button.getAttribute('aria-label') ?? button.textContent, popup: button.getAttribute('aria-haspopup'), expanded: button.getAttribute('aria-expanded'),
      }))), width >= 760 ? [
        { name: 'Share roadmap', popup: null, expanded: null },
        { name: 'Coach', popup: null, expanded: null },
        { name: 'New step', popup: null, expanded: null },
        { name: 'More actions', popup: 'menu', expanded: 'false' },
      ] : [{ name: 'More actions', popup: 'menu', expanded: 'false' }]);
      const seat = await page.locator('.wm-head-seat').boundingBox();
      const opener = await more.boundingBox();
      assert.equal(opener.x + opener.width <= seat.x, true, 'the ⋯ stands before the seat');

      await more.click();
      const menu = page.getByRole('menu');
      await menu.waitFor();
      assert.equal(await more.getAttribute('aria-expanded'), 'true');
      assert.deepEqual(await menu.locator('[role="menuitem"], [role="separator"]').evaluateAll((rows) => rows.map((row) => (
        row.getAttribute('role') === 'separator' ? '—' : {
          words: [...row.childNodes].filter((node) => node.nodeType === Node.TEXT_NODE).map((node) => node.textContent).join(''),
          keys: row.getAttribute('aria-keyshortcuts'),
          mark: row.querySelector('kbd')?.textContent ?? null,
        }))),
      width >= 760 ? [
        { words: 'Activity', keys: 'A', mark: 'A' },
        { words: 'Export', keys: null, mark: null },
        { words: 'Keyboard shortcuts', keys: '?', mark: '?' },
      ] : [
        { words: 'New step', keys: null, mark: null },
        { words: 'Coach', keys: null, mark: null },
        { words: 'Share roadmap', keys: null, mark: null },
        '—',
        { words: 'Activity', keys: null, mark: null },
        { words: 'Export', keys: null, mark: null },
        { words: 'Keyboard shortcuts', keys: null, mark: null },
      ]);
      assert.deepEqual({ width: opener.width, height: opener.height }, { width: 32, height: 32 }, 'the ⋯ is the same 32px pill at every width');
      const list = await menu.boundingBox();
      assert.equal(list.x >= 0 && list.x + list.width <= width && list.y > opener.y, true, 'the list drops from the ⋯, inside the page');
      assert.deepEqual({ gap: list.y - (opener.y + opener.height), right: list.x + list.width - (opener.x + opener.width) }, { gap: 6, right: 0 });

      await menu.getByRole('menuitem', { name: 'Activity', exact: true }).click();
      await menu.waitFor({ state: 'detached' });
      const focused = () => page.evaluate(() => ({ name: document.activeElement?.getAttribute('aria-label') ?? null, popup: document.activeElement?.getAttribute('aria-haspopup') ?? null }));
      assert.deepEqual(await focused(), { name: 'More actions', popup: 'menu' }, 'a row that leaves focus nowhere hands it back to the ⋯');
      await page.keyboard.press('Enter');
      await menu.waitFor();
      assert.equal(await page.evaluate(() => document.activeElement.getAttribute('role')), 'menuitem', 'opened from the keyboard, it starts on its first row');
      await page.keyboard.press('Enter');
      await menu.waitFor({ state: 'detached' });
      assert.deepEqual(await focused(), { name: 'More actions', popup: 'menu' }, 'and so does a row run from the keyboard');
      if (width >= 760) await head.getByRole('button', { name: 'Share roadmap', exact: true }).click();
      const first = width >= 760 ? 'activity' : 'new-step';
      assert.deepEqual(await page.evaluate(() => window.chosen), width >= 760
        ? [['activity', null], [first, null], ['share', 'Share roadmap']] : [['activity', null], [first, null]]);

      const focusedBy = (id) => page.evaluate((id) => ({ took: window.focusRoomAction(id),
        name: document.activeElement?.getAttribute('aria-label') ?? document.activeElement?.textContent }), id);
      assert.deepEqual(await focusedBy('share'), { took: true, name: width >= 760 ? 'Share roadmap' : 'More actions' },
        'focus goes back to the action\'s own control where the head shows it, else to the ⋯ that holds it');
      assert.deepEqual(await focusedBy('new-step'), { took: true, name: width >= 760 ? 'New step' : 'More actions' });
      assert.deepEqual(await focusedBy('activity'), { took: true, name: 'More actions' });
    }, '?room=gym');
  });
}

test('the live region stays mounted across status changes and equal publication makes no mutation', async (t) => {
  await visit(t, 744, async (page) => {
    await page.evaluate((line) => window.publish({ line, narrow: 'announce' }), SYNC_STATUS.saving);
    await page.waitForFunction((line) => document.querySelector('[role="status"]')?.textContent === line, SYNC_STATUS.saving);
    await page.evaluate((line) => {
      window.liveRegion = document.querySelector('[role="status"]');
      window.mutations = [];
      new MutationObserver((records) => window.mutations.push(...records.map((record) => record.type)))
        .observe(window.liveRegion, { attributes: true, childList: true, characterData: true, subtree: true });
      window.publish({ line, narrow: 'announce' });
    }, SYNC_STATUS.saved);
    await page.waitForFunction((line) => document.querySelector('[role="status"]')?.textContent === line, SYNC_STATUS.saved);
    assert.equal(await page.evaluate(() => window.liveRegion === document.querySelector('[role="status"]')), true);
    assert.equal(await page.evaluate(() => window.mutations.length), 1);
    await page.evaluate((line) => { window.mutations = []; window.publish({ line, narrow: 'announce' }); }, SYNC_STATUS.saved);
    assert.deepEqual(await page.evaluate(() => window.mutations), []);
  });
});

test('the longest device line and account seat fit together at 744', async (t) => {
  await visit(t, 744, async (page) => {
    await page.evaluate((status) => window.publish(status), deviceLine);
    await page.waitForFunction((line) => document.querySelector('[role="status"]')?.textContent === line, ANONYMOUS_OWNER);
    const nav = await page.locator('.wm-switch').boundingBox();
    const slot = await page.locator('.wm-room-status').boundingBox();
    const seat = await page.locator('.wm-head-seat').boundingBox();
    assert.equal(nav.x + nav.width <= slot.x, true);
    assert.equal(slot.x + slot.width <= seat.x, true);
    assert.equal(seat.x + seat.width <= 744, true);
    await page.getByRole('button', { name: 'Sign in', exact: true }).click();
    assert.equal(await page.evaluate(() => window.signInOpened), true);
  }, '?ghost');
});


for (const width of [390, 320]) {
  test(`registered idle, saving and saved keep the same phone chrome after the mark, drawing no slot, and offline draws its slot in the mark's room at ${width}`, async (t) => {
    await visit(t, width, async (page) => {
      await page.evaluate(() => window.publish(null));
      await page.getByRole('status').waitFor({ state: 'attached' });
      const geometry = () => page.evaluate(() => {
        const box = (selector) => {
          const { x, y, width, height } = document.querySelector(selector).getBoundingClientRect();
          return { x, y, width, height };
        };
        return {
          mark: getComputedStyle(document.querySelector('.wm-head-mark')).display,
          nav: box('.wm-switch'), slot: box('.wm-room-status'), seat: box('.wm-head-seat'),
        };
      });
      const idle = await geometry();
      assert.equal(idle.mark, 'flex');
      assert.equal(idle.slot.width, 0);
      await page.evaluate(() => { window.originalRegion = document.querySelector('[role="status"]'); });
      for (const status of [{ line: SYNC_STATUS.saving, narrow: 'announce' }, { line: SYNC_STATUS.saved, narrow: 'announce' }, null, offline, null]) {
        await page.evaluate((status) => window.publish(status), status);
        await page.waitForFunction((line) => document.querySelector('[role="status"]')?.textContent === line, status?.line ?? '');
        const now = await geometry();
        if (status === offline) {
          assert.deepEqual({ mark: now.mark, slot: now.slot.width, apart: now.nav.x + now.nav.width <= now.slot.x && now.slot.x + now.slot.width <= now.seat.x },
            { mark: 'none', slot: width < 360 ? 44 : 72, apart: true });
        } else assert.deepEqual(now, idle);
        assert.equal(await page.evaluate(() => window.originalRegion === document.querySelector('[role="status"]')), true);
      }
    });
  });
}

for (const status of [offline, deviceLine]) {
  test(`first publication ${status.line} adds text to an already committed live region`, async (t) => {
    await visit(t, 744, async (page) => {
      await page.evaluate((status) => {
        window.announcementChanges = [];
        const observer = new MutationObserver((records) => {
          for (const record of records) {
            if (record.target.nodeType !== Node.ELEMENT_NODE || record.target.getAttribute('role') !== 'status') continue;
            window.announcementChanges.push({
              type: record.type,
              added: [...record.addedNodes].map((node) => ({ type: node.nodeType, text: node.textContent })),
            });
          }
        });
        observer.observe(document.querySelector('.wm-head'), { childList: true, subtree: true });
        window.publish(status);
      }, status);
      await page.waitForFunction((line) => document.querySelector('[role="status"]')?.textContent === line, status.line);
      assert.deepEqual(await page.evaluate(() => window.announcementChanges), [
        { type: 'childList', added: [{ type: 3, text: status.line }] },
      ]);
    });
  });
}


for (const width of [744, 1440]) {
  for (const query of ['', '?ghost']) {
    test(`registered desktop room links stay fixed through every status at ${width} ${query}`, async (t) => {
      await visit(t, width, async (page) => {
        await page.evaluate(() => window.publish(null));
        await page.locator('.wm-room-status').waitFor({ state: 'attached' });
        const navigation = await page.locator('.wm-switch').boundingBox();
        for (const status of [{ line: SYNC_STATUS.saving }, { line: SYNC_STATUS.saved }, offline, deviceLine, null]) {
          await page.evaluate((status) => window.publish(status), status);
          await page.waitForFunction((line) => document.querySelector('.wm-room-status-full')?.textContent === line, status?.line ?? '');
          assert.deepEqual(await page.locator('.wm-switch').boundingBox(), navigation);
          assert.deepEqual(await page.evaluate(() => {
            const nav = document.querySelector('.wm-switch').getBoundingClientRect();
            const slot = document.querySelector('.wm-room-status').getBoundingClientRect();
            const seat = document.querySelector('.wm-head-seat').getBoundingClientRect();
            const line = document.querySelector(innerWidth < 1280 ? '.wm-room-status-compact' : '.wm-room-status-full').getBoundingClientRect();
            return { navClear: nav.right <= slot.left, seatClear: slot.right <= seat.left,
              lineFits: line.width <= slot.width, seatFits: seat.right <= innerWidth };
          }), { navClear: true, seatClear: true, lineFits: true, seatFits: true });
        }
      }, query);
    });
  }
}

const linkBoxesByBand = new Map();

// The wide head as drawn (Roadmap I.01): the mark at the left edge, the room tabs as 30px pills at the head's centre, and at
// its end the status, 16px before a seat that ends 16px from the page's edge. Below 1280 the status says its short form.
async function assertWideGeometry(page, { width, room, ghost, status, engine }) {
  const { actual, expected } = await page.evaluate(({ width, room, ghost, status }) => {
    const shell = document.querySelector('.wm-shell');
    const head = document.querySelector('.wm-head');
    const nav = document.querySelector('.wm-switch');
    const seat = document.querySelector('.wm-head-seat');
    const control = seat.querySelector('button');
    const slot = document.querySelector('.wm-room-status');
    const probe = document.createElement('span');
    probe.style.position = 'absolute';
    probe.style.whiteSpace = 'nowrap';
    probe.style.visibility = 'hidden';
    shell.append(probe);
    const color = (token, property = 'color') => {
      probe.style[property] = `var(${token})`;
      const value = getComputedStyle(probe)[property];
      probe.style[property] = '';
      return value;
    };
    const primary = color('--text-primary');
    const secondary = color('--text-secondary');
    const card = color('--surface-card', 'backgroundColor');
    // Layout rounds to a sixty-fourth of a pixel: a measure within half a pixel of the drawn one is the drawn one.
    const near = (measured, drawn) => (Math.abs(measured - drawn) <= 0.5 ? drawn : measured);
    const drawnLinks = [...nav.querySelectorAll('a')].map((link) => {
      probe.style.fontFamily = getComputedStyle(link).fontFamily;
      probe.style.fontSize = '13px';
      probe.style.fontWeight = '500';
      probe.style.lineHeight = '18px';
      probe.textContent = link.textContent;
      return { link, width: probe.getBoundingClientRect().width + 26 };
    });
    const navWidth = drawnLinks.reduce((sum, { width }) => sum + width, 0) + 2 * (drawnLinks.length - 1);
    let left = width / 2 - navWidth / 2;
    const expectedLinks = [];
    const links = drawnLinks.map(({ link, width: drawn }) => {
      const style = getComputedStyle(link);
      const box = link.getBoundingClientRect();
      const current = link.textContent.toLowerCase() === room;
      expectedLinks.push({
        left, width: drawn, height: 30,
        fontSize: '13px', lineHeight: '18px', fontWeight: current ? '500' : '400',
        color: current ? primary : secondary, background: current ? card : 'rgba(0, 0, 0, 0)',
        current: current ? 'page' : null, label: link.textContent,
      });
      const measured = {
        left: near(box.left, left), width: near(box.width, drawn), height: box.height,
        fontSize: style.fontSize, lineHeight: style.lineHeight, fontWeight: style.fontWeight,
        color: style.color, background: style.backgroundColor,
        current: link.getAttribute('aria-current'), label: link.dataset.label,
      };
      left += drawn + 2;
      return measured;
    });
    const seatBox = control.getBoundingClientRect();
    const mark = document.querySelector('.wm-head-mark').getBoundingClientRect();
    probe.remove();
    const short = width < 1280;
    const signIn = ghost && (room === 'roadmap' || status !== null);
    const actual = {
      links,
      headHeight: head.getBoundingClientRect().height,
      mark: { left: mark.left, width: mark.width, height: mark.height },
      status: slot ? {
        form: getComputedStyle(slot.querySelector(short ? '.wm-room-status-compact' : '.wm-room-status-full')).display !== 'none' ? (short ? 'short' : 'full') : 'hidden',
        right: slot.getBoundingClientRect().right,
      } : null,
      seat: {
        right: seatBox.right, height: seatBox.height,
        avatarWidth: signIn ? null : seatBox.width,
        count: seat.querySelectorAll('button').length,
        tabIndex: control.tabIndex,
        visible: getComputedStyle(control).visibility,
        signIn: control.classList.contains('wm-head-sign-in'),
      },
      order: [...head.children].map((element) => element.classList[0]),
      end: [...head.querySelector('.wm-head-end').children].map((element) => element.classList[0]),
      clear: nav.getBoundingClientRect().right <= (slot?.getBoundingClientRect().left ?? seatBox.left),
      overflow: document.documentElement.scrollWidth > innerWidth,
    };
    const expected = {
      links: expectedLinks,
      headHeight: 52,
      mark: { left: 16, width: 32, height: 44 },
      status: status ? { form: short ? 'short' : 'full', right: seatBox.left - 16 } : null,
      seat: { right: width - 16, height: signIn ? 32 : 44, avatarWidth: signIn ? null : 44, count: 1, tabIndex: 0, visible: 'visible', signIn },
      order: ['wm-head-mark', 'wm-switch', 'wm-head-end'],
      end: [...(status ? ['wm-room-status'] : []), 'wm-head-seat'],
      clear: true,
      overflow: false,
    };
    return { actual, expected };
  }, { width, room, ghost, status });
  assert.deepEqual(actual, expected);
  const boxes = actual.links.map(({ left, width, height }) => ({ left, width, height }));
  const band = `${engine.name()}:${width}`;
  if (!linkBoxesByBand.has(band)) linkBoxesByBand.set(band, boxes);
  assert.deepEqual(boxes, linkBoxesByBand.get(band));
}

for (const [engine, widths] of [[chromium, [744, 1024, 1440]], [webkit, [1024]]]) {
  for (const width of widths) {
    for (const room of ['home', 'roadmap', 'journal', 'gym']) {
      for (const ghost of [false, true]) {
        test(`${engine.name()} keeps every link fixed in ${room}, ${ghost ? 'ghost' : 'signed in'}, at ${width}`, async (t) => {
          await visit(t, width, async (page) => {
            await assertWideGeometry(page, { width, room, ghost, status: null, engine });
            for (const status of [{ line: SYNC_STATUS.saving }, { line: SYNC_STATUS.saved }, offline, deviceLine]) {
              await page.evaluate((status) => window.publish(status), status);
              await page.waitForFunction((line) => document.querySelector('[role="status"]')?.textContent === line, status.line);
              await page.evaluate(() => document.fonts.ready);
              await assertWideGeometry(page, { width, room, ghost, status, engine });
            }
          }, `?room=${room}${ghost ? '&ghost' : ''}`, engine);
        });
      }
    }
  }
}

for (const room of ['home', 'roadmap', 'journal', 'gym']) {
  test(`dark ${room} uses scoped tokens and the same wide geometry`, async (t) => {
    await visit(t, 1440, async (page) => {
      assert.equal(await page.locator('.wm-shell').getAttribute('data-theme'), 'dark');
      await assertWideGeometry(page, { width: 1440, room, ghost: true, status: null, engine: chromium });
      await page.evaluate((status) => window.publish(status), offline);
      await page.waitForFunction((line) => document.querySelector('[role="status"]')?.textContent === line, offline.line);
      await page.evaluate(() => document.fonts.ready);
      await assertWideGeometry(page, { width: 1440, room, ghost: true, status: offline, engine: chromium });
    }, `?room=${room}&ghost&dark`);
  });
}

for (const width of [390, 320]) {
  for (const room of ['home', 'journal', 'gym']) {
    test(`${room} retains its phone mark and avatar at ${width}`, async (t) => {
      await visit(t, width, async (page) => {
        assert.deepEqual(await page.evaluate(() => ({
          mark: getComputedStyle(document.querySelector('.wm-head-mark')).display,
          avatar: document.querySelectorAll('.wm-head-seat button[aria-expanded]').length,
          signIn: document.querySelectorAll('.wm-head-sign-in').length,
        })), { mark: 'flex', avatar: 1, signIn: 0 });
      }, `?room=${room}&ghost`);
    });
  }
}

for (const engine of [chromium, webkit]) {
  for (const width of [600, 743, 744]) {
    for (const ghost of [false, true]) {
      test(`${engine.name()} keeps the ${ghost ? 'ghost' : 'signed-in'} account popover eight pixels below its visual at ${width}`, async (t) => {
        await visit(t, width, async (page) => {
          await page.emulateMedia({ reducedMotion: 'reduce' });
          const control = page.locator('.wm-account-seat button[aria-expanded]');
          await control.dispatchEvent('click');
          await page.waitForFunction(() => document.querySelector('.wm-account-seat button[aria-expanded]')?.getAttribute('aria-expanded') === 'true');
          const geometry = await control.evaluate((button) => {
            const target = button.getBoundingClientRect();
            const visual = button.firstElementChild.getBoundingClientRect();
            const popover = document.getElementById(button.getAttribute('aria-controls')).getBoundingClientRect();
            return {
              target: [target.width, target.height],
              visual: [visual.width, visual.height],
              inset: [visual.left - target.left, visual.top - target.top],
              popoverGap: popover.top - visual.bottom,
              rightOffset: popover.right - target.right,
            };
          });
          const size = width >= 744 ? 44 : 30;
          const inset = (size - 30) / 2;
          assert.deepEqual(geometry, {
            target: [size, size], visual: [30, 30], inset: [inset, inset], popoverGap: 8, rightOffset: 0,
          });
        }, `?room=home${ghost ? '&ghost' : ''}`, engine);
      });
    }
  }
}
