// The ask before an AI feature in Chromium, at 1440 and 390 (docs/design/web/ai-consent.md, Figma 9W).

import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { createServer } from 'node:http';
import { build } from 'vite';
import { chromium } from 'playwright';
import { BUILD_TARGET, catalogImports } from '../../../scripts/catalogs.js';

const root = fileURLToPath(new URL('../../../', import.meta.url));
const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import { AiServices } from '/src/platform/ai-services/aiServices.js';
import { AiServiceAskHost } from '/src/shell/ai-services/AiServiceAskHost.jsx';
import '/src/styles/global.css';
Object.assign(window, { events: [], answers: [] });
const store = new AiServices({ door: { read: async () => { throw new Error('signed out, no account is read'); } }, events: null,
  track: (name, props) => window.events.push(name + ' ' + JSON.stringify(props)), report: (operation) => window.events.push('reported ' + operation) });
store.signedInAs(null);
// A use asks; what it hears lands in window.answers.
window.ask = (use) => { store.ask(use).then((on) => window.answers.push(on)); };
window.kept = () => JSON.parse(localStorage.getItem('windmill:ai-services')).answers;
createRoot(document.getElementById('root')).render(React.createElement(React.Fragment, null,
  React.createElement('main', null, React.createElement('textarea', { 'aria-label': 'Ask Coach' })),
  React.createElement(AiServiceAskHost, { aiServices: store })));
`;

let server, browser, origin;
const ready = (async () => {
  const { output } = await build({ configFile: false, root, logLevel: 'silent', mode: 'development',
    plugins: [catalogImports(), { name: 'ai-service-ask-fixture', enforce: 'pre', resolveId(id) {
      if (id === '/ai-service-ask.js') return '\0entry';
    }, load(id) {
      if (id === '\0entry') return entry;
    } }], build: { target: BUILD_TARGET, write: false, minify: false, cssCodeSplit: false, modulePreload: false,
      rollupOptions: { input: '/ai-service-ask.js', output: { entryFileNames: 'entry.js' } } } });
  const files = new Map(output.map((file) => ['/' + file.fileName, file.type === 'chunk' ? file.code : file.source]));
  const css = [...files.keys()].find((name) => name.endsWith('.css'));
  server = createServer((request, response) => {
    const path = new URL(request.url, 'http://localhost').pathname;
    const file = files.get(path);
    if (file === undefined && path !== '/') {
      response.writeHead(404);
      response.end();
      return;
    }
    response.setHeader('Content-Type', path.endsWith('.js') ? 'text/javascript' : path.endsWith('.css') ? 'text/css'
      : path.endsWith('.woff2') ? 'font/woff2' : 'text/html');
    response.end(file ?? `<!doctype html><meta name="viewport" content="width=device-width"><link rel="stylesheet" href="${css}"><div id="root"></div><script type="module" src="/entry.js"></script>`);
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  origin = `http://127.0.0.1:${server.address().port}`;
  browser = await chromium.launch({ headless: true });
})();
ready.catch(() => {});
after(async () => { try { await ready; } finally { await browser?.close(); server?.close(); } });

// A page at `width`, its field focused, every page error and failed load kept.
async function opened(t, width) {
  await ready;
  const page = await browser.newPage({ viewport: { width, height: width >= 640 ? 900 : 844 }, reducedMotion: 'reduce' });
  t.after(() => page.close());
  page.failures = [];
  page.on('pageerror', (error) => page.failures.push(error.message));
  page.on('console', (message) => { if (message.type() === 'error') page.failures.push(message.text()); });
  await page.goto(origin);
  await page.getByRole('textbox', { name: 'Ask Coach' }).focus();
  return page;
}

const focused = (page) => page.evaluate(() => document.activeElement.getAttribute('aria-label') ?? document.activeElement.innerText);
const box = async (locator) => {
  const { x, y, width, height } = await locator.boundingBox();
  return { x: Math.round(x), y: Math.round(y), width: Math.round(width), height: Math.round(height) };
};
const told = (page) => page.evaluate(() => ({ answers: window.answers, events: window.events }));
// The ask taken down: its dialog closed, its answer heard and the host drawing it no more.
const answered = (page) => page.locator('dialog').waitFor({ state: 'detached' });

