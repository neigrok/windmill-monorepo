import assert from 'node:assert/strict';
import { hostTest, openHost, startRoadmapHost } from '../skillTreeViewHost.js';

startRoadmapHost();

// The description opens from its pencil, or from its Add row while it is empty.
const openDescription = (page) => page.getByRole('button', { name: /^(Edit description|Add a description)$/ }).click();
const openRequirements = async (page) => {
  await page.getByRole('button', { name: /^Requires/ }).click();
  await page.getByRole('button', { name: 'Edit requirements', exact: true }).click();
};

for (const width of [320, 390, 744, 1024, 1440]) {
  hostTest(`inline fields preserve sparse saves and their focus targets at ${width}px`, async () => {
    const { page, errors } = await openHost({ width, shell: true });
    try {
      await page.evaluate(() => window.scene.activate('wind'));
      await page.getByRole('button', { name: 'Edit name', exact: true }).waitFor();
      assert.deepEqual(await page.locator('[data-step-field]').evaluateAll((nodes) => nodes.map((node) => node.dataset.stepField)), ['label', 'color', 'description']);
      await page.getByRole('button', { name: 'Edit name', exact: true }).click();
      const name = page.getByRole('textbox', { name: 'Name', exact: true });
      await name.fill('Read gusts');
      if (process.env.WM_INLINE_SCREENSHOTS) await page.screenshot({ path: `${process.env.WM_INLINE_SCREENSHOTS}/inline-light-${width}-name.png` });
      await page.evaluate(() => window.session.dispatch({ kind: 'EditNode', id: 'wind', description: 'Peer description', color: 'plum' }));
      await name.press('Enter');
      await page.getByRole('button', { name: 'Edit name', exact: true }).waitFor();
      assert.deepEqual(await page.evaluate(() => { const node = window.session.lattice.toTreeData().nodes.find((node) => node.id === 'wind'); return { label: node.label, description: node.description, color: node.color, prerequisites: node.prerequisites }; }),
        { label: 'Read gusts', description: 'Peer description', color: 'plum', prerequisites: ['course'] });
      await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === 'Edit name');
      await openDescription(page);
      await page.getByRole('textbox', { name: 'Description', exact: true }).fill('');
      await page.getByRole('button', { name: 'Done', exact: true }).click();
      await page.getByRole('textbox', { name: 'Description', exact: true }).waitFor({ state: 'detached' });
      assert.equal(await page.evaluate(() => window.session.lattice.toTreeData().nodes.find((node) => node.id === 'wind').description ?? ''), '');
      await page.getByRole('button', { name: /^Kind: / }).click();
      const kinds = page.getByRole('menuitemradio');
      assert.deepEqual(await kinds.evaluateAll((nodes) => nodes.map((node) => node.getBoundingClientRect().height >= (innerWidth < 744 ? 44 : 36))), Array(6).fill(true));
      if (process.env.WM_INLINE_SCREENSHOTS && width === 390) await page.screenshot({ path: `${process.env.WM_INLINE_SCREENSHOTS}/inline-light-390-kind.png` });
      await page.getByRole('menuitemradio', { name: 'Sky', exact: true }).click();
      await kinds.first().waitFor({ state: 'detached' });
      assert.equal(await page.evaluate(() => window.session.lattice.toTreeData().nodes.find((node) => node.id === 'wind').color), 'sky');
      await openRequirements(page);
      await page.getByRole('checkbox', { name: /Choose a course/ }).click();
      assert.deepEqual(await page.evaluate(() => window.session.lattice.toTreeData().nodes.find((node) => node.id === 'wind').prerequisites), ['course']);
      await page.getByRole('button', { name: 'Save', exact: true }).click();
      await page.getByRole('checkbox', { name: /Choose a course/ }).waitFor({ state: 'detached' });
      assert.deepEqual(await page.evaluate(() => window.session.lattice.toTreeData().nodes.find((node) => node.id === 'wind').prerequisites), []);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

hostTest('same-field conflict preserves draft, renews consent, and Load latest updates only that field', async () => {
  const { page, errors } = await openHost({ width: 1440, shell: true });
  try {
    await page.evaluate(() => window.scene.activate('wind'));
    await openDescription(page);
    await page.getByRole('textbox', { name: 'Description', exact: true }).fill('My text');
    await page.evaluate(() => window.session.dispatch({ kind: 'EditNode', id: 'wind', description: 'Peer one' }));
    await page.getByText('Latest: Peer one', { exact: true }).waitFor();
    await page.evaluate(() => window.session.dispatch({ kind: 'EditNode', id: 'wind', description: 'Peer two' }));
    await page.getByText('Latest: Peer two', { exact: true }).waitFor();
    assert.equal(await page.getByRole('textbox', { name: 'Description', exact: true }).inputValue(), 'My text');
    await page.getByRole('button', { name: 'Load latest', exact: true }).click();
    assert.equal(await page.getByRole('textbox', { name: 'Description', exact: true }).inputValue(), 'Peer two');
    await page.getByRole('button', { name: 'Done', exact: true }).click();
    await page.locator('.st-inline-field').waitFor({ state: 'detached' });
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('dirty navigation keeps caret, then admits captured departure once; deleted choices are explained', async () => {
  const { page, errors } = await openHost({ width: 390, shell: true });
  try {
    await page.evaluate(() => window.scene.activate('wind'));
    await page.getByRole('button', { name: 'Edit name', exact: true }).click();
    const input = page.getByRole('textbox', { name: 'Name', exact: true });
    await input.fill('Read gusts');
    await input.evaluate((node) => node.setSelectionRange(2, 5));
    await page.evaluate(() => { window.fixtureSignOut(); });
    await page.getByRole('button', { name: 'Keep editing', exact: true }).waitFor();
    assert.equal(await page.getByRole('button', { name: 'Keep editing', exact: true }).evaluate((node) => node === document.activeElement), true);
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => document.activeElement?.matches('.st-inline-field input'));
    assert.deepEqual(await input.evaluate((node) => [node.value, node.selectionStart, node.selectionEnd, node === document.activeElement]), ['Read gusts', 2, 5, true]);
    assert.equal(await page.evaluate(() => window.signOuts ?? 0), 0);
    await page.evaluate(() => { window.fixtureSignOut(); window.fixtureSignOut(); });
    await page.getByRole('button', { name: 'Discard', exact: true }).click();
    await page.waitForFunction(() => window.signOuts === 1);
    await openRequirements(page);
    await page.evaluate(() => window.session.dispatch({ kind: 'BulkDelete', nodeIds: ['course'] }));
    await page.getByText('Selection updated', { exact: true }).waitFor();
    assert.deepEqual(await page.evaluate(() => window.draftStore.getSnapshot().draft.draftValue), []);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('indexed Back and Forward preserve the first destination and a kept caret', async () => {
  const { page, errors } = await openHost({ width: 390, shell: true });
  try {
    await page.evaluate(() => window.scene.activate('wind'));
    await page.getByRole('button', { name: 'Edit name', exact: true }).click();
    const input = page.getByRole('textbox', { name: 'Name', exact: true });
    await input.fill('Kept through Back');
    await input.evaluate((node) => node.setSelectionRange(3, 7));
    await page.evaluate(() => history.back());
    await page.getByRole('button', { name: 'Keep editing', exact: true }).click();
    await page.waitForFunction(() => document.activeElement?.matches('.st-inline-field input'));
    assert.deepEqual(await input.evaluate((node) => [node.value, node.selectionStart, node.selectionEnd]), ['Kept through Back', 3, 7]);
    assert.equal(await page.evaluate(() => location.hash), '#/app/t_sail?step=wind');
    await page.evaluate(() => history.back());
    await page.getByRole('button', { name: 'Discard', exact: true }).click();
    await page.getByRole('article').waitFor({ state: 'detached' });
    assert.equal(await page.evaluate(() => location.hash), '#/app/t_sail');
    await page.evaluate(() => history.forward());
    await page.getByRole('article', { name: 'Read the wind', exact: true }).waitFor();
    assert.equal(await page.locator('.st-inline-field').count(), 0);
    assert.equal(await page.evaluate(() => window.draftStore.getSnapshot()), null);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('field switching admits once, blank names refuse, retry stays sparse, and clean Cancel returns focus', async () => {
  const { page, errors } = await openHost({ width: 744, shell: true });
  try {
    await page.evaluate(() => window.scene.activate('wind'));
    await page.getByRole('button', { name: 'Edit name', exact: true }).click();
    await page.getByRole('textbox', { name: 'Name', exact: true }).fill('   ');
    await page.getByRole('textbox', { name: 'Name', exact: true }).press('Enter');
    await page.getByText('Give this step a name.', { exact: true }).waitFor();
    await openDescription(page);
    await page.getByRole('button', { name: 'Discard', exact: true }).click();
    const input = page.getByRole('textbox', { name: 'Description', exact: true });
    await input.fill('Sparse retry');
    await page.evaluate(() => {
      const dispatch = window.session.dispatch.bind(window.session);
      window.editWrites = [];
      window.session.dispatch = (gesture) => {
        window.editWrites.push(gesture);
        if (window.editWrites.length === 1) throw new Error('Private failure message');
        return dispatch(gesture);
      };
    });
    await page.getByRole('button', { name: 'Done', exact: true }).click();
    await page.getByText('Couldn’t save this change. Your draft is kept. Try again.', { exact: true }).waitFor();
    await page.getByRole('button', { name: 'Done', exact: true }).click();
    await page.getByRole('button', { name: 'Edit description', exact: true }).waitFor();
    assert.deepEqual(await page.evaluate(() => window.editWrites), Array(2).fill({ kind: 'EditNode', id: 'wind', description: 'Sparse retry' }));
    assert.deepEqual(await page.evaluate(() => window.issues.map(({ operation }) => operation)), ['roadmap-board-edit']);
    assert.equal(await page.evaluate(() => JSON.stringify([window.events, window.issues]).includes('Private failure message')), false);
    await page.getByRole('button', { name: 'Edit name', exact: true }).click();
    await page.getByRole('textbox', { name: 'Name', exact: true }).press('Escape');
    await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === 'Edit name');
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

for (const width of [320, 390, 744, 1024, 1440]) {
  hostTest(`dark ${width}px: the source in place keeps its text and caret across a resize, its Done in view`, async () => {
    const { page, errors } = await openHost({ width, height: 700, shell: true });
    try {
      await page.evaluate(() => { window.fixtureTheme('dark'); window.scene.activate('wind'); });
      await openDescription(page);
      const input = page.getByRole('textbox', { name: 'Description', exact: true });
      await input.fill('Description retained while the page changes shape.\n'.repeat(8));
      await input.evaluate((node) => node.setSelectionRange(8, 16));
      const before = await input.evaluate((node) => [node.value, node.selectionStart, node.selectionEnd, node.scrollHeight <= node.clientHeight]);
      await page.setViewportSize({ width: width === 320 ? 390 : 320, height: 700 });
      await page.locator('.st-step-page.is-phone').waitFor();
      await page.setViewportSize({ width, height: 700 });
      await page.locator(`.st-step-page${width < 744 ? '.is-phone' : ':not(.is-phone)'}`).waitFor();
      assert.deepEqual(await input.evaluate((node) => [node.value, node.selectionStart, node.selectionEnd, node.scrollHeight <= node.clientHeight]), before);
      assert.equal(before[3], true);
      const done = page.getByRole('button', { name: 'Done', exact: true });
      await done.scrollIntoViewIfNeeded();
      assert.equal(await done.evaluate((node) => {
        const bounds = node.getBoundingClientRect();
        return bounds.height >= 32 && bounds.bottom <= innerHeight && node.contains(document.elementFromPoint(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2));
      }), true);
      if (process.env.WM_INLINE_SCREENSHOTS) await page.screenshot({ path: `${process.env.WM_INLINE_SCREENSHOTS}/inline-dark-${width}.png` });
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

for (const action of ['Add step', 'Connect']) {
  hostTest(`tablet ${action}: a name being written is saved by the press on ⋯, and ${action} then changes the Graph`, async () => {
    const { page, errors } = await openHost({ width: 744, shell: true });
    try {
      await page.evaluate(() => window.scene.activate('wind'));
      await page.getByRole('button', { name: 'Edit name', exact: true }).click();
      await page.getByRole('textbox', { name: 'Name', exact: true }).fill('Saved before tablet action');
      const before = await page.evaluate(() => window.session.lattice.toTreeData().nodes.length);
      await page.getByRole('button', { name: 'More', exact: true }).click();
      assert.deepEqual(await page.evaluate(() => [window.draftStore.getSnapshot(), window.session.lattice.toTreeData().nodes.find((node) => node.id === 'wind').label]),
        [null, 'Saved before tablet action']);
      await page.getByRole('menuitem', { name: action, exact: true }).click();
      await page.getByRole('article').waitFor({ state: 'detached' });
      if (action === 'Add step') assert.equal(await page.evaluate(() => window.session.lattice.toTreeData().nodes.length), before + 1);
      else await page.getByRole('group', { name: 'Choose a step to connect', exact: true }).waitFor();
      assert.equal(await page.locator('.st-draft-decision').count(), 0);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}


hostTest('Keep editing restores the current choice in prerequisites', async () => {
  const { page, errors } = await openHost({ width: 744, shell: true });
  try {
    await page.evaluate(() => window.scene.activate('wind'));
    await openRequirements(page);
    const choice = page.getByRole('checkbox', { name: /Choose a course/ });
    await choice.click();
    const before = await page.evaluate(() => window.draftStore.getSnapshot().draft.draftValue);
    await page.evaluate(() => { window.fixtureSignOut(); });
    await page.getByRole('button', { name: 'Keep editing', exact: true }).click();
    await page.waitForFunction(() => !document.querySelector('.st-draft-decision'));
    await page.evaluate(() => new Promise(requestAnimationFrame));
    assert.equal(await choice.evaluate((node) => document.activeElement === node), true);
    assert.deepEqual(await page.evaluate(() => window.draftStore.getSnapshot().draft.draftValue), before);
    assert.equal(await page.evaluate(() => window.signOuts ?? 0), 0);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('a kind chosen from the meta line saves at once; Escape and a press away leave the kind as it was', async () => {
  const { page, errors } = await openHost({ width: 744, shell: true });
  const color = () => page.evaluate(() => window.session.lattice.toTreeData().nodes.find((node) => node.id === 'wind').color);
  try {
    await page.evaluate(() => window.scene.activate('wind'));
    const kind = page.getByRole('button', { name: /^Kind: / });
    await kind.click();
    assert.deepEqual([await kind.getAttribute('aria-expanded'), await page.evaluate(() => document.activeElement.getAttribute('aria-checked'))], ['true', 'true']);
    await page.keyboard.press('Escape');
    await page.getByRole('menu').waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement?.dataset.stepField === 'color');
    await kind.click();
    await page.locator('.st-step-article').click({ position: { x: 4, y: 4 } });
    await page.getByRole('menu').waitFor({ state: 'detached' });
    await kind.click();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
    await page.getByRole('menu').waitFor({ state: 'detached' });
    assert.notEqual(await color(), 'terracotta');
    assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_step_edit').map(({ props }) => props.step)),
      ['open', 'cancel', 'open', 'cancel', 'open', 'change', 'saved']);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('one conflict event describes each newly displayed peer value, including a synchronous save refusal', async () => {
  const { page, errors } = await openHost({ width: 390, shell: true });
  try {
    await page.evaluate(() => window.scene.activate('wind'));
    await openDescription(page);
    await page.getByRole('textbox', { name: 'Description', exact: true }).fill('Local content');
    await page.evaluate(() => {
      const save = [...document.querySelectorAll('button')].find((node) => node.textContent === 'Done' && node.getClientRects().length);
      window.session.dispatch({ kind: 'EditNode', id: 'wind', description: 'Peer one' });
      save.click();
    });
    await page.getByText('Latest: Peer one', { exact: true }).waitFor();
    assert.deepEqual(await page.evaluate(() => window.events.filter(({ name, props }) => name === 'roadmap_step_edit' && props.step === 'conflict')), [{ name: 'roadmap_step_edit', props: { step: 'conflict', field: 'description' } }]);
    await page.evaluate(() => {
      const save = [...document.querySelectorAll('button')].find((node) => node.textContent === 'Save anyway' && node.getClientRects().length);
      window.session.dispatch({ kind: 'EditNode', id: 'wind', description: 'Peer two' });
      save.click();
    });
    await page.getByText('Latest: Peer two', { exact: true }).waitFor();
    await page.getByRole('button', { name: 'Load latest', exact: true }).click();
    await page.getByRole('textbox', { name: 'Description', exact: true }).fill('New local content');
    await page.evaluate(() => window.session.dispatch({ kind: 'EditNode', id: 'wind', description: 'Peer three' }));
    await page.getByText('Latest: Peer three', { exact: true }).waitFor();
    assert.deepEqual(await page.evaluate(() => window.events.filter(({ name, props }) => name === 'roadmap_step_edit' && props.step === 'conflict')), Array.from({ length: 3 }, () => ({ name: 'roadmap_step_edit', props: { step: 'conflict', field: 'description' } })));
    assert.equal(await page.getByRole('textbox', { name: 'Description', exact: true }).inputValue(), 'New local content');
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('phone: the source in place rides the keyboard with its Done, under the Shell and a refusal, keeping its selection', async () => {
  const { page, errors } = await openHost({ width: 390, height: 844, shell: true });
  try {
    await page.evaluate(() => window.scene.activate('wind'));
    await openDescription(page);
    const field = page.getByRole('textbox', { name: 'Description', exact: true });
    await field.fill('Typing with a keyboard');
    await field.evaluate((node) => node.setSelectionRange(3, 8));
    await page.evaluate(() => {
      window.session.dispatch({ kind: 'RenameNode', id: 'wind', label: 'Peer name' });
      window.session.inFlight.set('keyboard-refusal', window.session.lattice.toFrame());
      window.session.receiveReject({ frameId: 'keyboard-refusal', code: 'server-error' });
    });
    await page.getByRole('alert').waitFor();
    const before = await page.locator('.st-step-page').boundingBox();
    await page.evaluate(() => {
      Object.defineProperty(visualViewport, 'height', { configurable: true, get: () => 450 });
      visualViewport.dispatchEvent(new Event('resize'));
    });
    await page.evaluate(() => new Promise(requestAnimationFrame));
    const geometry = await page.locator('.st-step-page').evaluate((layer) => {
      const box = (selector) => layer.querySelector(selector).getBoundingClientRect();
      const bar = box('.st-step-bar');
      const done = [...layer.querySelectorAll('button')].find((node) => node.textContent === 'Done').getBoundingClientRect();
      const band = layer.querySelector('.st-step-reach-band');
      return { top: bar.top, doneVisible: done.top >= bar.bottom && done.bottom <= visualViewport.offsetTop + visualViewport.height, band: band ? getComputedStyle(band).display : 'none' };
    });
    assert.deepEqual(geometry, { top: before.y, doneVisible: true, band: 'none' });
    assert.deepEqual(await field.evaluate((node) => [node.value, node.selectionStart, node.selectionEnd]), ['Typing with a keyboard', 3, 8]);
    if (process.env.WM_INLINE_SCREENSHOTS) await page.screenshot({ path: `${process.env.WM_INLINE_SCREENSHOTS}/fix-keyboard-inline.png` });
    await page.evaluate(() => {
      Object.defineProperty(visualViewport, 'scale', { configurable: true, get: () => 2 });
      visualViewport.dispatchEvent(new Event('resize'));
    });
    await page.evaluate(() => new Promise(requestAnimationFrame));
    assert.deepEqual(await page.locator('.st-step-page').boundingBox(), before);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});


hostTest('a press on ⋯ saves the shared field first; the copy recovery and the note then close on Escape alone', async () => {
  const { page, errors } = await openHost({ width: 390, shell: true, clipboardRefused: true });
  try {
    await page.evaluate(() => window.scene.activate('wind'));
    await openDescription(page);
    await page.getByRole('textbox', { name: 'Description', exact: true }).fill('Saved by a press away');
    await page.getByRole('button', { name: 'More', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Copy link', exact: true }).click();
    await page.locator('.st-step-copy-recovery').waitFor();
    assert.deepEqual(await page.evaluate(() => [window.draftStore.getSnapshot(), window.session.lattice.toTreeData().nodes.find((node) => node.id === 'wind').description]),
      [null, 'Saved by a press away']);
    await page.keyboard.press('Escape');
    assert.equal(await page.locator('.st-step-copy-recovery').count(), 0);
    await page.getByRole('button', { name: 'Add note', exact: true }).click();
    await page.getByRole('textbox', { name: 'Note', exact: true }).waitFor();
    await page.keyboard.press('Escape');
    await page.getByRole('textbox', { name: 'Note', exact: true }).waitFor({ state: 'detached' });
    assert.deepEqual([await page.locator('.st-draft-decision').count(), await page.getByRole('article', { name: 'Read the wind' }).count()], [0, 1]);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('an active draft blocks a stale Save while authority is unready and still responds to permission loss', async () => {
  const { page, errors } = await openHost({ width: 390, shell: true });
  try {
    await page.evaluate(() => window.scene.activate('wind'));
    await openDescription(page);
    await page.getByRole('textbox', { name: 'Description', exact: true }).fill('Keep my pending words');
    await page.evaluate(() => {
      window.writeAttempts = [];
      const dispatch = window.session.dispatch.bind(window.session);
      window.session.dispatch = (gesture) => { window.writeAttempts.push(gesture); return dispatch(gesture); };
      window.session.ready = false;
      const done = [...document.querySelectorAll('button')].find((node) => node.textContent === 'Done' && node.getClientRects().length);
      done.click();
      window.session.phase = 'syncing';
      window.session.emitStatus();
    });
    await page.getByRole('button', { name: 'Done', exact: true }).click();
    assert.deepEqual(await page.evaluate(() => window.writeAttempts), []);
    assert.equal(await page.evaluate(() => Boolean(window.draftStore.getSnapshot().unavailable)), false);
    assert.equal(await page.getByRole('textbox', { name: 'Description', exact: true }).inputValue(), 'Keep my pending words');
    await page.evaluate(() => window.dispatchEvent(new CustomEvent('wm-edit-forbidden', { detail: { code: 'not-yours' } })));
    await page.getByText('Editing is unavailable. Copy your draft or discard it.', { exact: true }).waitFor();
    assert.equal(await page.getByRole('button', { name: 'Done', exact: true }).count(), 0);
    await page.getByRole('button', { name: 'Copy draft', exact: true }).click();
    await page.waitForFunction(() => window.copied.length === 1);
    assert.deepEqual(await page.evaluate(() => window.copied), ['Keep my pending words']);
    assert.deepEqual(await page.evaluate(() => window.writeAttempts), []);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

for (const code of ['no-such-tree', 'sign-in-required']) {
  hostTest(`an anonymous device owner can save a local field after ${code} without acquiring server reach`, async () => {
    const { page, errors } = await openHost({ width: 390, shell: true, auth: 'ghost', deviceTrees: true });
    try {
      await page.evaluate((code) => {
        const ticket = window.draftScope.begin({ kind: 'anonymous' });
        window.draftScope.reconcile({ device: { meta: {}, activeReplica: { meta: { state: 'anon' } } } }, ticket);
        window.session.registry = window.fixtureRegistry;
        window.session.receiveReject({ code });
        window.deviceWrites = [];
        const dispatch = window.session.dispatch.bind(window.session);
        window.session.dispatch = (gesture) => { window.deviceWrites.push(gesture); return dispatch(gesture); };
        window.scene.activate('wind');
      }, code);
      await page.getByRole('button', { name: 'Edit name', exact: true }).click();
      const input = page.getByRole('textbox', { name: 'Name', exact: true });
      await input.waitFor();
      assert.deepEqual(await page.evaluate(() => ({ owner: window.draftScope.read.getSnapshot().owner, reach: window.session.reach,
        claimed: window.fixtureRegistry.get('t_sail').claimed, writes: window.deviceWrites })),
      { owner: { kind: 'anonymous' }, reach: 'reader', claimed: false, writes: [] });
      await input.fill('Read local gusts');
      await input.press('Enter');
      await page.getByRole('article', { name: 'Read local gusts', exact: true }).waitFor();
      assert.deepEqual(await page.evaluate(async () => {
        await window.session.persistNow();
        const saved = await window.session.store.load('t_sail');
        return { label: window.session.lattice.toTreeData().nodes.find((node) => node.id === 'wind').label,
          savedLabel: saved.frame.nodes.find((node) => node.id === 'wind').label, reach: window.session.reach,
          claimed: window.fixtureRegistry.get('t_sail').claimed, slot: window.draftStore.getSnapshot(), writes: window.deviceWrites };
      }), { label: 'Read local gusts', savedLabel: 'Read local gusts', reach: 'reader', claimed: false, slot: null,
        writes: [{ kind: 'EditNode', id: 'wind', label: 'Read local gusts' }] });
      assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_step_edit').map(({ props }) => props)),
        [{ step: 'open', field: 'label' }, { step: 'saved', field: 'label' }]);
      assert.deepEqual(await page.evaluate(() => window.issues), []);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

for (const loss of ['claim', 'device owner', 'permission']) {
  hostTest(`an anonymous device draft refuses a stale Save after a same-task ${loss} change`, async () => {
    const { page, errors } = await openHost({ width: 390, shell: true, auth: 'ghost', deviceTrees: true });
    try {
      await page.evaluate(() => {
        const ticket = window.draftScope.begin({ kind: 'anonymous' });
        window.draftScope.reconcile({ device: { meta: {}, activeReplica: { meta: { state: 'anon' } } } }, ticket);
        window.session.receiveReject({ code: 'no-such-tree' });
        window.scene.activate('wind');
      });
      await page.getByRole('button', { name: 'Edit name', exact: true }).click();
      await page.getByRole('textbox', { name: 'Name', exact: true }).fill('Keep this refused local name');
      await page.evaluate((loss) => {
        window.deviceWrites = [];
        const dispatch = window.session.dispatch.bind(window.session);
        window.session.dispatch = (gesture) => { window.deviceWrites.push(gesture); return dispatch(gesture); };
        if (loss === 'claim') window.fixtureRegistry.attribute(['t_sail'], 'u_fixture');
        if (loss === 'device owner') window.fixtureRegistry.record('t_sail', 'Learn to sail', 'u_other');
        if (loss === 'permission') window.dispatchEvent(new CustomEvent('wm-edit-forbidden', { detail: { code: 'not-yours' } }));
        document.querySelector('.st-inline-title').form.requestSubmit();
      }, loss);
      await page.getByText('Editing is unavailable. Copy your draft or discard it.', { exact: true }).waitFor();
      assert.equal(await page.locator('.st-inline-title').count(), 0);
      assert.deepEqual(await page.evaluate(() => window.deviceWrites), []);
      assert.equal(await page.evaluate(() => window.session.lattice.toTreeData().nodes.find((node) => node.id === 'wind').label), 'Read the wind');
      await page.getByRole('button', { name: 'Copy draft', exact: true }).click();
      await page.waitForFunction(() => window.copied.length === 1);
      assert.deepEqual(await page.evaluate(() => window.copied), ['Keep this refused local name']);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

for (const kind of ['claimed', 'reader', 'shared']) {
  hostTest(`device index presence does not grant inline editing to a ${kind} roadmap with reader reach`, async () => {
    const { page, errors } = await openHost({ width: 390, shell: true, auth: 'ghost', deviceTrees: true,
      role: kind === 'reader' ? 'reader' : 'owner', ...(kind === 'shared' ? { address: '#/t/' } : {}) });
    try {
      await page.evaluate((kind) => {
        if (kind === 'claimed') {
          window.fixtureRegistry.attribute(['t_sail'], 'u_fixture');
          window.dispatchEvent(new CustomEvent('wm-tree-claimed', { detail: { treeId: 't_sail' } }));
        }
        window.session.receiveReject({ code: 'no-such-tree' });
        window.scene.activate('wind');
      }, kind);
      await page.getByRole('article', { name: 'Read the wind', exact: true }).waitFor();
      if (kind === 'claimed') await page.getByRole('button', { name: 'Edit name', exact: true }).click();
      else assert.equal(await page.getByRole('button', { name: 'Edit name', exact: true }).count(), 0);
      assert.equal(await page.getByRole('textbox', { name: 'Name', exact: true }).count(), 0);
      assert.equal(await page.evaluate(() => window.draftStore.getSnapshot()), null);
      assert.equal(await page.evaluate(() => window.session.lattice.toTreeData().nodes.find((node) => node.id === 'wind').label), 'Read the wind');
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

// While a field's value changed elsewhere, every way out but Save anyway keeps the field open with its draft, leaves the
// other writer's value standing and brings focus to the notice; Save anyway then replaces it.
const held = async (page, field, value) => ({
  open: await page.getByRole('textbox', { name: field === 'label' ? 'Name' : 'Description', exact: true }).count(),
  draft: await page.getByRole('textbox', { name: field === 'label' ? 'Name' : 'Description', exact: true }).inputValue().catch(() => null),
  kept: await page.evaluate(([field]) => window.session.lattice.toTreeData().nodes.find((node) => node.id === 'wind')[field], [field]),
  focus: await page.evaluate(() => document.activeElement.classList.contains('st-inline-notice')),
  value,
});
for (const [way, leave] of [
  ['Done', (page) => page.getByRole('button', { name: 'Done', exact: true }).click()],
  ['⌘↵', (page) => page.getByRole('textbox', { name: 'Description', exact: true }).press('Meta+Enter')],
  ['Escape', (page) => page.getByRole('textbox', { name: 'Description', exact: true }).press('Escape')],
  ['a press away', (page) => page.mouse.click(1300, 700)],
]) {
  hostTest(`a description changed elsewhere is not replaced by ${way}: the field stays open on its draft, focus on the notice, until Save anyway`, async () => {
    const { page, errors } = await openHost({ width: 1440, shell: true });
    try {
      await page.evaluate(() => window.scene.activate('wind'));
      await openDescription(page);
      await page.getByRole('textbox', { name: 'Description', exact: true }).fill('Mine');
      await page.evaluate(() => window.session.dispatch({ kind: 'EditNode', id: 'wind', description: 'Theirs' }));
      await page.getByText('Latest: Theirs', { exact: true }).waitFor();
      await leave(page);
      await page.waitForFunction(() => document.activeElement.classList.contains('st-inline-notice'));
      assert.deepEqual(await held(page, 'description', way), { open: 1, draft: 'Mine', kept: 'Theirs', focus: true, value: way });
      await page.getByRole('button', { name: 'Save anyway', exact: true }).click();
      await page.getByRole('textbox', { name: 'Description', exact: true }).waitFor({ state: 'detached' });
      assert.equal(await page.evaluate(() => window.session.lattice.toTreeData().nodes.find((node) => node.id === 'wind').description), 'Mine');
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

for (const [way, leave] of [
  ['Enter', (page) => page.getByRole('textbox', { name: 'Name', exact: true }).press('Enter')],
  ['a press away', (page) => page.mouse.click(1300, 700)],
]) {
  hostTest(`a name changed elsewhere is not replaced by ${way}: the field stays open on its draft, focus on the notice, until Save anyway`, async () => {
    const { page, errors } = await openHost({ width: 1440, shell: true });
    try {
      await page.evaluate(() => window.scene.activate('wind'));
      await page.getByRole('button', { name: 'Edit name', exact: true }).click();
      await page.getByRole('textbox', { name: 'Name', exact: true }).fill('Read my gusts');
      await page.evaluate(() => window.session.dispatch({ kind: 'RenameNode', id: 'wind', label: 'Read their gusts' }));
      await page.getByText('Latest: Read their gusts', { exact: true }).waitFor();
      await leave(page);
      await page.waitForFunction(() => document.activeElement.classList.contains('st-inline-notice'));
      assert.deepEqual(await held(page, 'label', way), { open: 1, draft: 'Read my gusts', kept: 'Read their gusts', focus: true, value: way });
      await page.getByRole('button', { name: 'Load latest', exact: true }).click();
      assert.equal(await page.getByRole('textbox', { name: 'Name', exact: true }).inputValue(), 'Read their gusts');
      await page.getByRole('textbox', { name: 'Name', exact: true }).fill('Read my gusts again');
      await page.getByRole('textbox', { name: 'Name', exact: true }).press('Enter');
      await page.getByRole('textbox', { name: 'Name', exact: true }).waitFor({ state: 'detached' });
      assert.equal(await page.evaluate(() => window.session.lattice.toTreeData().nodes.find((node) => node.id === 'wind').label), 'Read my gusts again');
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

hostTest('the kinds menu opens on the kind the step holds, wherever it stands in the list', async () => {
  const { page, errors } = await openHost({ width: 1440, shell: true });
  try {
    await page.evaluate(() => {
      window.session.dispatch({ kind: 'EditNode', id: 'wind', color: 'plum' });
      window.scene.activate('wind');
    });
    await page.getByRole('button', { name: /^Kind: / }).click();
    await page.getByRole('menu').waitFor();
    assert.deepEqual(await page.evaluate(() => {
      const items = [...document.querySelectorAll('[role="menuitemradio"]')];
      return { at: items.indexOf(document.activeElement), of: items.length, name: document.activeElement.textContent, checked: document.activeElement.getAttribute('aria-checked') };
    }), { at: 5, of: 6, name: 'Plum', checked: 'true' });
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});
