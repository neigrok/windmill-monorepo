// §2.5 of the wave-8 architecture: every way to edit a step has its Board home.

import assert from 'node:assert/strict';
import { chooseInHead, hostTest, landed, openHost, startRoadmapHost } from './skillTreeViewHost.js';
import { COMPOSER, LABELS, PICKER } from '../../../src/products/roadmap/copy.js';

startRoadmapHost();

const everyWidth = [320, 390, 744, 1440];

async function openStep(page, id) {
  await page.locator(`.st-board-card[data-step-id="${id}"]`).evaluate((card) => card.click());
  await page.locator('.st-board-step-layer article').waitFor();
}

async function openColumn(page, width, column) {
  if (width >= 1024) return;
  if (width >= 744) {
    const show = page.getByRole('button', { name: `${LABELS.show} ${column}`, exact: true });
    if (await show.count() > 0) await show.click();
    return;
  }
  await page.getByRole('tab', { name: new RegExp(`^${column},`) }).click();
}

// A step as the room's session holds it once its write has landed.
const savedStep = (id) => {
  const { label, description, color, prerequisites } = window.session.treeData().nodes.find((node) => node.id === id);
  return { label, description, color, prerequisites: [...prerequisites].sort() };
};
const savedPrerequisites = (id) => [...window.session.treeData().nodes.find((node) => node.id === id).prerequisites].sort();

for (const width of everyWidth) {
  hostTest(`§2.5 Rename, describe, recolor one: Edit step at ${width}px for owner`, async () => {
    const { page, errors } = await openHost({ width, surface: 'board' });
    try {
      await openStep(page, 'wind');
      await page.getByRole('button', { name: 'Edit name', exact: true }).click();
      await page.getByRole('textbox', { name: COMPOSER.name, exact: true }).fill('Read gusts');
      await page.getByRole('button', { name: 'Save', exact: true }).filter({ visible: true }).click();
      await page.getByRole('button', { name: 'Edit description', exact: true }).click();
      await page.getByRole('textbox', { name: 'Description', exact: true }).fill('Watch the water.');
      await page.getByRole('button', { name: 'Save', exact: true }).filter({ visible: true }).click();
      await page.getByRole('button', { name: 'Edit kind', exact: true }).click();
      await page.getByRole('radio', { name: 'Sky', exact: true }).click();
      await page.getByRole('button', { name: 'Save', exact: true }).filter({ visible: true }).click();
      await page.getByRole('article', { name: 'Read gusts', exact: true }).waitFor();
      await landed(page, savedStep, { label: 'Read gusts', description: 'Watch the water.', color: 'sky', prerequisites: ['course'] }, 'wind');
      assert.equal(await page.locator('.st-ticker').count(), 0);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });

  hostTest(`§2.5 Rename, describe, recolor one · add a prerequisite: a reader has no Edit step at ${width}px`, async () => {
    const { page, errors } = await openHost({ width, role: 'reader', surface: 'board' });
    try {
      await openStep(page, 'wind');
      assert.equal(await page.getByRole('button', { name: 'Edit name', exact: true }).count(), 0);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });

  hostTest(`§2.5 Add a prerequisite: Edit step's picker at ${width}px for owner`, async () => {
    const { page, errors } = await openHost({ width, surface: 'board' });
    try {
      await openColumn(page, width, 'Locked');
      await openStep(page, 'dock');
      await page.getByRole('button', { name: 'Edit prerequisites', exact: true }).click();
      await page.getByRole('checkbox', { name: /^Choose a course/ }).click();
      await page.getByRole('button', { name: 'Save', exact: true }).filter({ visible: true }).click();
      await page.getByRole('article', { name: 'Leave the dock', exact: true }).waitFor();
      await landed(page, savedPrerequisites, ['course', 'wind'], 'dock');
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });

  hostTest(`§2.5 Add a step under this one (G8-L1): New step and choose the prerequisite at ${width}px for owner`, async () => {
    const { page, errors } = await openHost({ width, surface: 'board', shell: true });
    try {
      // The phone's band and the wide head carry New step; between 744 and 760 it is a row of the head's ⋯.
      if (width >= 744 && width < 760) await chooseInHead(page, LABELS.newStep);
      else await page.getByRole('button', { name: LABELS.newStep, exact: true }).first().click();
      await page.getByRole('textbox', { name: COMPOSER.name, exact: true }).fill('Reef the sail');
      await page.locator('.st-board-draft-needs').click();
      await page.getByRole('checkbox', { name: /^Read the wind/ }).click();
      await page.getByRole('button', { name: PICKER.apply, exact: true }).click();
      await page.getByRole('button', { name: COMPOSER.create, exact: true }).click();
      await page.locator('.st-board-toast-message').waitFor();
      const created = await page.evaluate(() => window.session.treeData().nodes.find(({ label }) => label === 'Reef the sail').id);
      await landed(page, savedPrerequisites, ['wind'], created);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

hostTest('Graph activation edits through the shared document', async () => {
  const { page, errors } = await openHost({ surface: 'tree' });
  try {
    await page.evaluate(() => window.scene.activate('wind'));
    await page.getByRole('button', { name: 'Edit name', exact: true }).click();
    await page.getByRole('textbox', { name: COMPOSER.name, exact: true }).fill('Read gusts');
    await page.getByRole('button', { name: 'Save', exact: true }).filter({ visible: true }).click();
    await page.getByRole('article', { name: 'Read gusts' }).waitFor();
    assert.equal(await page.locator('.st-detail-panel--open').count(), 0);
    await landed(page, savedStep, { label: 'Read gusts', description: undefined, color: 'terracotta', prerequisites: ['course'] }, 'wind');
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});
