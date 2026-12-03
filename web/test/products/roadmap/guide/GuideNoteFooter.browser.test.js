import test from 'node:test';
import assert from 'node:assert/strict';
import { chromium, webkit } from 'playwright';
import { withBrowserErrors } from '../browserFixture.js';
import {
  ELSEWHERE, GUIDE, WORDS, caretState, complaintsOf, events, field, guideRow, hostGuideSurfaces, issues, open, prose, sent,
  sessionDoor, settled,
} from './guideSurfacesHost.js';

hostGuideSurfaces({ cache: 'guide-footer-test' });

const tint = (page, selector, token) => page.locator(selector).evaluate((element, name) => {
  const probe = document.createElement('span');
  probe.style.backgroundColor = `var(${name})`;
  element.append(probe);
  const expected = getComputedStyle(probe).backgroundColor;
  probe.remove();
  return getComputedStyle(element).backgroundColor === expected;
}, token);
// The icon a line draws: which one, its size, and its stroke as drawn, in px.
const strokeOf = (page, selector) => page.locator(selector).evaluate((icon) => {
  const size = icon.getBoundingClientRect().width;
  return { name: [...icon.classList].find((name) => name.startsWith('lucide-')), size, stroke: Math.round(Number(icon.getAttribute('stroke-width')) * size / 24 * 100) / 100 };
});
// A clipboard either engine can read back: what the note wrote, in order.
const readableClipboard = (page) => page.evaluate(() => {
  window.copied = [];
  Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: async (text) => { window.copied.push(text); } } });
});

