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
import '/src/products/gym/gymTokens.css';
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

test('Chromium: the danger Button changes its red under the pointer and keeps its label at 4.5:1 or more, at rest, hovered and pressed, in light and dark, in Gym too', async (t) => {
  await ready;
  const page = await browser.newPage({ reducedMotion: 'reduce' });
  t.after(() => page.close());
  await withBrowserErrors(page, async () => {
    await page.goto(`${origin}/button-test`);
    const danger = page.locator('[data-context="page"] > button:nth-of-type(8)');
    await danger.waitFor();
    // The fill the Button draws once its change has landed, and its label's contrast on it.
    const fill = () => danger.evaluate(async (button) => {
      await Promise.all(button.getAnimations().map((animation) => animation.finished));
      const style = getComputedStyle(button);
      const luminance = (colour) => colour.match(/[\d.]+/g).slice(0, 3).map((channel) => channel / 255)
        .map((channel) => (channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4))
        .reduce((sum, channel, index) => sum + channel * [0.2126, 0.7152, 0.0722][index], 0);
      const [light, dark] = [luminance(style.color), luminance(style.backgroundColor)].sort((a, b) => b - a);
      return `${style.backgroundColor} ${((light + 0.05) / (dark + 0.05)).toFixed(2)}`;
    });
    const drawn = async (theme, brand) => {
      await page.mouse.move(0, 0);
      await page.evaluate(({ theme, brand }) => {
        Object.assign(document.documentElement.dataset, { theme, brand });
        document.getElementById('root').classList.toggle('gym-skin', brand === 'gym');
      }, { theme, brand });
      const rest = await fill();
      await danger.hover();
      const hovered = await fill();
      await page.mouse.down();
      const pressed = await fill();
      await page.mouse.up();
      return { rest, hovered, pressed };
    };

    assert.deepEqual({
      light: await drawn('light', 'roadmap'),
      dark: await drawn('dark', 'roadmap'),
      'Gym light': await drawn('light', 'gym'),
      'Gym dark': await drawn('dark', 'gym'),
    }, {
      light: { rest: 'rgb(168, 78, 53) 5.52', hovered: 'rgb(138, 58, 38) 7.74', pressed: 'rgb(138, 58, 38) 7.74' },
      dark: { rest: 'rgb(191, 106, 80) 4.69', hovered: 'rgb(228, 182, 168) 10.05', pressed: 'rgb(228, 182, 168) 10.05' },
      'Gym light': { rest: 'rgb(168, 78, 53) 5.52', hovered: 'rgb(138, 58, 38) 7.74', pressed: 'rgb(138, 58, 38) 7.74' },
      'Gym dark': { rest: 'rgb(208, 130, 104) 6.15', hovered: 'rgb(228, 182, 168) 10.05', pressed: 'rgb(228, 182, 168) 10.05' },
    });
  });
});
