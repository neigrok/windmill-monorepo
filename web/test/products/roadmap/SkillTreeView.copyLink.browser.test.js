import assert from 'node:assert/strict';
import { chromium, webkit } from 'playwright';
import { hostTest, openHost, startRoadmapHost } from './skillTreeViewHost.js';

startRoadmapHost({ browserTypes: { chromium, webkit } });

for (const browserName of ['chromium', 'webkit']) {
  for (const input of ['keyboard', 'touch']) {
    hostTest(`${browserName}: real Shell recovery keeps full controls reachable with a sync refusal using ${input}`, async () => {
      const { page, errors } = await openHost({ browserName, width: 568, height: 320, shell: true, clipboardRefused: true, fixedClock: true, touch: true });
      try {
        await page.evaluate(() => window.scene.activate('wind'));
        const step = page.getByRole('article', { name: 'Read the wind', exact: true });
        await page.getByRole('button', { name: 'Complete', exact: true }).tap();
        await page.clock.runFor(300);
        await page.evaluate(() => {
          session.inFlight.set('first-refusal', session.lattice.toFrame());
          session.receiveReject({ frameId: 'first-refusal', code: 'server-error' });
        });
        const alert = step.getByRole('alert');
        await alert.waitFor();
        await page.getByRole('button', { name: 'More', exact: true }).tap();
        await page.getByRole('menuitem', { name: 'Copy link', exact: true }).tap();
        const recovery = page.getByRole('region', { name: 'Couldn’t copy link', exact: true });
        await recovery.getByRole('button', { name: 'Show link', exact: true }).tap();
        await page.clock.runFor(100);
        assert.equal(await page.locator('.wm-head').evaluate((node) => node.getBoundingClientRect().height), 52);
        const controls = [];
        for (const control of await recovery.locator('button,input').all()) {
          await control.scrollIntoViewIfNeeded();
          controls.push(await control.evaluate((node) => {
            const box = node.getBoundingClientRect();
            const card = node.closest('.st-step-copy-recovery').getBoundingClientRect();
            return {
              name: node.tagName === 'INPUT' ? 'Step link' : node.getAttribute('aria-label') ?? node.textContent,
              height: box.height,
              full: box.top >= card.top + 1 && box.bottom <= card.bottom - 1,
              hit: [box.top + 2, box.top + box.height / 2, box.bottom - 2].map((y) => node.contains(document.elementFromPoint(box.x + box.width / 2, y))),
            };
          }));
        }
        if (process.env.WM_COPY_SCREENSHOTS) await page.screenshot({ path: `${process.env.WM_COPY_SCREENSHOTS}/${browserName}-shell-refused-${input}.png` });
        assert.deepEqual(controls, ['Close', 'Step link', 'Try again', 'Select link'].map((name) => ({ name, height: 44, full: true, hit: [true, true, true] })));
        assert.deepEqual(await recovery.evaluate((node) => {
          const card = node.getBoundingClientRect();
          const bar = document.querySelector('.st-step-bar').getBoundingClientRect();
          const band = document.querySelector('.st-step-reach-band').getBoundingClientRect();
          return { aboveRefusal: card.bottom <= document.querySelector('[role="alert"]').getBoundingClientRect().top,
            barUnderHead: bar.top === 52, bandInView: Math.round(band.bottom) === innerHeight };
        }), { aboveRefusal: true, barUnderHead: true, bandInView: true });
        assert.deepEqual(await page.locator('.st-step-refusal button').evaluateAll((buttons) => buttons.map((node) => {
          node.focus();
          return { name: node.textContent, reachable: node === document.activeElement && !node.closest('[inert]') };
        })), [{ name: 'Discard change', reachable: true }, { name: 'Retry', reachable: true }]);
        assert.equal(await page.locator('.st-board-toast-undo').evaluate((node) => {
          const box = node.getBoundingClientRect();
          return node.contains(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2));
        }), true);

        const field = recovery.getByRole('textbox', { name: 'Step link', exact: true });
        const tab = browserName === 'webkit' ? 'Alt+Tab' : 'Tab';
        // The focused control once it rests whole in the card: Linux WebKit can scroll a focused control into view a rendering update after focus lands.
        const focusedControl = async () => (await page.waitForFunction(() => {
          const node = document.activeElement;
          const box = node.getBoundingClientRect();
          const card = node.closest('.st-step-copy-recovery').getBoundingClientRect();
          return box.top >= card.top + 1 && box.bottom <= card.bottom - 1 && { name: node.getAttribute('aria-label') ?? node.textContent, full: true };
        })).jsonValue();
        if (input === 'keyboard') {
          await field.focus();
          await page.keyboard.press(tab);
          assert.deepEqual(await focusedControl(), { name: 'Try again', full: true });
          await page.keyboard.press('Enter');
          await page.keyboard.press(tab);
          assert.deepEqual(await focusedControl(), { name: 'Select link', full: true });
          await page.keyboard.press('Enter');
        } else {
          await recovery.getByRole('button', { name: 'Try again', exact: true }).tap();
          await recovery.getByRole('button', { name: 'Select link', exact: true }).tap();
        }
        const link = `${new URL(page.url()).origin}/t/t_sail#?step=wind`;
        assert.deepEqual(await field.evaluate((node) => [node === document.activeElement, node.value, node.selectionStart, node.selectionEnd]), [true, link, 0, link.length]);
        await alert.getByRole('button', { name: 'Retry', exact: true }).tap();
        await alert.waitFor({ state: 'detached' });
        await page.setViewportSize({ width: 568, height: 844 });
        await page.clock.runFor(100);
        // The card stands in the page's flow, so it scrolls with the page: brought back into view it stands whole.
        assert.deepEqual(await recovery.evaluate((node) => {
          node.scrollIntoView({ block: 'nearest' });
          const card = node.getBoundingClientRect();
          const bar = document.querySelector('.st-step-bar').getBoundingClientRect();
          return { inView: card.top >= bar.bottom && card.bottom <= innerHeight, gutters: [Math.round(card.left), Math.round(innerWidth - card.right)] };
        }), { inView: true, gutters: [16, 16] });
        await page.setViewportSize({ width: 568, height: 320 });
        await page.evaluate(() => {
          session.inFlight.set('second-refusal', session.lattice.toFrame());
          session.receiveReject({ frameId: 'second-refusal', code: 'server-error' });
        });
        await alert.getByRole('button', { name: 'Discard change', exact: true }).tap();
        await alert.waitFor({ state: 'detached' });
        await page.waitForFunction(() => !session.discardPending && session.rebaselining?.has('structure'));
        await page.evaluate(() => session.receiveState({ ...window.serverTree, seq: 2 }));
        await page.locator('.st-board-toast-undo').tap();
        assert.equal(await page.evaluate(() => session.progress.overlay().completed.has('wind')), false);
        if (input === 'keyboard') {
          await field.focus();
          await page.keyboard.press(browserName === 'webkit' ? 'Alt+Shift+Tab' : 'Shift+Tab');
          assert.deepEqual(await focusedControl(), { name: 'Close', full: true });
          await page.keyboard.press('Enter');
        } else {
          await recovery.getByRole('button', { name: 'Close', exact: true }).tap();
        }
        await recovery.waitFor({ state: 'detached' });
        assert.equal(await page.getByRole('button', { name: 'More', exact: true }).evaluate((node) => node === document.activeElement), true);
        assert.deepEqual(errors, []);
      } finally { await page.close(); }
    });
  }

  // Only a public roadmap offers a step's link: any other visibility, unlisted among them, reads as private.
  for (const options of [
    { role: 'owner', visibility: 'public' },
    { role: 'owner', visibility: 'private' },
    { role: 'owner', visibility: 'unlisted' },
    { role: 'reader', visibility: 'public' },
    { role: 'reader', visibility: 'unlisted' },
    { role: 'reader', visibility: 'public', demo: true },
  ]) {
    hostTest(`${browserName}: the host keeps ${options.role} ${options.visibility}${options.demo ? ' demo' : ''} step-link recovery inside its existing authority`, async () => {
      const workspace = { wind: { note: 'Private preparation note', subtasks: [], links: [] } };
      const { page, errors } = await openHost({ browserName, width: 390, clipboardRefused: true, workspace, ...options });
      try {
        if (options.visibility !== 'public') {
          const data = await page.evaluate(() => window.fixture);
          await page.route('**/v1/trees/t_sail', (route) => route.fulfill({ json: {
            data, root: 't_sail', parent: null, path: [], depth: 0, mine: options.role === 'owner', visibility: options.visibility,
          } }));
          await page.reload();
          await page.waitForFunction(() => window.session?.ready);
          await page.locator('.st-roadmap-progress').waitFor();
        }
        await page.evaluate(() => window.scene.activate('wind'));
        const step = page.getByRole('article', { name: 'Read the wind', exact: true });
        await step.waitFor();
        const shareable = options.visibility === 'public' && !options.demo;
        const owner = options.role === 'owner';
        const opener = owner ? 'More' : 'Copy link';
        if (owner) {
          await page.getByRole('button', { name: 'More', exact: true }).click();
          assert.deepEqual(await page.getByRole('menuitem').allTextContents(), [...(shareable ? ['Copy link'] : []), 'Attach a tree', 'Delete step']);
          if (shareable) await page.getByRole('menuitem', { name: 'Copy link', exact: true }).click();
          else await page.keyboard.press('Escape');
        } else {
          assert.deepEqual([await page.getByRole('button', { name: 'More', exact: true }).count(), await page.getByRole('button', { name: 'Copy link', exact: true }).count()], [0, shareable ? 1 : 0]);
          if (shareable) await page.getByRole('button', { name: 'Copy link', exact: true }).click();
        }
        if (shareable) {
          const recovery = page.getByRole('region', { name: 'Couldn’t copy link', exact: true });
          await recovery.getByRole('button', { name: 'Show link', exact: true }).click();
          assert.equal(await recovery.getByRole('textbox', { name: 'Step link', exact: true }).inputValue(), `${new URL(page.url()).origin}/t/t_sail#?step=wind`);
          await page.keyboard.press('Escape');
          await recovery.waitFor({ state: 'detached' });
          assert.equal(await page.getByRole('button', { name: opener, exact: true }).evaluate((control) => control === document.activeElement), true);
          assert.deepEqual(await page.evaluate(() => window.events.filter(({ name, props }) => name === 'roadmap_board_step_action' && props.action.startsWith('copyLink'))), [
            { name: 'roadmap_board_step_action', props: { surface: 'document', action: 'copyLink', outcome: 'failed' } },
            { name: 'roadmap_board_step_action', props: { surface: 'document', action: 'copyLinkRecovery', step: 'shown' } },
            { name: 'roadmap_board_step_action', props: { surface: 'document', action: 'copyLinkRecovery', step: 'reveal' } },
            { name: 'roadmap_board_step_action', props: { surface: 'document', action: 'copyLinkRecovery', step: 'dismiss' } },
          ]);
          assert.deepEqual(await page.evaluate(() => window.issues), []);
        }
        assert.equal(await page.locator('.st-step-private').count(), owner ? 1 : 0);
        assert.deepEqual(await page.evaluate(() => JSON.parse(localStorage.getItem('windmill:workspace:t_sail'))), workspace);
        assert.deepEqual(errors, []);
      } finally { await page.close(); }
    });
  }
}