for (const engine of [chromium, webkit]) {
  test(`${engine.name()}: a save the session did not take says so in one line with Try again, which runs the save again, and editing restores Save`, async () => {
    const page = await open({ guide: GUIDE }, { engine });
    const complaints = complaintsOf(page);
    try {
      await sessionDoor(page, ['untaken', 'untaken', 'taken']);
      await (await guideRow(page)).click();
      await page.getByRole('button', { name: 'Edit guide' }).click();
      await page.keyboard.type(' Written');
      const fieldBox = () => field(page).evaluate((box) => [getComputedStyle(box).borderTopWidth, getComputedStyle(box).paddingTop]);
      const written = await fieldBox();
      await page.getByRole('button', { name: 'Save' }).click();
      const line = page.getByRole('alert');
      await line.waitFor();
      await settled(page);
      assert.deepEqual({
        line: await line.textContent(),
        footer: await page.locator('.st-guide-footer').textContent(),
        focus: await page.evaluate(() => document.activeElement.textContent),
        draft: await field(page).inputValue(),
        held: await field(page).evaluate((box) => box.readOnly),
        described: await field(page).evaluate((box) => box.getAttribute('aria-describedby') === document.querySelector('[role="alert"]').id),
        block: await page.locator('.st-guide-closing').evaluate((block) => {
          const [box, footer, act] = [block, block.parentElement, block.querySelector('.st-guide-actions > :last-child')].map((element) => element.getBoundingClientRect());
          return { around: [act.top - box.top, box.bottom - act.bottom, box.right - act.right], fills: box.width === footer.width };
        }),
        tinted: await tint(page, '.st-guide-closing', '--color-danger-bg'),
        icon: await strokeOf(page, '[role="alert"] > svg'),
        field: {
          box: await fieldBox(),
          fits: await field(page).evaluate((box) => box.scrollHeight === box.clientHeight),
          plainEdge: await field(page).evaluate((box) => {
            const probe = document.createElement('div');
            probe.style.border = '1px solid var(--border-default)';
            box.after(probe);
            const matches = getComputedStyle(box).borderTopColor === getComputedStyle(probe).borderTopColor;
            probe.remove();
            return matches;
          }),
        },
        issues: await issues(page),
      }, {
        line: 'Couldn’t save just now. Try again in a moment.',
        footer: 'Couldn’t save just now. Try again in a moment.CancelTry again',
        focus: 'Try again',
        draft: `${GUIDE} Written`,
        held: false,
        described: true,
        block: { around: [14, 14, 14], fills: true },
        tinted: true,
        icon: { name: 'lucide-circle-alert', size: 20, stroke: 1.67 },
        field: { box: written, fits: true, plainEdge: true },
        issues: [],
      });
      const stops = [];
      for (let press = 0; press < 3; press += 1) {
        await page.keyboard.press('Tab');
        stops.push(await page.evaluate(() => (document.activeElement.tagName === 'TEXTAREA' ? 'TEXTAREA' : document.activeElement.getAttribute('aria-label') ?? document.activeElement.textContent)));
      }
      assert.deepEqual(stops, ['Close', 'TEXTAREA', 'Cancel']);
      await page.getByRole('button', { name: 'Try again' }).focus();
      await page.keyboard.press('Enter');
      await page.waitForFunction(() => window.events.filter(({ props }) => props.outcome === 'failed').length === 2);
      assert.equal(await page.locator('.st-guide-footer').textContent(), 'Couldn’t save just now. Try again in a moment.CancelTry again');
      await field(page).fill(`${GUIDE} Rewritten`);
      assert.deepEqual({ line: await line.count(), footer: await page.locator('.st-guide-footer').textContent() },
        { line: 0, footer: 'Your agents and people you share this tree with can read the guide.CancelSave' });
      await page.keyboard.press('Meta+Enter');
      await page.getByRole('dialog', { name: 'Guide', exact: true }).waitFor();
      assert.deepEqual(await sent(page), [`${GUIDE} Written`, `${GUIDE} Written`, `${GUIDE} Rewritten`]);
      assert.deepEqual((await events(page)).slice(2), [
        { step: 'save', outcome: 'failed', length: '1-500', reason: 'device' },
        { step: 'retry', reason: 'device' },
        { step: 'save', outcome: 'failed', length: '1-500', reason: 'device' },
        { step: 'save', outcome: 'saved', length: '1-500' },
      ]);
      assert.deepEqual(await issues(page), []);
      const told = JSON.stringify([await page.evaluate(() => window.events), await issues(page), complaints]);
      for (const word of WORDS) assert.equal(told.includes(word), false, word);
      assert.deepEqual(complaints, []);
    } finally { await page.close(); }
  });

  test(`${engine.name()}: on a phone a refused save offers Copy draft, which copies the whole draft; Done returns to Copy draft with the draft kept, and leaving it still asks`, async () => {
    const page = await open({ guide: GUIDE, band: 'phone' },
      { engine, width: 390, height: 844, permissions: engine === chromium ? ['clipboard-read', 'clipboard-write'] : [] });
    const complaints = complaintsOf(page);
    try {
      await sessionDoor(page, ['refused']);
      if (engine === webkit) await readableClipboard(page);
      await page.getByRole('button', { name: 'Guide: One step a week.' }).click();
      await page.getByRole('button', { name: 'Edit guide' }).click();
      await page.keyboard.type(' Written');
      await page.getByRole('button', { name: 'Save' }).click();
      const line = page.getByRole('alert');
      await line.waitFor();
      await settled(page);
      assert.deepEqual({
        footer: await page.locator('.st-guide-footer').textContent(),
        focus: await page.evaluate(() => document.activeElement.textContent),
        ring: await page.evaluate(() => getComputedStyle(document.activeElement).outlineStyle),
        draft: await field(page).inputValue(),
        tinted: await tint(page, '[role="alert"]', '--color-danger-bg'),
        icon: await strokeOf(page, '[role="alert"] > svg'),
        ...await page.locator('.st-guide-paper').evaluate((sheet) => {
          const [said, cancel, act] = ['[role="alert"]', '.st-guide-cancel', '.st-guide-save'].map((selector) => sheet.querySelector(selector).getBoundingClientRect());
          return {
            line: [said.left, said.width, said.height],
            actions: [act.top - said.bottom, cancel.left, cancel.height, sheet.getBoundingClientRect().bottom - act.bottom],
            act: [act.width, act.height, window.innerWidth - act.right],
            ruled: getComputedStyle(sheet.querySelector('.st-guide-footer')).borderTopColor === getComputedStyle(sheet).backgroundColor,
          };
        }),
      }, {
        footer: 'The server refused this save. Copy your draft to keep it.CancelCopy draft',
        focus: 'Copy draft',
        ring: 'none',
        draft: `${GUIDE} Written`,
        tinted: true,
        icon: { name: 'lucide-circle-alert', size: 16, stroke: 1.67 },
        line: [16, 358, 58],
        actions: [8, 16, 44, 16],
        act: [104, 44, 16],
        ruled: false,
      });
      await page.getByRole('button', { name: 'Copy draft' }).click();
      const copied = page.getByRole('status');
      await copied.waitFor();
      assert.deepEqual({
        footer: await page.locator('.st-guide-footer').textContent(),
        failed: await line.count(),
        focus: await page.evaluate(() => document.activeElement.textContent),
        icon: await strokeOf(page, '[role="status"] > svg'),
        clipboard: await page.evaluate(() => window.copied?.at(-1) ?? navigator.clipboard.readText()),
      }, {
        footer: 'Draft copied. The guide still has your last saved version.CancelDone',
        failed: 0,
        focus: 'Done',
        icon: { name: 'lucide-check', size: 16, stroke: 1.67 },
        clipboard: `${GUIDE} Written`,
      });
      await page.getByRole('button', { name: 'Done' }).click();
      await line.waitFor();
      assert.deepEqual({
        footer: await page.locator('.st-guide-footer').textContent(),
        note: await page.getByRole('dialog', { name: 'Edit guide' }).count(),
        draft: await field(page).inputValue(),
        focus: await page.evaluate(() => document.activeElement.textContent),
        events: (await events(page)).slice(2),
      }, {
        footer: 'The server refused this save. Copy your draft to keep it.CancelCopy draft',
        note: 1,
        draft: `${GUIDE} Written`,
        focus: 'Copy draft',
        events: [{ step: 'save', outcome: 'failed', length: '1-500', reason: 'refused' }, { step: 'copy', outcome: 'copied' }],
      });
      await page.getByRole('button', { name: 'Cancel' }).click();
      await page.getByRole('alertdialog', { name: 'Discard draft?' }).waitFor();
      await page.getByRole('button', { name: 'Discard', exact: true }).click();
      await page.getByRole('dialog', { name: 'Guide', exact: true }).waitFor();
      assert.deepEqual({ read: await prose(page).textContent(), sent: await sent(page), issues: await issues(page), last: (await events(page)).at(-1) },
        { read: GUIDE, sent: [`${GUIDE} Written`], issues: [{ operation: 'roadmap-guide-save', stack: true }], last: { step: 'discard' } });
      assert.deepEqual(complaints, []);
    } finally { await page.close(); }
  });

  test(`${engine.name()}: on a phone a guide changed elsewhere mid-edit says what Save and Load latest each replace, and after Load latest Cancel leaves without asking`, async () => {
    const page = await open({ guide: GUIDE, band: 'phone' }, { engine, width: 390, height: 844 });
    try {
      await withBrowserErrors(page, async () => {
        await page.getByRole('button', { name: 'Guide: One step a week.' }).click();
        await page.getByRole('button', { name: 'Edit guide' }).click();
        await page.keyboard.type(' Written');
        await page.evaluate((text) => window.setElsewhere(text), ELSEWHERE);
        const notice = page.getByRole('status');
        await notice.waitFor();
        await settled(page);
        assert.deepEqual({
          footer: await page.locator('.st-guide-footer').textContent(),
          draft: await field(page).inputValue(),
          notice: await notice.evaluate((said) => {
            const [box, load] = [said.getBoundingClientRect(), said.querySelector('button').getBoundingClientRect()];
            return [box.left, box.width, box.height, load.width, load.height, box.right - load.right].map(Math.round);
          }),
        }, {
          footer: 'Guide changed elsewhere. Save replaces the newer guide. Load latest replaces your draft.Load latestVisible to your agents and people you share with.CancelSave',
          draft: `${GUIDE} Written`,
          notice: [16, 358, 65, 101, 44, 6],
        });
        const stops = [];
        for (let press = 0; press < 4; press += 1) {
          await page.keyboard.press('Tab');
          stops.push(await page.evaluate(() => (document.activeElement.tagName === 'TEXTAREA' ? 'TEXTAREA' : document.activeElement.textContent)));
        }
        assert.deepEqual(stops, ['Load latest', 'Cancel', 'Save', 'TEXTAREA']);
        await page.getByRole('button', { name: 'Load latest' }).click();
        assert.deepEqual({ draft: await field(page).inputValue(), notice: await notice.count(), focused: (await caretState(page)).focused },
          { draft: ELSEWHERE, notice: 0, focused: true });
        await page.getByRole('button', { name: 'Cancel' }).click();
        await page.getByRole('dialog', { name: 'Guide', exact: true }).waitFor();
        assert.deepEqual({ asked: await page.getByRole('alertdialog').count(), read: await prose(page).textContent() }, { asked: 0, read: ELSEWHERE });
        await page.getByRole('button', { name: 'Edit guide' }).click();
        await page.keyboard.type(' Written');
        await page.evaluate((text) => window.setElsewhere(text), GUIDE);
        await notice.waitFor();
        await page.getByRole('button', { name: 'Save' }).click();
        await page.getByRole('dialog', { name: 'Guide', exact: true }).waitFor();
        assert.deepEqual(await page.evaluate(() => window.writes), [`${ELSEWHERE} Written`]);
        assert.deepEqual((await events(page)).slice(2), [
          { step: 'loadLatest' },
          { step: 'cancel' },
          { step: 'edit', via: 'pencil' },
          { step: 'save', outcome: 'saved', length: '1-500' },
          { step: 'conflict' },
        ]);
      });
    } finally { await page.close(); }
  });

  test(`${engine.name()}: after ⌘↩ a refusal leaves focus in the field, where typing goes on and clears the line; with Copy draft or Done standing ⌘↩ sends nothing, and Escape still asks`, async () => {
    const page = await open({ guide: GUIDE }, { engine });
    const complaints = complaintsOf(page);
    try {
      await sessionDoor(page, ['refused', 'refused']);
      await readableClipboard(page);
      await (await guideRow(page)).click();
      await page.getByRole('button', { name: 'Edit guide' }).click();
      await page.keyboard.type(' Written');
      await page.keyboard.press('Meta+Enter');
      const line = page.getByRole('alert');
      await line.waitFor();
      assert.deepEqual(await caretState(page), { start: GUIDE.length + 8, end: GUIDE.length + 8, focused: true });
      await page.keyboard.type(' and one more');
      assert.deepEqual({ draft: await field(page).inputValue(), line: await line.count(), footer: await page.locator('.st-guide-footer').textContent() },
        { draft: `${GUIDE} Written and one more`, line: 0, footer: 'Your agents and people you share this tree with can read the guide.CancelSave' });
      await page.keyboard.press('Meta+Enter');
      await line.waitFor();
      await page.keyboard.press('Meta+Enter');
      await page.keyboard.press('Control+Enter');
      await page.getByRole('button', { name: 'Copy draft' }).click();
      const copied = page.getByRole('status');
      await copied.waitFor();
      await page.keyboard.press('Meta+Enter');
      await page.keyboard.press('Escape');
      const question = page.getByRole('alertdialog', { name: 'Discard draft?' });
      await question.waitFor();
      await page.keyboard.press('Escape');
      await question.waitFor({ state: 'detached' });
      await settled(page);
      assert.deepEqual({
        footer: await page.locator('.st-guide-footer').textContent(),
        draft: await field(page).inputValue(),
        copied: await page.evaluate(() => window.copied),
        sent: await sent(page),
        events: (await events(page)).slice(2),
      }, {
        footer: 'Draft copied. The guide still has your last saved version.CancelDone',
        draft: `${GUIDE} Written and one more`,
        copied: [`${GUIDE} Written and one more`],
        sent: [`${GUIDE} Written`, `${GUIDE} Written and one more`],
        events: [
          { step: 'save', outcome: 'failed', length: '1-500', reason: 'refused' },
          { step: 'save', outcome: 'failed', length: '1-500', reason: 'refused' },
          { step: 'copy', outcome: 'copied' },
        ],
      });
      assert.deepEqual(complaints, []);
    } finally { await page.close(); }
  });

  test(`${engine.name()}: a held key is one press: a held ⌘↩ sends one save, a held Enter on Save under a refusal presses nothing after it, and a second press on Copy draft keeps the draft`, async () => {
    const held = await open({ guide: GUIDE }, { engine });
    try {
      await sessionDoor(held, ['untaken', 'untaken', 'untaken', 'untaken']);
      await (await guideRow(held)).click();
      await held.getByRole('button', { name: 'Edit guide' }).click();
      await held.keyboard.type(' Written');
      await held.keyboard.down('Meta');
      await held.keyboard.down('Enter');
      await held.getByRole('alert').waitFor();
      for (let repeat = 0; repeat < 3; repeat += 1) {
        await held.keyboard.down('Enter');
        await held.waitForFunction(() => document.querySelector('.st-guide-actions > :last-child').getAttribute('aria-busy') === null);
      }
      await held.keyboard.up('Enter');
      await held.keyboard.up('Meta');
      assert.deepEqual({ sent: await sent(held), draft: await field(held).inputValue(), events: (await events(held)).slice(2) },
        { sent: [`${GUIDE} Written`], draft: `${GUIDE} Written`, events: [{ step: 'save', outcome: 'failed', length: '1-500', reason: 'device' }] });
    } finally { await held.close(); }

    const page = await open({ guide: GUIDE }, { engine });
    try {
      await sessionDoor(page, ['refused', 'refused', 'refused']);
      await readableClipboard(page);
      await (await guideRow(page)).click();
      await page.getByRole('button', { name: 'Edit guide' }).click();
      await page.keyboard.type(' Written');
      await page.keyboard.press('Tab');
      await page.keyboard.press('Tab');
      assert.equal(await page.evaluate(() => document.activeElement.textContent), 'Save');
      await page.keyboard.down('Enter');
      await page.getByRole('alert').waitFor();
      for (let repeat = 0; repeat < 3; repeat += 1) await page.keyboard.down('Enter');
      await page.keyboard.up('Enter');
      await settled(page);
      assert.deepEqual({
        footer: await page.locator('.st-guide-footer').textContent(),
        focus: await page.evaluate(() => document.activeElement.textContent),
        draft: await field(page).inputValue(),
        copied: await page.evaluate(() => window.copied),
        sent: await sent(page),
        events: (await events(page)).slice(2),
      }, {
        footer: 'The server refused this save. Copy your draft to keep it.CancelCopy draft',
        focus: 'Copy draft',
        draft: `${GUIDE} Written`,
        copied: [],
        sent: [`${GUIDE} Written`],
        events: [{ step: 'save', outcome: 'failed', length: '1-500', reason: 'refused' }],
      });
      await page.getByRole('button', { name: 'Copy draft' }).dblclick();
      await page.getByRole('alert').waitFor();
      assert.deepEqual({
        footer: await page.locator('.st-guide-footer').textContent(),
        note: await page.getByRole('dialog', { name: 'Edit guide' }).count(),
        draft: await field(page).inputValue(),
        copied: await page.evaluate(() => window.copied),
        events: (await events(page)).slice(3),
      }, {
        footer: 'The server refused this save. Copy your draft to keep it.CancelCopy draft',
        note: 1,
        draft: `${GUIDE} Written`,
        copied: [`${GUIDE} Written`],
        events: [{ step: 'copy', outcome: 'copied' }],
      });
    } finally { await page.close(); }
  });

  test(`${engine.name()}: on a phone 320px wide with the keyboard's room gone, a changed-elsewhere notice and a failed save's line leave Cancel and Try again on screen, and the sheet scrolls to the line`, async () => {
    for (const height of [400, 300, 280]) {
      const page = await open({ guide: GUIDE, band: 'phone' }, { engine, width: 320, height });
      try {
        await sessionDoor(page, ['untaken']);
        await page.getByRole('button', { name: 'Guide: One step a week.' }).click();
        await page.getByRole('button', { name: 'Edit guide' }).click();
        await page.keyboard.type(' Written');
        await page.evaluate((text) => window.setElsewhere(text), ELSEWHERE);
        await page.locator('.st-guide-status').waitFor();
        await settled(page);
        const reach = () => page.locator('.st-guide-paper').evaluate((sheet) => {
          const [paper, cancel, act, said] = [sheet, ...['.st-guide-cancel', '.st-guide-save', '.st-guide-line, .st-guide-audience'].map((selector) => sheet.querySelector(selector))].map((element) => element.getBoundingClientRect());
          return {
            onScreen: [cancel, act].every((button) => button.top >= paper.top && button.bottom <= window.innerHeight && button.height === 44),
            atFoot: paper.bottom === window.innerHeight,
            saidAboveActions: said.bottom <= act.top,
          };
        });
        assert.deepEqual({ onScreen: (await reach()).onScreen, atFoot: (await reach()).atFoot }, { onScreen: true, atFoot: true }, `notice at 320×${height}`);
        await page.keyboard.press('Meta+Enter');
        await page.getByRole('alert').waitFor();
        await settled(page);
        assert.deepEqual({ onScreen: (await reach()).onScreen, atFoot: (await reach()).atFoot }, { onScreen: true, atFoot: true }, `notice and line at 320×${height}`);
        await page.locator('.st-guide-paper').evaluate((sheet) => { sheet.scrollTop = sheet.scrollHeight; });
        assert.deepEqual(await reach(), { onScreen: true, atFoot: true, saidAboveActions: true }, `scrolled to the line at 320×${height}`);
        await page.getByRole('button', { name: 'Cancel' }).click();
        await page.getByRole('alertdialog', { name: 'Discard draft?' }).waitFor();
      } finally { await page.close(); }
    }
  });

  test(`${engine.name()}: crossing 744px while a line stands leaves focus where it was: on the line's act after a press, in the field after ⌘↩`, async () => {
    const page = await open({ guide: GUIDE }, { engine, width: 1024, height: 800 });
    try {
      await sessionDoor(page, ['untaken', 'untaken']);
      await (await guideRow(page)).click();
      await page.getByRole('button', { name: 'Edit guide' }).click();
      await page.keyboard.type(' Written');
      await page.getByRole('button', { name: 'Save' }).click();
      await page.getByRole('alert').waitFor();
      const focus = () => page.evaluate(() => (document.activeElement.tagName === 'TEXTAREA' ? 'TEXTAREA' : document.activeElement.tagName === 'BODY' ? 'BODY' : document.activeElement.textContent));
      const cross = async (band) => {
        await page.setViewportSize(band === 'phone' ? { width: 390, height: 844 } : { width: 1024, height: 800 });
        await page.evaluate((next) => window.setRoom({ band: next }), band);
        await page.locator(band === 'phone' ? '.st-guide-paper--phone' : '.st-guide-paper:not(.st-guide-paper--phone)').waitFor();
        return [await focus(), await page.locator('.st-guide-footer').textContent()];
      };
      assert.deepEqual([await focus(), await cross('phone'), await cross('desktop')], [
        'Try again',
        ['Try again', 'Couldn’t save just now. Try again in a moment.CancelTry again'],
        ['Try again', 'Couldn’t save just now. Try again in a moment.CancelTry again'],
      ]);
      await field(page).focus();
      await page.keyboard.press('Meta+Enter');
      await page.waitForFunction(() => window.events.filter(({ props }) => props.outcome === 'failed').length === 2);
      assert.deepEqual([await focus(), (await cross('phone'))[0], (await cross('desktop'))[0]], ['TEXTAREA', 'TEXTAREA', 'TEXTAREA']);
    } finally { await page.close(); }
  });

  test(`${engine.name()}: on a phone the notice that arrives over a long draft keeps the caret's line in view, at the draft's end and at its start`, async () => {
    const long = Array.from({ length: 16 }, (_, line) => `Line ${line + 1} of the guide.`).join('\n');
    for (const at of ['end', 'start']) {
      const page = await open({ guide: long, band: 'phone' }, { engine, width: 390, height: 592 });
      try {
        await withBrowserErrors(page, async () => {
          await page.getByRole('button', { name: 'Guide: Line 1 of the guide.' }).click();
          await page.getByRole('button', { name: 'Edit guide' }).click();
          await page.keyboard.type(' x');
          if (at === 'start') await field(page).evaluate((box) => { box.setSelectionRange(0, 0); box.scrollTop = 0; });
          const shown = () => field(page).evaluate((box) => ({ height: box.clientHeight, top: box.scrollTop, below: box.scrollHeight - box.clientHeight - box.scrollTop }));
          const before = await shown();
          await page.evaluate((text) => window.setElsewhere(text), `${long}\nAgents: ask first.`);
          await page.locator('.st-guide-status').waitFor();
          await settled(page);
          await page.waitForFunction((height) => document.querySelector('.st-guide-field').clientHeight < height, before.height);
          const after = await shown();
          assert.equal(after.height < before.height, true, 'the field gave up height to the notice');
          if (at === 'end') assert.equal(after.below <= 12, true, `the last line is ${after.below}px below the field's foot`);
          else assert.equal(after.top, 0);
        });
      } finally { await page.close(); }
    }
  });

  test(`${engine.name()}: on a phone the footer's button wears no ring after a tap, and one when a key brings focus back to it or puts it there`, async () => {
    const page = await open({ guide: GUIDE, band: 'phone' }, { engine, width: 390, height: 844 });
    try {
      await sessionDoor(page, ['untaken', 'untaken']);
      await page.getByRole('button', { name: 'Guide: One step a week.' }).click();
      await page.getByRole('button', { name: 'Edit guide' }).click();
      await page.keyboard.type(' Written');
      const ring = () => page.evaluate(() => [document.activeElement.textContent, getComputedStyle(document.activeElement).outlineStyle]);
      await page.getByRole('button', { name: 'Save' }).click();
      await page.getByRole('alert').waitFor();
      await settled(page);
      const tapped = await ring();
      await page.keyboard.press('Shift+Tab');
      await page.keyboard.press('Tab');
      const tabbedBack = await ring();
      await field(page).fill(`${GUIDE} Rewritten`);
      await page.keyboard.press('Tab');
      await page.keyboard.press('Tab');
      await page.keyboard.press('Enter');
      await page.getByRole('alert').waitFor();
      await settled(page);
      assert.deepEqual([tapped, tabbedBack, await ring()], [['Try again', 'none'], ['Try again', 'solid'], ['Try again', 'solid']]);
    } finally { await page.close(); }
  });
}