test('at 1440 the ask stands centred and 440 wide, the focus on its title, Tab reaching the policy, Not now and Turn on; Escape puts it off and gives the field the focus back', async (t) => {
  const page = await opened(t, 1440);
  await page.evaluate(() => window.ask('send-to-coach'));
  const dialog = page.getByRole('dialog', { name: 'Turn on Coach?' });
  await dialog.waitFor();

  const frame = await box(dialog);
  const notNow = await box(dialog.getByRole('button', { name: 'Not now' }));
  const turnOn = await box(dialog.getByRole('button', { name: 'Turn on' }));
  const drawn = {
    frame: { x: frame.x, width: frame.width, centred: frame.y * 2 + frame.height === 900 },
    row: notNow.y === turnOn.y && notNow.x < turnOn.x && notNow.width === turnOn.width,
    described: await dialog.evaluate((node) => document.getElementById(node.getAttribute('aria-describedby')).innerText),
    feature: await dialog.getByRole('listitem').innerText(),
    privacy: await dialog.getByRole('link', { name: 'Privacy policy' }).evaluate((link) => [link.getAttribute('href'), link.target]),
  };
  const tabs = [await focused(page)];
  for (let tab = 0; tab < 3; tab += 1) {
    await page.keyboard.press('Tab');
    tabs.push(await focused(page));
  }

  await page.keyboard.press('Escape');
  await answered(page);
  assert.deepEqual({ drawn, tabs, after: await focused(page), told: await told(page), failures: page.failures }, {
    drawn: {
      frame: { x: 500, width: 440, centred: true },
      row: true,
      described: 'It works with an AI service we use. Everything else works without it.',
      feature: 'Coach\nChats and photos, with the roadmap, log or notes they’re about',
      privacy: ['/privacy.html#processors', '_blank'],
    },
    tabs: ['Turn on Coach?', 'Privacy policy', 'Not now', 'Turn on'],
    after: 'Ask Coach',
    told: { answers: [false], events: ['ai_consent_shown {"feature":"coach"}', 'ai_consent_answered {"feature":"coach","answer":"dismissed"}'] },
    failures: [],
  });
});

test('below 640 the ask is a bottom sheet the width of the screen, Turn on over Not now; a drag out of it stands, a tap on the backdrop puts it off, and Turn on turns Talk on', async (t) => {
  const page = await opened(t, 390);
  await page.evaluate(() => window.ask('press-talk'));
  const dialog = page.getByRole('dialog', { name: 'Turn on Talk?' });
  await dialog.waitFor();
  const sheet = await box(dialog);
  const stacked = (await box(dialog.getByRole('button', { name: 'Turn on' }))).y < (await box(dialog.getByRole('button', { name: 'Not now' }))).y;
  const order = await dialog.getByRole('button').allInnerTexts();

  await page.mouse.move(195, sheet.y + 24);
  await page.mouse.down();
  await page.mouse.move(195, 40, { steps: 4 });
  await page.mouse.up();
  const draggedOut = await dialog.isVisible();

  await page.mouse.click(195, 40);
  await answered(page);
  await page.evaluate(() => window.ask('press-talk'));
  await dialog.getByRole('button', { name: 'Turn on' }).click();
  await answered(page);
  assert.deepEqual({ sheet: { x: sheet.x, width: sheet.width, bottom: sheet.y + sheet.height }, stacked, order, draggedOut,
    talk: await page.evaluate(() => window.kept().talk.answer), told: await told(page), failures: page.failures }, {
    sheet: { x: 0, width: 390, bottom: 844 }, stacked: true, order: ['Not now', 'Turn on'], draggedOut: true, talk: 'on',
    told: { answers: [false, true], events: ['ai_consent_shown {"feature":"talk"}', 'ai_consent_answered {"feature":"talk","answer":"dismissed"}',
      'ai_consent_shown {"feature":"talk"}', 'ai_consent_answered {"feature":"talk","answer":"turn_on"}', 'ai_consent_changed {"feature":"talk","to":"on","where":"ask"}'] },
    failures: [],
  });
});

test('the journal\'s ask blocks: Escape and the backdrop leave it standing over an inert page, and Leave off leaves echoes off for good', async (t) => {
  const page = await opened(t, 1440);
  await page.evaluate(() => window.ask('open-journal'));
  const dialog = page.getByRole('dialog', { name: 'Turn on echoes?' });
  await dialog.waitFor();
  await page.keyboard.press('Escape');
  await page.mouse.click(40, 40);
  const standing = { open: await dialog.isVisible(), buttons: await dialog.getByRole('button').allInnerTexts(),
    ...await page.evaluate(() => {
      const field = document.querySelector('textarea');
      field.focus();
      return { fieldTakesFocus: document.activeElement === field, backdrop: document.elementFromPoint(40, 40).tagName };
    }) };

  await dialog.getByRole('button', { name: 'Leave off' }).click();
  await answered(page);
  await page.evaluate(() => window.ask('open-journal'));
  assert.deepEqual({ standing, echoes: (await page.evaluate(() => window.kept().echoes)).answer, asking: await page.locator('dialog').count(),
    told: await told(page), failures: page.failures }, {
    standing: { open: true, buttons: ['Leave off', 'Turn on'], fieldTakesFocus: false, backdrop: 'DIALOG' }, echoes: 'off', asking: 0,
    told: { answers: [false, true], events: ['ai_consent_shown {"feature":"echoes"}', 'ai_consent_answered {"feature":"echoes","answer":"leave_off"}',
      'ai_consent_changed {"feature":"echoes","to":"off","where":"ask"}'] },
    failures: [],
  });
});
