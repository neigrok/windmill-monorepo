import { SYNC_STATUS, ANONYMOUS_OWNER } from '../../../src/products/roadmap/copy.js';
import test from 'node:test';
import assert from 'node:assert/strict';
import { deviceLine, offline, startShellHost, visit } from './shellHost.js';

startShellHost('shell');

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
        assert.equal(await page.locator('.wm-head-labelled').evaluate((box) => box.getBoundingClientRect().height), 36, 'New step keeps its words on one line');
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