test('Chromium: a first guide the server refuses can be copied whole from the note; ⌘↩ leaves focus in the field, and after Done leaving it asks and returns to the title, whose menu still offers Add guide', async () => {
  const page = await open({}, { permissions: ['clipboard-read', 'clipboard-write'] });
  const complaints = complaintsOf(page);
  try {
    await sessionDoor(page, ['refused']);
    await (await guideRow(page)).click();
    await page.keyboard.type('Maya and I take the dinghy out on Sundays.\nNext Sunday, practice coming alongside the dock.');
    await page.keyboard.press('Meta+Enter');
    await page.getByRole('alert').waitFor();
    assert.deepEqual({ footer: await page.locator('.st-guide-footer').textContent(), focused: (await caretState(page)).focused },
      { footer: 'The server refused this save. Copy your draft to keep it.CancelCopy draft', focused: true });
    await page.getByRole('button', { name: 'Copy draft' }).click();
    await page.getByRole('status').waitFor();
    await settled(page);
    assert.deepEqual({
      footer: await page.locator('.st-guide-footer').textContent(),
      block: await page.locator('.st-guide-closing').evaluate((block) => block.getBoundingClientRect().height),
      tinted: await tint(page, '.st-guide-closing', '--surface-sunken'),
      icon: await strokeOf(page, '[role="status"] > svg'),
      clipboard: await page.evaluate(() => navigator.clipboard.readText()),
    }, {
      footer: 'Draft copied. The guide still has your last saved version.CancelDone',
      block: 92,
      tinted: true,
      icon: { name: 'lucide-check', size: 20, stroke: 1.67 },
      clipboard: 'Maya and I take the dinghy out on Sundays.\nNext Sunday, practice coming alongside the dock.',
    });
    await page.getByRole('button', { name: 'Done' }).click();
    await page.getByRole('alert').waitFor();
    assert.equal(await field(page).inputValue(), 'Maya and I take the dinghy out on Sundays.\nNext Sunday, practice coming alongside the dock.');
    await page.getByRole('button', { name: 'Cancel' }).click();
    await page.getByRole('button', { name: 'Discard', exact: true }).click();
    await page.getByRole('dialog').waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement.matches('.st-roadmap-switcher [aria-haspopup="menu"]'));
    assert.equal(await (await guideRow(page)).getAttribute('aria-label'), 'Add guide');
    assert.deepEqual((await events(page)).slice(2), [
      { step: 'save', outcome: 'failed', length: '1-500', reason: 'refused' },
      { step: 'copy', outcome: 'copied' },
      { step: 'discard' },
    ]);
    const told = JSON.stringify([await page.evaluate(() => window.events), await issues(page), complaints]);
    for (const word of ['Maya', 'dinghy', 'Sunday', 'dock']) assert.equal(told.includes(word), false, word);
    assert.deepEqual({ issues: await issues(page), complaints }, { issues: [{ operation: 'roadmap-guide-save', stack: true }], complaints: [] });
  } finally { await page.close(); }
});

