import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { after, test } from 'node:test';
import { createServer } from 'node:http';
import { createReadStream, existsSync, mkdtempSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { build } from 'vite';
import { chromium } from 'playwright';
import { AVAILABLE_LOCALES, SOURCE_LOCALE } from '../../src/platform/i18n/index.js';

// The built app as a visitor opens it, signed out with no backend behind it. A landing's first HTML is the page its code
// then draws, shown at its own address alone. For a visitor in another language every catalog a page awaits before it
// draws is one the boot preloaded, and in that language alone.
const web = fileURLToPath(new URL('../../', import.meta.url));
const LOCALE = AVAILABLE_LOCALES.find((locale) => locale !== SOURCE_LOCALE && existsSync(join(web, 'src/shell/i18n/entry', `${locale}.json`)));
const missing = LOCALE ? false : 'no language but English has its catalogs yet';
const LANDINGS = ['/', '/roadmap', '/journal', '/gym'];
const PAGES = ['/', '/roadmap', '/journal', '/gym', '/app', '/app/settings', '/app/roadmap', '/app/journal', '/app/gym'];
const types = { '.html': 'text/html', '.js': 'text/javascript', '.css': 'text/css', '.json': 'application/json', '.svg': 'image/svg+xml',
  '.png': 'image/png', '.woff2': 'font/woff2', '.webmanifest': 'application/manifest+json' };
const sentry = 'https://0123456789abcdef@sentry.test/1';
let dist, server, browser, origin;

const ready = (async () => {
  dist = mkdtempSync(join(tmpdir(), 'wm-app-boot-'));
  process.env.VITE_SENTRY_DSN = sentry;
  await build({ root: web, configFile: join(web, 'vite.config.js'), logLevel: 'error', publicDir: false, build: { outDir: dist, emptyOutDir: true } });
  delete process.env.VITE_SENTRY_DSN;
  await promisify(execFile)(process.execPath, [join(web, 'scripts/build-landing-shells.mjs'), dist]);
  server = createServer((request, response) => {
    const path = decodeURIComponent(request.url.split('?')[0]);
    if (path === '/v1/me') { response.writeHead(401, { 'Content-Type': 'application/json' }); response.end('{"error":"sign in"}'); return; }
    if (/^\/((roadmap|gym|journal)\/)?v1\//.test(path)) { response.writeHead(204); response.end(); return; }
    const served = (candidate) => !path.includes('..') && existsSync(candidate) && statSync(candidate).isFile();
    const file = [join(dist, path), join(dist, path, 'index.html'), join(web, 'public', path)].find(served) ?? (extname(path) ? null : join(dist, 'index.html'));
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
  const pages = await Promise.all(PAGES.map(async (path) => {
    const { fetched, preloaded } = await visit(path, LOCALE);
    return { path, unpreloaded: fetched.filter((url) => !preloaded.includes(url)), otherLanguages: fetched.filter((url) => !url.includes(`-${LOCALE}-`)), awaited: fetched.length > 0 };
  }));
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

// The page the code drew, never the first HTML it arrived with.
const DRAWN = '.landing:not([data-first-html] *)';

// Every word, control, mark and frame of the page as it stands: its place, its size and its ink.
const layout = (page) => page.evaluate(async () => {
  await document.fonts.ready;
  return [...document.querySelectorAll('.landing :is(h1, h2, h3, p, li, a, button, img, figure, dt, dd)')]
    .filter((element) => !element.closest('.front-picture-stage') && element.checkVisibility())
    .map((element) => {
      const { x, y, width, height } = element.getBoundingClientRect();
      return `${element.tagName} ${element.textContent.slice(0, 40)} ${[x, y, width, height].map((side) => side.toFixed(1))} ${getComputedStyle(element).color}`;
    });
});

// A page whose code waits until `release`, so what it shows until then is its first HTML alone, arrived whole.
async function heldPage(path, options = {}) {
  const context = await browser.newContext({ locale: 'en-US', serviceWorkers: 'block', reducedMotion: 'reduce', ...options });
  let release;
  const held = new Promise((resolve) => { release = resolve; });
  await context.route((url) => url.pathname.endsWith('.js'), async (route) => {
    await held;
    return route.continue();
  });
  const page = await context.newPage();
  await page.goto(`${origin}${path}`, { waitUntil: 'commit' });
  await page.locator('#root > [data-first-html]').waitFor({ state: 'attached' });
  await page.waitForFunction(() => document.readyState !== 'loading');
  return { context, page, release };
}

for (const colorScheme of ['light', 'dark']) {
  test(`${colorScheme}: nothing on a landing moves, resizes or changes colour when its code draws over the first HTML`, { timeout: 120_000 }, async () => {
    await ready;
    const visits = LANDINGS.flatMap((path) => [390, 1024, 1440].map((width) => ({ path, width })));
    const moved = await Promise.all(visits.map(async ({ path, width }) => {
      const { context, page, release } = await heldPage(path, { colorScheme, viewport: { width, height: 900 } });
      const first = await layout(page);
      release();
      await page.locator(DRAWN).waitFor({ timeout: 60_000 });
      const drawn = await layout(page);
      await context.close();
      return { path, width, blank: first.length === 0, changes: drawn.filter((element, index) => element !== first[index]), count: drawn.length - first.length };
    }));
    assert.deepEqual(moved, visits.map((visit) => ({ ...visit, blank: false, changes: [], count: 0 })));
  });
}

test('an address that draws another screen never shows a landing while its code loads', { timeout: 120_000 }, async () => {
  await ready;
  const shown = async (path) => {
    const { context, page } = await heldPage(path);
    const words = (await page.locator('body').innerText()).trim().split('\n')[0];
    await context.close();
    return [path, words];
  };
  assert.deepEqual(await Promise.all(['/app', '/app/gym', '/t/t_abc', '/#/gym', '/#/auth/verify', '/gym#/journal', '/gym#where'].map(shown)), [
    ['/app', ''], ['/app/gym', ''], ['/t/t_abc', ''], ['/#/gym', ''], ['/#/auth/verify', ''], ['/gym#/journal', ''], ['/gym#where', 'Skip to content'],
  ]);
});

test('without JavaScript a landing is its whole page', { timeout: 120_000 }, async () => {
  await ready;
  const context = await browser.newContext({ javaScriptEnabled: false });
  const page = await context.newPage();
  const headings = [];
  for (const path of LANDINGS) {
    await page.goto(`${origin}${path}`);
    headings.push(await page.locator('h1').innerText());
  }
  await context.close();
  assert.deepEqual(headings.map((heading) => heading.replace(/\s+/g, ' ')), [
    'Windmill is where a person keeps growing in body, skill and mind.',
    'A skill tree for real-life goals',
    'A daily journal you can search by meaning',
    'A workout log that remembers what you lifted',
  ]);
});

test('a landing whose code cannot load keeps its first HTML and reports it once', { timeout: 120_000 }, async () => {
  await ready;
  const context = await browser.newContext({ locale: 'en-US', serviceWorkers: 'block' });
  const reports = [];
  await context.route('https://sentry.test/**', (route) => {
    reports.push(JSON.parse(route.request().postData().split('\n')[2]).exception.values[0].value);
    return route.fulfill({ status: 200, body: '{}' });
  });
  await context.route((url) => url.pathname.startsWith('/assets/ProductLanding-'), (route) => route.abort());

  const page = await context.newPage();
  const reported = page.waitForRequest('https://sentry.test/**', { timeout: 60_000 });
  await page.goto(`${origin}/gym`);
  await reported;
  await page.waitForTimeout(500);
  const kept = { heading: await page.locator('[data-first-html="/gym"] h1').innerText(), drawn: await page.locator(DRAWN).count() };
  await context.close();

  assert.deepEqual([kept, reports], [{ heading: 'A workout log that remembers\nwhat you lifted', drawn: 0 }, ['landing-gym']]);
});
