import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { withBrowserErrors } from '../products/roadmap/browserFixture.js';

const root = fileURLToPath(new URL('../../', import.meta.url));
// Every size of every variant, a link among them, set in the page's own type, in a 13/18 caption such as Close account's
// confirm label and in loose 1.6 copy such as a landing's, so a size that took its line from where it sits would show.
const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import { Button } from '/src/design-system/core/Button.jsx';
import '/src/styles/global.css';
const e = React.createElement;
const buttons = ['sm', 'md', 'lg'].flatMap((size) => [
  ...['primary', 'secondary', 'ghost', 'danger'].map((variant) => e(Button, { key: variant + size, variant, size }, 'Save changes')),
  e(Button, { key: 'link' + size, size, href: '#' }, 'Open the plan'),
]);
const contexts = [
  ['page', {}],
  ['caption', { fontSize: 13, lineHeight: '18px' }],
  ['loose copy', { fontSize: 18, lineHeight: 1.6 }],
];
createRoot(document.getElementById('root')).render(e('div', null, contexts.map(([name, style]) =>
  e('div', { key: name, 'data-context': name, style: { ...style, display: 'flex', flexWrap: 'wrap', alignItems: 'flex-start', gap: 8, padding: 8 } }, buttons))));
`;
let server, browser, origin;
const ready = (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-button-test`,
    plugins: [{ name: 'button-test', enforce: 'pre',
      resolveId(id) {
        if (id === '/button-entry.js') return '\0button-entry';
      },
      load(id) {
        if (id === '\0button-entry') return entry;
      },
      configureServer(vite) {
        vite.middlewares.use('/button-test', (_request, response) => {
          response.setHeader('Content-Type', 'text/html');
          response.end('<!doctype html><meta name="viewport" content="width=device-width"><div id="root"></div><script type="module" src="/button-entry.js"></script>');
        });
      },
    }], optimizeDeps: { include: ['react', 'react-dom/client'] }, server: { host: '127.0.0.1', port: 0 } });
  const listening = once(server.httpServer, 'listening');
  server.httpServer.listen(0, '127.0.0.1');
  await listening;
  origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  browser = await chromium.launch({ headless: true });
})();
ready.catch(() => {});
after(async () => { await browser?.close(); await server?.close(); });

test('Chromium: each Button size measures what the library draws, 36, 46 and 55 px, whatever type it sits in, at 1440 and 390 in light and dark', async (t) => {
  await ready;
  const page = await browser.newPage({ reducedMotion: 'reduce' });
  t.after(() => page.close());
  await withBrowserErrors(page, async () => {
    await page.goto(`${origin}/button-test`);
    await page.locator('[data-context] a').first().waitFor();
    const drawn = async (width, theme) => {
      await page.setViewportSize({ width, height: 900 });
      await page.evaluate((theme) => { document.documentElement.dataset.theme = theme; }, theme);
      return page.evaluate(() => Object.fromEntries([...document.querySelectorAll('[data-context]')].map((context) => [
        context.dataset.context,
        [...new Set([...context.children].map((button) => `${getComputedStyle(button).fontSize} ${button.getBoundingClientRect().height}`))],
      ])));
    };

    const heights = { page: ['14px 36', '16px 46', '18px 55'], caption: ['14px 36', '16px 46', '18px 55'], 'loose copy': ['14px 36', '16px 46', '18px 55'] };
    assert.deepEqual({
      '1440 light': await drawn(1440, 'light'),
      '1440 dark': await drawn(1440, 'dark'),
      '390 light': await drawn(390, 'light'),
      '390 dark': await drawn(390, 'dark'),
    }, { '1440 light': heights, '1440 dark': heights, '390 light': heights, '390 dark': heights });
  });
});