test('Chromium: a save the session could not take says it failed, and each failed Try again is said anew', async () => {
  const page = await open({ guide: GUIDE, device: true });
  try {
    await withBrowserErrors(page, async () => {
      await sessionDoor(page, ['untaken', 'untaken']);
      await (await guideRow(page)).click();
      await page.getByRole('button', { name: 'Edit guide' }).click();
      await page.keyboard.type(' Written');
      await page.getByRole('button', { name: 'Save' }).click();
      await page.getByRole('alert').waitFor();
      assert.equal(await page.locator('.st-guide-footer').textContent(), 'Couldn’t save just now. Try again in a moment.CancelTry again');
      await page.evaluate(() => { window.firstLine = document.querySelector('[role="alert"]'); });
      await page.getByRole('button', { name: 'Try again' }).click();
      await page.waitForFunction(() => window.events.filter(({ props }) => props.outcome === 'failed').length === 2);
      await page.waitForFunction(() => document.querySelector('.st-guide-actions > :last-child').getAttribute('aria-busy') === null);
      assert.deepEqual({
        saidAnew: await page.evaluate(() => document.querySelector('[role="alert"]') !== window.firstLine && !window.firstLine.isConnected),
        footer: await page.locator('.st-guide-footer').textContent(),
        draft: await field(page).inputValue(),
      }, { saidAnew: true, footer: 'Couldn’t save just now. Try again in a moment.CancelTry again', draft: `${GUIDE} Written` });
      assert.deepEqual((await events(page)).slice(2), [
        { step: 'save', outcome: 'failed', length: '1-500', reason: 'device' },
        { step: 'retry', reason: 'device' },
        { step: 'save', outcome: 'failed', length: '1-500', reason: 'device' },
      ]);
      assert.deepEqual(await issues(page), []);
    });
  } finally { await page.close(); }
});

