import assert from 'node:assert/strict';
import { hostTest, headMore, landed, openHost, pulled, startRoadmapHost } from './skillTreeViewHost.js';
import { CreateFolder } from '../../../src/products/roadmap/domain/folders.js';

startRoadmapHost();

// The folder the open roadmap is in, by its name, as the device's copy holds it.
const place = () => {
  const { folders, folder } = window.session.roadmap().filed;
  return folders.find(({ id }) => id === folder)?.name ?? null;
};
const folderEvents = () => window.events.filter(({ name }) => name === 'roadmap_folder').map(({ props }) => props);
const picker = (page) => page.getByRole('menu').evaluate((menu) => [...menu.querySelectorAll('[role^="menuitem"]')]
  .map((item) => `${item.getAttribute('aria-checked') === 'true' ? '✓ ' : ''}${item.textContent}`));

hostTest('the head’s ⋯ says the roadmap’s folder and moves it to another, with an Undo that brings it back', async () => {
  const { page, errors, device } = await openHost({ shell: true });
  try {
    await device.run(new CreateFolder('Work'));
    await pulled(page, () => window.session.roadmap().filed.folders.length === 1);

    await headMore(page).click();
    await page.getByRole('menuitem', { name: /^Move to folder/ }).click();
    await page.getByRole('menuitemradio', { name: 'Work' }).waitFor();
    assert.deepEqual(await picker(page), ['Move to folder', 'Work', '✓ No folder', 'New folder']);

    await page.getByRole('menuitemradio', { name: 'Work' }).click();
    await landed(page, place, 'Work');
    await page.locator('.st-board-toast-message', { hasText: 'Moved to Work' }).waitFor();
    await headMore(page).click();
    assert.equal(await page.getByRole('menuitem', { name: /^Move to folder/ }).textContent(), 'Move to folderIn Work');
    await page.keyboard.press('Escape');

    await page.getByRole('button', { name: 'Undo', exact: true }).click();
    await landed(page, place, null);
    assert.deepEqual({ events: await page.evaluate(folderEvents), errors }, {
      events: [{ step: 'move', door: 'more', to: 'folder', place: 'account' }, { step: 'move_undo', door: 'more', to: 'none', place: 'account' }],
      errors: [],
    });
  } finally { await page.close(); }
});

hostTest('a phone’s Roadmap sheet leads to the same places, and New folder there makes a folder and files the roadmap in it at once', async () => {
  const { page, errors } = await openHost({ shell: true, width: 390, height: 844, touch: true });
  try {
    await page.locator('.st-roadmap-title-button').click();
    await page.getByRole('button', { name: 'Folder None', exact: true }).click();
    await page.getByRole('dialog', { name: 'Move to folder' }).getByRole('menuitem', { name: 'New folder' }).click();

    const naming = page.getByRole('dialog', { name: 'New folder' });
    await naming.getByRole('textbox').fill('Water');
    await naming.getByRole('button', { name: 'Create folder' }).click();
    await naming.waitFor({ state: 'detached' });
    await landed(page, place, 'Water');
    await page.locator('.st-board-toast-message', { hasText: 'Moved to Water' }).waitFor();
    assert.deepEqual({ events: await page.evaluate(folderEvents), errors }, {
      events: [{ step: 'create', door: 'picker', guide: 'none', place: 'account' }, { step: 'move', door: 'sheet', to: 'folder', place: 'account' }],
      errors: [],
    });
  } finally { await page.close(); }
});
