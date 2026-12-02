import test, { after } from 'node:test';
import assert from 'node:assert/strict';
import { once } from 'node:events';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { createServer } from 'vite';
import { withBrowserErrors } from '../browserFixture.js';
import { catalogImports } from '../../../../scripts/catalogs.js';

// The P.10 specimen in Chromium, in the step page's 36rem column at the description's 17/28, in the Day theme. Reading a
// source that holds `THROW` throws, as a reader that broke would: the text then shows as written and the failure reports.
const root = fileURLToPath(new URL('../../../../', import.meta.url));
const SPECIMEN = [
  'Plan a short passage.\nFix your position on it.', '# Tides', '## What to look for', '### Lights',
  '**Depths** in metres, *drying heights* underlined, ~~fathoms~~ gone.', 'Written as `Fl(2) 10s`.',
  '```\nFl(2) 10s   two flashes every 10 s\nQ(6)+LFl  south cardinal mark\n```', '- Hazards\n  - Rocks\n  - Wrecks\n- Lights',
  '3. Take three bearings\n4. Plot each line\n5. Mark the fix', '- [x] Check the chart’s date\n- [ ] Apply the latest corrections',
  '> Charts are only as good as their last correction.', 'Above\n\n---\n\nBelow',
  '[Chart symbols primer](https://example.org/chart-symbols)\nhttps://example.org/tides\n[Work out the tides](?step=tides)',
  '<b>bold</b>\n![chart](https://example.org/c.png)\n| Light | Period |',
].join('\n\n');
// Text that turns direction inside a strong and inside a link's words, before words that must still read in order.
const BIDI = 'See **x\u202E** then pay the fee here.\n\n[\u202Eelgoog.com](https://example.org/a) then pay the fee here.';
const entry = `
import React from 'react';
import { createRoot } from 'react-dom/client';
import { Markdown, useMarkdownText } from '/src/products/roadmap/markdown/Markdown.jsx';
import '/src/styles/global.css';
document.documentElement.dataset.theme = 'light';
document.documentElement.dataset.brand = 'roadmap';
Object.assign(window, { opened: [], issues: [] });
const e = React.createElement;
const step = { canOpen: (id) => id === 'tides', open: (id) => window.opened.push(id) };
const Plain = ({ source }) => e('span', null, useMarkdownText(source));
const column = { style: { maxWidth: '36rem', margin: '0 auto', font: '400 17px/28px var(--font-text)', color: 'var(--text-primary)' } };
createRoot(document.getElementById('root')).render(e(React.Fragment, null,
  e('main', { ...column, id: 'specimen' }, e(Markdown, { source: ${JSON.stringify(SPECIMEN)}, step })),
  e('main', { ...column, id: 'broken' }, e(Markdown, { source: 'Plan **the passage**\\nTHROW <b>here</b>' })),
  e('main', { ...column, id: 'plain' }, e(Plain, { source: 'Plan **the passage**\\nTHROW  <b>here</b>' })),
  e('main', { ...column, id: 'bidi' }, e(Markdown, { source: ${JSON.stringify(BIDI)} }))));
window.entryReady = true;
`;
const throwing = `
import * as reader from '/src/products/roadmap/markdown/markdown.js';
export const { STEP_LINK, opensApart } = reader;
export function parseMarkdown(source) {
  if (source.includes('THROW')) throw new Error('the words ' + source);
  return reader.parseMarkdown(source);
}
export function markdownText(source) {
  if (source.includes('THROW')) throw new Error('the words ' + source);
  return reader.markdownText(source);
}
`;
let server, browser, origin;
const ready = (async () => {
  server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-markdown-test`, logLevel: 'silent',
    plugins: [catalogImports(), { name: 'markdown-test', enforce: 'pre',
      resolveId(id, importer) {
        if (id === '/markdown-entry.js') return '\0markdown-entry';
        if (id === './markdown.js' && importer?.endsWith('/markdown/Markdown.jsx')) return '\0markdown-throwing';
        if (id.endsWith('/telemetry/sentry.js')) return '\0markdown-issues';
      },
      load(id) {
        if (id === '\0markdown-entry') return entry;
        if (id === '\0markdown-throwing') return throwing;
        if (id === '\0markdown-issues') return 'export function captureError(...given) { window.issues.push(given.map(String)); }';
      },
      configureServer(vite) {
        vite.middlewares.use('/markdown-test', (_request, response) => {
          response.setHeader('Content-Type', 'text/html');
          response.end('<!doctype html><div id="root"></div><script type="module" src="/markdown-entry.js"></script>');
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

test('Chromium: the specimen draws every element of the subset at its type role, its links open apart or in the room, and raw HTML, images, tables and task boxes stay words', async (t) => {
  await ready;
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  page.setDefaultTimeout(30000);
  t.after(() => page.close());
  await withBrowserErrors(page, async () => {
    await page.goto(`${origin}/markdown-test`);
    await page.waitForFunction(() => window.entryReady && document.querySelector('#specimen .md'));
    await page.evaluate(async () => { await document.fonts.ready; });
    const drawn = await page.locator('#specimen .md').evaluate((md) => {
      const style = (selector, ...names) => {
        const computed = getComputedStyle(md.querySelector(selector));
        return Object.fromEntries(names.map((name) => [name, computed[name]]));
      };
      return {
        blocks: [...md.children].map((child) => child.tagName.toLowerCase()),
        lists: [...md.querySelectorAll(':scope > ul, :scope > ol')].map((list) => [list.tagName.toLowerCase(), list.getAttribute('start'),
          [...list.children].map((item) => item.firstChild.textContent)]),
        nested: [...md.querySelectorAll('li > ul > li')].map((item) => item.textContent),
        links: [...md.querySelectorAll('a')].map((link) => [link.textContent, link.getAttribute('href'), link.target, link.rel]),
        buttons: [...md.querySelectorAll('button')].map((button) => [button.textContent, button.type]),
        words: md.lastElementChild.innerText,
        elements: [...md.querySelectorAll('*')].map((element) => element.tagName.toLowerCase()).filter((tag) => !['p', 'h3', 'h4', 'strong', 'em', 'del', 'code', 'pre', 'ul', 'ol', 'li', 'blockquote', 'hr', 'a', 'button', 'br'].includes(tag)),
        paragraph: style('p', 'fontSize', 'lineHeight', 'marginBottom'),
        heading: style('h3', 'fontSize', 'lineHeight', 'fontWeight', 'marginBottom'),
        minor: style('h4', 'fontSize', 'fontWeight'),
        strong: style('strong', 'fontWeight'),
        em: style('em', 'fontStyle'),
        strike: style('del', 'textDecorationLine'),
        inlineCode: style('p > code', 'fontSize', 'borderTopLeftRadius'),
        block: style('pre', 'borderTopLeftRadius', 'overflowX', 'paddingTop', 'paddingLeft'),
        blockCode: style('pre code', 'fontSize', 'lineHeight', 'whiteSpace'),
        list: style('ul', 'paddingLeft'),
        item: style('li + li', 'marginTop'),
        nestedList: style('li > ul', 'marginTop', 'marginBottom'),
        quote: style('blockquote', 'borderLeftWidth', 'borderLeftStyle', 'paddingLeft'),
        rule: style('hr', 'borderTopWidth', 'borderTopStyle'),
        link: style('a', 'textDecorationLine'),
        monospace: getComputedStyle(md.querySelector('code')).fontFamily.includes('monospace'),
        quoteInk: (() => {
          const probe = md.appendChild(document.createElement('span'));
          probe.style.color = 'var(--text-secondary)';
          const secondary = getComputedStyle(probe).color;
          probe.remove();
          return getComputedStyle(md.querySelector('blockquote')).color === secondary && secondary !== getComputedStyle(md).color;
        })(),
      };
    });
    assert.deepEqual(drawn, {
      blocks: ['p', 'h3', 'h3', 'h4', 'p', 'p', 'pre', 'ul', 'ol', 'ul', 'blockquote', 'p', 'hr', 'p', 'p', 'p'],
      lists: [['ul', null, ['Hazards', 'Lights']], ['ol', '3', ['Take three bearings', 'Plot each line', 'Mark the fix']],
        ['ul', null, ['[x] Check the chart’s date', '[ ] Apply the latest corrections']]],
      nested: ['Rocks', 'Wrecks'],
      links: [['Chart symbols primer', 'https://example.org/chart-symbols', '_blank', 'noopener noreferrer'],
        ['example.org/tides', 'https://example.org/tides', '_blank', 'noopener noreferrer']],
      buttons: [['Work out the tides', 'button']],
      words: '<b>bold</b>\n![chart](https://example.org/c.png)\n| Light | Period |',
      elements: [],
      paragraph: { fontSize: '17px', lineHeight: '28px', marginBottom: '13.94px' },
      heading: { fontSize: '19.992px', lineHeight: '27.9888px', fontWeight: '500', marginBottom: '7.9968px' },
      minor: { fontSize: '17px', fontWeight: '500' },
      strong: { fontWeight: '500' },
      em: { fontStyle: 'italic' },
      strike: { textDecorationLine: 'line-through' },
      inlineCode: { fontSize: '14.875px', borderTopLeftRadius: '6px' },
      block: { borderTopLeftRadius: '12px', overflowX: 'auto', paddingTop: '12.07px', paddingLeft: '15.98px' },
      blockCode: { fontSize: '14.008px', lineHeight: '22.0066px', whiteSpace: 'pre' },
      list: { paddingLeft: '28.05px' },
      item: { marginTop: '5.95px' },
      nestedList: { marginTop: '5.95px', marginBottom: '0px' },
      quote: { borderLeftWidth: '2px', borderLeftStyle: 'solid', paddingLeft: '13.94px' },
      rule: { borderTopWidth: '1px', borderTopStyle: 'solid' },
      link: { textDecorationLine: 'underline' },
      monospace: true,
      quoteInk: true,
    });
    await page.getByRole('button', { name: 'Work out the tides' }).click();
    assert.deepEqual(await page.evaluate(() => window.opened), ['tides']);
  });
});

test('Chromium: a text whose reading throws shows as written, line by line or as one line of words, and each reports roadmap-markdown-parse without its words', async (t) => {
  await ready;
  const page = await browser.newPage();
  page.setDefaultTimeout(30000);
  t.after(() => page.close());
  await withBrowserErrors(page, async () => {
    await page.goto(`${origin}/markdown-test`);
    await page.waitForFunction(() => window.issues.length > 1);
    const shown = await page.locator('#broken .md').evaluate((md) => md.innerHTML);
    const plain = await page.locator('#plain span').evaluate((span) => span.innerHTML);
    const issues = await page.evaluate(() => window.issues);
    assert.deepEqual({ shown, plain, issues: issues.map(([product, operation]) => [product, operation]) }, {
      shown: '<p>Plan **the passage**<br>THROW &lt;b&gt;here&lt;/b&gt;</p>', plain: 'Plan **the passage** THROW &lt;b&gt;here&lt;/b&gt;',
      issues: [['roadmap', 'roadmap-markdown-parse'], ['roadmap', 'roadmap-markdown-parse']],
    });
    assert.equal(issues.flat().some((given) => /THROW|passage|the words/.test(given)), false);
  });
});

test('Chromium: a character that turns direction inside a strong or a link turns nothing after it, and a link\'s words lose it', async (t) => {
  await ready;
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  page.setDefaultTimeout(30000);
  t.after(() => page.close());
  await withBrowserErrors(page, async () => {
    await page.goto(`${origin}/markdown-test`);
    await page.waitForFunction(() => window.entryReady && document.querySelector('#bidi .md'));
    const read = await page.locator('#bidi .md').evaluate((md) => [...md.querySelectorAll('p')].map((paragraph) => {
      const after = [...paragraph.childNodes].find((node) => node.nodeType === Node.TEXT_NODE && node.textContent.includes('then pay'));
      const leftOf = (at) => {
        const range = document.createRange();
        range.setStart(after, at);
        range.setEnd(after, at + 1);
        return range.getBoundingClientRect().left;
      };
      const words = after.textContent;
      return { element: paragraph.firstElementChild?.textContent ?? null, inOrder: leftOf(words.indexOf('then')) < leftOf(words.length - 1) };
    }));
    assert.deepEqual(read, [{ element: 'x\u202E', inOrder: true }, { element: 'elgoog.com', inOrder: true }]);
  });
});
