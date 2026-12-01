import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { createServer } from 'node:http';
import { createReadStream, existsSync, mkdtempSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { build } from 'vite';
import { chromium } from 'playwright';
import { AVAILABLE_LOCALES, SOURCE_LOCALE } from '../../src/platform/i18n/index.js';

// The built app as a visitor in another language opens it, signed out with no backend behind it: every catalog a page
// awaits before it draws is one the boot preloaded, and in that language alone. It waits for a language other than
// English to have its catalogs.
const web = fileURLToPath(new URL('../../', import.meta.url));
const LOCALE = AVAILABLE_LOCALES.find((locale) => locale !== SOURCE_LOCALE && existsSync(join(web, 'src/shell/i18n/entry', `${locale}.json`)));
const missing = LOCALE ? false : 'no language but English has its catalogs yet';
const PAGES = ['/', '/roadmap', '/journal', '/gym', '/app', '/app/settings', '/app/roadmap', '/app/journal', '/app/gym'];
const types = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json', '.svg': 'image/svg+xml',
  '.png': 'image/png', '.woff2': 'font/woff2', '.webmanifest': 'application/manifest+json' };
const sentry = 'https://0123456789abcdef@sentry.test/1';
let dist, server, browser, origin;

const ready = missing ? Promise.resolve() : (async () => {
  dist = mkdtempSync(join(tmpdir(), 'wm-app-boot-'));
  process.env.VITE_SENTRY_DSN = sentry;
  await build({ root: web, configFile: join(web, 'vite.config.js'), logLevel: 'error', publicDir: false, build: { outDir: dist, emptyOutDir: true } });
  delete process.env.VITE_SENTRY_DSN;
  server = createServer((request, response) => {
    const path = decodeURIComponent(request.url.split('?')[0]);
    if (path === '/v1/me') { response.writeHead(401, { 'Content-Type': 'application/json' }); response.end('{"error":"sign in"}'); return; }
    if (path.startsWith('/v1/')) { response.writeHead(204); response.end(); return; }
    const served = (candidate) => !path.includes('..') && existsSync(candidate) && statSync(candidate).isFile();
    const file = [join(dist, path), join(web, 'public', path)].find(served) ?? (extname(path) ? null : join(dist, 'index.html'));
    if (!file) { response.writeHead(404); response.end(); return; }
    response.writeHead(200, { 'Content-Type': types[extname(file)] ?? 'application/octet-stream', 'Cache-Control': 'no-store' });
    createReadStream(file).pipe(response);
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  origin = `http://127.0.0.1:${server.address().port}`;
  browser = await chromium.launch({ headless: true });
})();
after(async () => {
  await ready.catch(() => {});
  await browser?.close();
  server?.closeAllConnections();
  await new Promise((resolve) => (server ? server.close(resolve) : resolve()));
  if (dist) rmSync(dist, { recursive: true, force: true });
});

// The catalog chunks a page fetched before it drew in `locale`, and those the boot preloaded for it.
async function visit(path, locale, { delay = null } = {}) {
  const context = await browser.newContext({ locale, serviceWorkers: 'block' });
  const page = await context.newPage();
  const fetched = [];
  const reports = [];
  page.on('request', (request) => {
    const { pathname } = new URL(request.url());
    if (pathname.startsWith('/assets/i18n-')) fetched.push(pathname);
  });
  await context.route('https://sentry.test/**', (route) => {
    reports.push(JSON.parse(route.request().postData().split('\n')[2]));
    return route.fulfill({ status: 200, body: '{}' });
  });
  if (delay) await context.route((url) => url.pathname.startsWith(delay.chunk), async (route) => {
    await new Promise((resolve) => setTimeout(resolve, delay.ms));
    return route.continue();
  });
  await page.goto(`${origin}${path}`);
  await page.waitForFunction((language) => document.documentElement.lang === language
    && !document.documentElement.hasAttribute('data-wm-awaits-language') && document.body.innerText.trim().length > 0, locale, { timeout: 60_000 });
  const before = [...fetched];
  const preloaded = await page.evaluate(() => [...document.querySelectorAll('link[rel="modulepreload"]')]
    .map((link) => new URL(link.href).pathname).filter((pathname) => pathname.startsWith('/assets/i18n-')));
  await page.waitForTimeout(500);
  await context.close();
  return { fetched: before, preloaded, reports };
}

test('every catalog a page awaits before it draws in the visitor\'s language is one the boot preloaded, in that language alone', { skip: missing, timeout: 600_000 }, async () => {
  await ready;
  const pages = [];
  for (const path of PAGES) {
    const { fetched, preloaded } = await visit(path, LOCALE);
    pages.push({ path, unpreloaded: fetched.filter((url) => !preloaded.includes(url)), otherLanguages: fetched.filter((url) => !url.includes(`-${LOCALE}-`)), awaited: fetched.length > 0 });
  }
  assert.deepEqual(pages, PAGES.map((path) => ({ path, unpreloaded: [], otherLanguages: [], awaited: true })));
  const english = await visit('/gym', SOURCE_LOCALE);
  assert.deepEqual([english.fetched, english.preloaded], [[], []], 'an English visitor fetches no other language');
});

test('a landing that draws in the visitor\'s language only past the boot\'s wait reports that once, with the language and the landing', { skip: missing, timeout: 600_000 }, async () => {
  await ready;
  const late = await visit('/gym', LOCALE, { delay: { chunk: `/assets/i18n-entry-${LOCALE}-`, ms: 3500 } });
  const prompt = await visit('/gym', LOCALE);
  const told = ({ reports }) => reports.map(({ tags, request, exception }) => ({ tags, url: request.url, value: exception.values[0].value }));
  assert.deepEqual([told(late), told(prompt)], [
    [{ tags: { locale: LOCALE, page: 'gym', kind: 'i18n' }, url: '/gym', value: 'i18n-landing-reveal-timeout' }],
    [],
  ]);
});
