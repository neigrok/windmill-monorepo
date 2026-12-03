import assert from 'node:assert/strict';
import { ChangeStep } from '../../../../src/products/roadmap/domain/steps.js';
import { TREE, hostTest, landed, openHost, pulled, startRoadmapHost } from '../skillTreeViewHost.js';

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
      await landed(page, () => { const node = window.session.treeData().nodes.find((node) => node.id === 'wind'); return { label: node.label, description: node.description, color: node.color, prerequisites: node.prerequisites }; },
        { label: 'Read gusts', description: 'Peer description', color: 'plum', prerequisites: ['course'] });
      await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === 'Edit name');
      await openDescription(page);
      await page.getByRole('textbox', { name: 'Description', exact: true }).fill('');
      await page.getByRole('button', { name: 'Done', exact: true }).click();
      await page.getByRole('textbox', { name: 'Description', exact: true }).waitFor({ state: 'detached' });
      await landed(page, () => window.session.treeData().nodes.find((node) => node.id === 'wind').description ?? '', '');
      await page.getByRole('button', { name: /^Kind: / }).click();
      const kinds = page.getByRole('menuitemradio');
      assert.deepEqual(await kinds.evaluateAll((nodes) => nodes.map((node) => node.getBoundingClientRect().height >= (innerWidth < 744 ? 44 : 36))), Array(6).fill(true));
      if (process.env.WM_INLINE_SCREENSHOTS && width === 390) await page.screenshot({ path: `${process.env.WM_INLINE_SCREENSHOTS}/inline-light-390-kind.png` });
      await page.getByRole('menuitemradio', { name: 'Sky', exact: true }).click();
      await kinds.first().waitFor({ state: 'detached' });
      await landed(page, () => window.session.treeData().nodes.find((node) => node.id === 'wind').color, 'sky');
      await openRequirements(page);
      await page.getByRole('checkbox', { name: /Choose a course/ }).click();
      assert.deepEqual(await page.evaluate(() => window.session.treeData().nodes.find((node) => node.id === 'wind').prerequisites), ['course']);
      await page.getByRole('button', { name: 'Save', exact: true }).click();
      await page.getByRole('checkbox', { name: /Choose a course/ }).waitFor({ state: 'detached' });
      await landed(page, () => window.session.treeData().nodes.find((node) => node.id === 'wind').prerequisites, []);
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
    assert.equal(await page.evaluate(() => location.hash), '#/app/t_5a11000000000001?step=wind');
    await page.evaluate(() => history.back());
    await page.getByRole('button', { name: 'Discard', exact: true }).click();
    await page.getByRole('article').waitFor({ state: 'detached' });
    assert.equal(await page.evaluate(() => location.hash), '#/app/t_5a11000000000001');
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
      const before = await page.evaluate(() => window.session.treeData().nodes.length);
      await page.getByRole('button', { name: 'More', exact: true }).click();
      await landed(page, () => window.session.treeData().nodes.find((node) => node.id === 'wind').label, 'Saved before tablet action');
      assert.equal(await page.evaluate(() => window.draftStore.getSnapshot()), null);
      await page.getByRole('menuitem', { name: action, exact: true }).click();
      await page.getByRole('article').waitFor({ state: 'detached' });
      if (action === 'Add step') await page.waitForFunction((count) => window.session.treeData().nodes.length === count, before + 1, { timeout: 5000 });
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
    await page.waitForFunction(() => window.session.treeData().nodes.find((node) => node.id === 'wind').color !== 'terracotta');
    assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_step_edit').map(({ props }) => props.step)),
      ['open', 'cancel', 'open', 'cancel', 'open', 'change', 'saved']);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('one conflict event describes each newly displayed peer value', async () => {
  const { page, errors, device } = await openHost({ width: 390, shell: true });
  // Another device of the owner's changes the step's description, and this page pulls it.
  const peer = async (description) => {
    await device.run(new ChangeStep(TREE, 'wind', { description }));
    await pulled(page, (wanted) => window.session.treeData().nodes.find((node) => node.id === 'wind').description === wanted, description);
  };
  try {
    await page.evaluate(() => window.scene.activate('wind'));
    await openDescription(page);
    await page.getByRole('textbox', { name: 'Description', exact: true }).fill('Local content');
    await peer('Peer one');
    await page.getByRole('button', { name: 'Done', exact: true }).click();
    await page.getByText('Latest: Peer one', { exact: true }).waitFor();
    assert.deepEqual(await page.evaluate(() => window.events.filter(({ name, props }) => name === 'roadmap_step_edit' && props.step === 'conflict')), [{ name: 'roadmap_step_edit', props: { step: 'conflict', field: 'description' } }]);
    await peer('Peer two');
    await page.getByText('Latest: Peer two', { exact: true }).waitFor();
    await page.getByRole('button', { name: 'Load latest', exact: true }).click();
    await page.getByRole('textbox', { name: 'Description', exact: true }).fill('New local content');
    await peer('Peer three');
    await page.getByText('Latest: Peer three', { exact: true }).waitFor();
    assert.deepEqual(await page.evaluate(() => window.events.filter(({ name, props }) => name === 'roadmap_step_edit' && props.step === 'conflict')), Array.from({ length: 3 }, () => ({ name: 'roadmap_step_edit', props: { step: 'conflict', field: 'description' } })));
    assert.equal(await page.getByRole('textbox', { name: 'Description', exact: true }).inputValue(), 'New local content');
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('phone: the source in place rides the keyboard with its Done, under the Shell, keeping its selection', async () => {
  const { page, errors } = await openHost({ width: 390, height: 844, shell: true });
  try {
    await page.evaluate(() => window.scene.activate('wind'));
    await openDescription(page);
    const field = page.getByRole('textbox', { name: 'Description', exact: true });
    await field.fill('Typing with a keyboard');
    await field.evaluate((node) => node.setSelectionRange(3, 8));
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
    await landed(page, () => window.session.treeData().nodes.find((node) => node.id === 'wind').description, 'Saved by a press away');
    assert.equal(await page.evaluate(() => window.draftStore.getSnapshot()), null);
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

hostTest('an anonymous device owner saves a field to the roadmap the browser keeps', async () => {
  const { page, errors } = await openHost({ width: 390, shell: true, auth: 'ghost' });
  try {
    await page.evaluate(() => window.scene.activate('wind'));
    await page.getByRole('button', { name: 'Edit name', exact: true }).click();
    const input = page.getByRole('textbox', { name: 'Name', exact: true });
    await input.fill('Read local gusts');
    await input.press('Enter');
    await page.getByRole('article', { name: 'Read local gusts', exact: true }).waitFor();
    assert.deepEqual(await page.evaluate(() => ({ label: window.session.treeData().nodes.find((node) => node.id === 'wind').label,
      bound: window.engine.device.activeReplica.meta.state, slot: window.draftStore.getSnapshot() })), { label: 'Read local gusts', bound: 'anon', slot: null });
    assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_step_edit').map(({ props }) => props)),
      [{ step: 'open', field: 'label' }, { step: 'saved', field: 'label' }]);
    assert.deepEqual(await page.evaluate(() => window.issues), []);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

// While a field's value changed elsewhere, every way out but Save anyway keeps the field open with its draft, leaves the
// other writer's value standing and brings focus to the notice; Save anyway then replaces it.
const held = async (page, field, value) => ({
  open: await page.getByRole('textbox', { name: field === 'label' ? 'Name' : 'Description', exact: true }).count(),
  draft: await page.getByRole('textbox', { name: field === 'label' ? 'Name' : 'Description', exact: true }).inputValue().catch(() => null),
  kept: await page.evaluate(([field]) => window.session.treeData().nodes.find((node) => node.id === 'wind')[field], [field]),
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
      await landed(page, () => window.session.treeData().nodes.find((node) => node.id === 'wind').description, 'Mine');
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
      await landed(page, () => window.session.treeData().nodes.find((node) => node.id === 'wind').label, 'Read my gusts again');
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
    // Named for the kind the write gives the step, the control is pressed once that write has landed.
    await page.getByRole('button', { name: 'Kind: Plum', exact: true }).click();
    await page.getByRole('menu').waitFor();
    assert.deepEqual(await page.evaluate(() => {
      const items = [...document.querySelectorAll('[role="menuitemradio"]')];
      return { at: items.indexOf(document.activeElement), of: items.length, name: document.activeElement.textContent, checked: document.activeElement.getAttribute('aria-checked') };
    }), { at: 5, of: 6, name: 'Plum', checked: 'true' });
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});
