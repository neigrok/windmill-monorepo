import { SYNC_STATUS } from '../../../src/products/roadmap/copy.js';
import test from 'node:test';
import assert from 'node:assert/strict';
import { chromium, webkit } from 'playwright';
import { deviceLine, offline, startShellHost, visit } from './shellHost.js';

startShellHost('shell-geometry');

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
