import assert from 'node:assert/strict';
import { chooseInHead, headControl, headMore, hostTest, openHost, origin, startRoadmapHost } from './skillTreeViewHost.js';
import { DEMO_BYLINE, FORK_OFFER, LINK_COPIED, ROADMAP_VERBS } from '../../../src/products/roadmap/copy.js';

startRoadmapHost();

for (const [role, demo] of [['owner', false], ['reader', false], ['reader', true]]) {
  hostTest(`Chromium: view-open is once per visit for ${demo ? 'demo' : role}`, async () => {
    const { page, errors } = await openHost({ role, demo });
    try {
      await page.getByRole('radio', { name: 'Board', exact: true }).click();
      await page.getByRole('radio', { name: 'Graph', exact: true }).click();
      assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_view_open')), [
        { name: 'roadmap_view_open', props: { view: 'graph', band: 'desktop', role: demo ? 'demo' : role, door: role === 'reader' && !demo ? 'default' : 'saved', ...(role === 'owner' ? { trees: 'none' } : {}) } },
      ]);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

hostTest('Chromium: the demo with no saved choice lands on the Graph through its default door', async () => {
  const { page, errors } = await openHost({ role: 'reader', demo: true, surface: 'none' });
  try {
    await page.locator('.st-roadmap-identity[data-role="demo"][data-view="tree"]').waitFor();
    await page.waitForFunction(() => window.events.some(({ name }) => name === 'roadmap_view_open'));
    assert.deepEqual(await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_view_open')), [
      { name: 'roadmap_view_open', props: { view: 'graph', band: 'desktop', role: 'demo', door: 'default' } },
    ]);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

for (const width of [1440, 744, 390]) {
  hostTest(`Chromium: the demo at ${width}px keeps Share and Fork in the head${width < 744 ? ', its phone Board offer and no roadmap sheet' : ''}`, async () => {
    const { page, errors } = await openHost({ width, role: 'reader', demo: true, shell: true });
    const press = (name) => (width >= 760 ? headControl(page, name).click() : chooseInHead(page, name));
    try {
      const row = page.locator('.st-roadmap-identity[data-role="demo"]');
      await row.waitFor();
      assert.equal(await row.getByText(width < 744 ? DEMO_BYLINE.phone : DEMO_BYLINE.wide, { exact: true }).count(), 1);
      assert.equal(await page.locator('.st-demo-board-identity').count(), 0);
      assert.equal(await row.getByRole('button', { name: ROADMAP_VERBS.shareRoadmap, exact: true }).count(), 0, 'the row holds no verb of the head\'s');
      if (width < 744) {
        assert.equal(await row.locator('.st-roadmap-title-button').count(), 0);
        await row.getByRole('radio', { name: 'Board', exact: true }).click();
        await page.getByRole('button', { name: FORK_OFFER, exact: true }).waitFor();
        await row.getByRole('radio', { name: 'Graph', exact: true }).click();
      }
      await press(ROADMAP_VERBS.shareRoadmap);
      await page.locator('.st-board-toast-message').filter({ hasText: LINK_COPIED }).waitFor();
      assert.deepEqual(await page.evaluate(() => window.copied), [`${origin}/t/t_5a11000000000001`]);
      await row.getByRole('radio', { name: 'Board', exact: true }).click();
      assert.equal(await row.getAttribute('data-view'), 'board');
      await press(ROADMAP_VERBS.shareRoadmap);
      await page.waitForFunction(() => window.copied.length === 2);
      assert.deepEqual(await page.evaluate(() => window.copied), [`${origin}/t/t_5a11000000000001`, `${origin}/t/t_5a11000000000001`]);
      assert.equal(await page.locator('.st-board-toast-message').textContent(), LINK_COPIED);
      await press(ROADMAP_VERBS.fork);
      await page.getByRole('heading', { name: 'Make it yours', exact: true }).waitFor();
      await page.keyboard.press('Escape');
      await page.waitForFunction(() => document.activeElement !== document.body);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

hostTest('Chromium: a browser that holds nothing in its storage has Coach in the room, its ✦ in the head and ⌘K opening it, for an owner signed in and signed out and for a reader; the demo has neither, nor does its step page at 1440 or 390, where no Ask Coach, no ✦ and no row of the head\'s ⋯ stands and Coach\'s address opens nothing', async () => {
  const visit = async (options) => {
    const { page, errors } = await openHost({ width: 1440, shell: true, ...options });
    try {
      const doors = await page.getByRole('banner').locator('[data-room-action]').evaluateAll((controls) => controls.map((control) => control.dataset.roomAction));
      await page.keyboard.press('Meta+k');
      if (doors.includes('coach')) await page.getByRole('complementary', { name: 'Coach', exact: true }).waitFor();
      else await page.evaluate(() => new Promise((drawn) => requestAnimationFrame(() => requestAnimationFrame(drawn))));
      return { doors, coach: await page.locator('.st-coach').count(),
        opened: await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_coach_opened').map(({ props }) => props)), errors };
    } finally { await page.close(); }
  };
  // The demo's step page: the controls of the page and of a phone's reach band, the verbs of the head (its ⋯'s rows where
  // the ⋯ holds them all), and what ⌘K and Coach's own address of the room leave.
  const demoStep = async (width) => {
    const { page, errors } = await openHost({ role: 'reader', demo: true, shell: true, step: 'wind', width });
    try {
      await page.locator('.st-step-article').waitFor();
      const controls = await page.locator('.st-step-article, .st-step-reach-band').getByRole('button')
        .evaluateAll((buttons) => buttons.map((button) => button.getAttribute('aria-label') ?? button.textContent));
      const head = width < 760
        ? await headMore(page).click().then(() => page.getByRole('menu').getByRole('menuitem').allTextContents())
        : await page.getByRole('banner').locator('[data-room-action]').evaluateAll((verbs) => verbs.map((verb) => verb.dataset.roomAction));
      if (width < 760) await page.keyboard.press('Escape');
      await page.keyboard.press('Meta+k');
      await page.evaluate(() => { location.hash = '#/app/t_5a11000000000001/coach'; });
      await page.evaluate(() => new Promise((drawn) => requestAnimationFrame(() => requestAnimationFrame(drawn))));
      return { controls, head, coach: await page.locator('.st-coach, .st-step-ask-coach, .st-step-band-coach').count(),
        opened: await page.evaluate(() => window.events.filter(({ name }) => name === 'roadmap_coach_opened').length), errors };
    } finally { await page.close(); }
  };
  const opened = [{ entry: 'key', frame: 'docked' }];
  const relations = ['1 step to go', 'Requires1', 'Opens1'];
  assert.deepEqual({
    signedIn: await visit({ role: 'owner' }),
    signedOut: await visit({ role: 'owner', auth: 'ghost' }),
    reader: await visit({ role: 'reader' }),
    demo: await visit({ role: 'reader', demo: true }),
    demoStep: { desk: await demoStep(1440), phone: await demoStep(390) },
  }, {
    signedIn: { doors: ['share', 'coach', 'newStep'], coach: 1, opened, errors: [] },
    signedOut: { doors: ['share', 'coach', 'newStep'], coach: 1, opened, errors: [] },
    reader: { doors: ['coach', 'share', 'fork'], coach: 1, opened, errors: [] },
    demo: { doors: ['share', 'fork'], coach: 0, opened: [], errors: [] },
    demoStep: {
      desk: { controls: relations, head: ['share', 'fork'], coach: 0, opened: 0, errors: [] },
      phone: { controls: relations, head: [ROADMAP_VERBS.fork, ROADMAP_VERBS.shareRoadmap], coach: 0, opened: 0, errors: [] },
    },
  });
});

hostTest('Chromium: the head says Share opens a dialog, and Share says whether its dialog stands open and is pressed while it does, as the ⋯ is while Activity is open', async () => {
  const { page, errors } = await openHost({ width: 1440, surface: 'tree', shell: true });
  try {
    await page.evaluate(() => document.fonts.ready);
    // A control's state as a screen reader hears it, and whether it wears the pressed fill once the pointer is away.
    const said = (control) => control.evaluate((button) => {
      const probe = document.createElement('i');
      probe.style.color = 'var(--surface-hover)';
      document.body.append(probe);
      const hover = getComputedStyle(probe).color;
      probe.remove();
      return { popup: button.getAttribute('aria-haspopup'), expanded: button.getAttribute('aria-expanded'), pressed: button.getAttribute('aria-pressed'),
        filled: getComputedStyle(button).backgroundColor === hover };
    });
    const away = async () => {
      await page.mouse.move(700, 880);
      await page.waitForTimeout(250);
    };
    const share = headControl(page, ROADMAP_VERBS.shareRoadmap);
    const shut = { share: await said(share), more: await said(headMore(page)) };
    await share.click();
    const sharing = page.getByRole('dialog', { name: ROADMAP_VERBS.shareRoadmap, exact: true });
    await sharing.waitFor();
    await away();
    const shareOpen = await said(share);
    await page.keyboard.press('Escape');
    await sharing.waitFor({ state: 'detached' });
    await chooseInHead(page, ROADMAP_VERBS.activity);
    await page.locator('.st-activity').first().waitFor();
    await away();
    const activityOpen = await said(headMore(page));
    assert.deepEqual({ shut, shareOpen, activityOpen }, {
      shut: {
        share: { popup: 'dialog', expanded: 'false', pressed: null, filled: false },
        more: { popup: 'menu', expanded: 'false', pressed: 'false', filled: false },
      },
      shareOpen: { popup: 'dialog', expanded: 'true', pressed: null, filled: true },
      activityOpen: { popup: 'menu', expanded: 'false', pressed: 'true', filled: true },
    });
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: Share\'s popover closes as the window narrows past 760 and its icon folds into the ⋯, and focus goes to the ⋯', async () => {
  const { page, errors } = await openHost({ width: 1440, surface: 'board', shell: true });
  try {
    await headControl(page, ROADMAP_VERBS.shareRoadmap).click();
    const sharing = page.getByRole('dialog', { name: ROADMAP_VERBS.shareRoadmap, exact: true });
    await sharing.waitFor();
    await page.setViewportSize({ width: 700, height: 1000 });
    await sharing.waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement?.matches('[data-room-actions-more]') && document.activeElement.getClientRects().length > 0);
    assert.equal(await headMore(page).getAttribute('aria-pressed'), 'false');
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

hostTest('Chromium: a head icon reached by Tab names itself in its tooltip until Escape or Tab moves on, and a press shows none', async () => {
  const { page, errors } = await openHost({ width: 1440, surface: 'board', shell: true });
  try {
    await page.evaluate(() => document.fonts.ready);
    const share = headControl(page, ROADMAP_VERBS.shareRoadmap);
    const tip = share.locator('..').locator(':scope > span');
    for (let press = 0; press < 30 && !await share.evaluate((button) => button === document.activeElement); press += 1) await page.keyboard.press('Tab');
    const tabbed = await tip.textContent();
    await page.keyboard.press('Escape');
    const escaped = { tip: await tip.count(), focused: await share.evaluate((button) => button === document.activeElement) };
    await page.keyboard.press('Shift+Tab');
    await page.keyboard.press('Tab');
    await tip.waitFor();
    await page.keyboard.press('Tab');
    const left = await tip.count();
    await share.click();
    await page.getByRole('dialog', { name: ROADMAP_VERBS.shareRoadmap, exact: true }).waitFor();
    await page.mouse.move(700, 880);
    const pressed = await tip.count();
    assert.deepEqual({ tabbed, escaped, left, pressed }, { tabbed: ROADMAP_VERBS.shareRoadmap, escaped: { tip: 0, focused: true }, left: 0, pressed: 0 });
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

for (const width of [1440, 390]) {
  hostTest(`Chromium: opening the head's ⋯ at ${width} tells roadmap_verb more from the head, once, and closing it tells nothing`, async () => {
    const { page, errors } = await openHost({ width, surface: 'board', shell: true, height: width < 744 ? 844 : 900 });
    try {
      await headMore(page).click();
      await page.getByRole('menu').waitFor();
      await headMore(page).click();
      await page.getByRole('menu').waitFor({ state: 'detached' });
      assert.deepEqual(await page.evaluate(() => window.events.filter(({ name, props }) => name === 'roadmap_verb' && props.verb === 'more').map(({ props }) => props)),
        [{ verb: 'more', door: 'head', view: 'board', band: width < 744 ? 'phone' : 'desktop' }]);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}

hostTest('Chromium: Share pressed from the keyboard sets its tooltip aside while its popover stands, and Escape back or Tab away and back shows it again', async () => {
  const { page, errors } = await openHost({ width: 1440, surface: 'board', shell: true });
  try {
    await page.evaluate(() => document.fonts.ready);
    const share = headControl(page, ROADMAP_VERBS.shareRoadmap);
    const tip = share.locator('..').locator(':scope > span');
    for (let press = 0; press < 30 && !await share.evaluate((button) => button === document.activeElement); press += 1) await page.keyboard.press('Tab');
    await tip.waitFor();
    await page.keyboard.press('Enter');
    const sharing = page.getByRole('dialog', { name: ROADMAP_VERBS.shareRoadmap, exact: true });
    await sharing.waitFor();
    const open = await tip.count();
    await page.keyboard.press('Escape');
    await sharing.waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === 'Share roadmap');
    await tip.waitFor();
    await page.keyboard.press('Enter');
    await sharing.waitFor();
    await page.keyboard.press('Escape');
    await sharing.waitFor({ state: 'detached' });
    await page.waitForFunction(() => document.activeElement?.getAttribute('aria-label') === 'Share roadmap');
    await page.keyboard.press('Tab');
    await page.keyboard.press('Shift+Tab');
    await tip.waitFor();
    assert.deepEqual({ open, back: await tip.textContent() }, { open: 0, back: ROADMAP_VERBS.shareRoadmap });
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

for (const [name, pathOnly] of [['a path-only address', true], ['a hash route', false]]) {
  hostTest(`Chromium: on ${name} Back closes a step and Forward reopens it, with the address and the page agreeing`, async () => {
    const { page, errors } = await openHost({ surface: 'board', pathOnly });
    try {
      const address = () => page.evaluate(() => location.pathname + location.hash);
      const route = pathOnly ? '/roadmap-host-test' : '/roadmap-host-test#/app/t_5a11000000000001';
      const step = pathOnly ? '/roadmap-host-test#?step=wind' : '/roadmap-host-test#/app/t_5a11000000000001?step=wind';
      const dialog = page.getByRole('article', { name: 'Read the wind', exact: true });
      await page.locator('.st-board-card[data-step-id="wind"]').click();
      await dialog.waitFor();
      assert.equal(await address(), step);
      await page.goBack();
      await dialog.waitFor({ state: 'detached' });
      assert.equal(await address(), route);
      await page.goForward();
      await dialog.waitFor();
      assert.equal(await address(), step);
      await page.goBack();
      await dialog.waitFor({ state: 'detached' });
      assert.equal(await address(), route);
      assert.deepEqual(errors, []);
    } finally { await page.close(); }
  });
}