test('Chromium: a save the session could not take reads as a failed save and reports nothing, and Try again that succeeds returns to the note read', async () => {
  const page = await open({ guide: GUIDE });
  const complaints = complaintsOf(page);
  try {
    await sessionDoor(page, ['untaken', 'taken']);
    await (await guideRow(page)).click();
    await page.getByRole('button', { name: 'Edit guide' }).click();
    await page.keyboard.type(' Written');
    await page.getByRole('button', { name: 'Save' }).click();
    await page.getByRole('alert').waitFor();
    assert.deepEqual({ footer: await page.locator('.st-guide-footer').textContent(), issues: await issues(page) },
      { footer: 'Couldn’t save just now. Try again in a moment.CancelTry again', issues: [] });
    await page.getByRole('button', { name: 'Try again' }).click();
    await page.getByRole('dialog', { name: 'Guide', exact: true }).waitFor();
    assert.deepEqual({ sent: await sent(page), asked: await page.getByRole('alertdialog').count(), events: (await events(page)).slice(2) }, {
      sent: [`${GUIDE} Written`, `${GUIDE} Written`],
      asked: 0,
      events: [
        { step: 'save', outcome: 'failed', length: '1-500', reason: 'device' },
        { step: 'retry', reason: 'device' },
        { step: 'save', outcome: 'saved', length: '1-500' },
      ],
    });
    assert.deepEqual(complaints, []);
  } finally { await page.close(); }
});

test('Chromium: a guide changed elsewhere while a failed save\'s line stands is said above it, and Load latest clears both', async () => {
  const page = await open({ guide: GUIDE });
  const complaints = complaintsOf(page);
  try {
    await sessionDoor(page, ['untaken']);
    await (await guideRow(page)).click();
    await page.getByRole('button', { name: 'Edit guide' }).click();
    await page.keyboard.type(' Written');
    await page.getByRole('button', { name: 'Save' }).click();
    await page.getByRole('alert').waitFor();
    await page.evaluate((text) => window.setElsewhere(text), ELSEWHERE);
    await page.getByRole('status').waitFor();
    assert.equal(await page.getByRole('status').textContent(), 'Changed elsewhere. Saving replaces that version.Load latest');
    assert.equal(await page.locator('.st-guide-footer').textContent(), 'Couldn’t save just now. Try again in a moment.CancelTry again');
    await page.getByRole('button', { name: 'Load latest' }).click();
    assert.deepEqual({ draft: await field(page).inputValue(), footer: await page.locator('.st-guide-footer').textContent() },
      { draft: ELSEWHERE, footer: 'Your agents and people you share this tree with can read the guide.CancelSave' });
    assert.deepEqual(complaints, []);
  } finally { await page.close(); }
});
