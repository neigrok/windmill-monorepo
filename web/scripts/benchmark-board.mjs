// Measures the Board in a production build: how long a roadmap takes to open, how a long Locked column scrolls and what the
// Graph's layout costs under it, in headless Chromium with the CPU throttled. A measuring tool, not a CI gate. Hardware and
// SwiftShader differ, so real-device numbers stay a separate recording.
//
//   npx vite preview --port <port>       a build made with VITE_API_BASE_URL pointing at a local backend
//   node scripts/benchmark-board.mjs --base http://localhost:<port> --api http://localhost:<backend> --cookie <wm_session> \
//     [--mode opening] [--runs 3] [--network fast4g] [--rates 4,6] [--roadmaps 5000,dogfood] [--viewports phone,desktop] [--json <path>]
//
// --cookie is a session of a throwaway account; it owns the two roadmaps this script plants through MCP (roadmap-rig/
// planter.mjs) with a key it makes, once a database: a roadmap of the fixture's title is planted already. Layout shares
// need names, so they read n/a unless --base serves an unminified build, which needs the offline shell's precache budget off too.
//
// --mode opening measures only a new browser's first visit, --runs times each, and splits it by phase from the marks the
// room leaves (`src/products/roadmap/room/openingMarks.js`): the boot until the first pull, the pulls (count, time, bytes),
// the wait for the whole copy, the domain's read of it, the render until the first card, and the Graph's layout after it.
// A build whose room leaves no marks fails the run. --network fast4g adds 150 ms of latency and 9 Mbit/s down to every request.

import { readFileSync, writeFileSync } from 'node:fs';
import { loadavg } from 'node:os';
import { chromium } from 'playwright';
import { largeRoadmap } from '../test/products/roadmap/fixtures/largeRoadmap.js';
import { OPENING_MARKS } from '../src/products/roadmap/room/openingMarks.js';
import { RoadmapPlanter } from './roadmap-rig/planter.mjs';

const VIEWPORTS = [
  { name: 'phone', width: 390, height: 844, phone: true },
  { name: 'desktop', width: 1440, height: 900, phone: false },
];
const SETTLE_MS = 2500;
const SCROLL_PX_PER_FRAME = 60;
const SCROLL_FRAMES = 300;
const LAYOUT_FUNCTIONS = /^(layoutTree|layoutPositions)$/;
const LOCKED_CARD = '[data-column="locked"] .st-board-card, .st-board-phone-pane.is-shown .st-board-card';
const NETWORKS = {
  none: null,
  fast4g: { offline: false, latency: 150, downloadThroughput: (9 * 1024 * 1024) / 8, uploadThroughput: (1.5 * 1024 * 1024) / 8 },
};

function argumentsOf(argv) {
  const named = new Map();
  for (let index = 2; index < argv.length; index += 2) named.set(argv[index].replace(/^--/, ''), argv[index + 1]);
  for (const required of ['base', 'api', 'cookie']) if (!named.get(required)) throw new Error(`--${required} is required`);
  const network = named.get('network') ?? 'none';
  if (!Object.hasOwn(NETWORKS, network)) throw new Error(`--network is one of ${Object.keys(NETWORKS).join(', ')}`);
  const mode = named.get('mode') ?? 'full';
  if (!['full', 'opening'].includes(mode)) throw new Error('--mode is full or opening');
  const listed = (name, fallback) => String(named.get(name) ?? fallback).split(',');
  return {
    base: named.get('base'), api: named.get('api'), cookie: named.get('cookie'), json: named.get('json'), mode, network,
    rates: listed('rates', '4,6').map(Number), runs: Number(named.get('runs') ?? (mode === 'opening' ? 3 : 1)),
    roadmaps: listed('roadmaps', '5000,dogfood'), viewports: listed('viewports', 'phone,desktop'),
  };
}

const quantile = (values, q) => {
  if (values.length === 0) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))];
};
const round = (value) => Math.round(value);
const longTaskSummary = (durations) => ({ count: durations.length, p95: round(quantile(durations, 0.95)), max: round(Math.max(0, ...durations)) });

// The two roadmaps: 5,000 synthetic steps and the size of the dogfood tree, each with the id it is planted under.
async function plant(site) {
  const dogfood = JSON.parse(readFileSync(new URL('../test/products/roadmap/fixtures/dogfood-tree.json', import.meta.url), 'utf8'));
  const fixtures = [
    { key: '5000', name: '5,000 steps', title: 'Five thousand steps', nodes: largeRoadmap(5000, 'mixed').nodes },
    { key: 'dogfood', name: 'dogfood size', title: dogfood.title, nodes: dogfood.nodes, kinds: dogfood.kinds },
  ].filter((fixture) => site.roadmaps.includes(fixture.key));
  const key = await fetch(`${site.api}/v1/mcp-keys`, {
    method: 'POST',
    headers: { 'content-type': 'application/json', Authorization: `Bearer ${site.cookie}`, Origin: site.base },
    body: JSON.stringify({ name: 'benchmark-board' }),
  });
  if (!key.ok) throw new Error(`making an MCP key answered ${key.status}`);
  const planter = await RoadmapPlanter.connect({ api: site.api, token: (await key.json()).token, client: 'benchmark-board' });
  const planted = [];
  for (const fixture of fixtures) planted.push({ ...fixture, id: (await planter.find(fixture.title)) ?? (await planter.plant(fixture)) });
  return planted;
}

// Runs in the page before anything else: long tasks, input to next paint and the two opening marks. Headless Chromium
// counts events but reports no Event Timing entries, so an input is timed to the task after its next frame.
function installProbes() {
  window.__probe = { longTasks: [], inputs: [], marks: {}, pulls: [] };
  new PerformanceObserver((list) => {
    for (const entry of list.getEntries()) {
      if (new URL(entry.name).pathname === '/roadmap/v1/sync/pull') window.__probe.pulls.push({ start: entry.startTime, end: entry.responseEnd || entry.startTime + entry.duration });
    }
  }).observe({ type: 'resource', buffered: true });
  new PerformanceObserver((list) => {
    for (const entry of list.getEntries()) window.__probe.longTasks.push({ start: entry.startTime, duration: entry.duration });
  }).observe({ type: 'longtask', buffered: true });
  for (const type of ['click', 'keydown']) {
    window.addEventListener(type, (event) => {
      requestAnimationFrame(() => {
        const after = new MessageChannel();
        after.port1.onmessage = () => window.__probe.inputs.push({ type, start: event.timeStamp, duration: performance.now() - event.timeStamp });
        after.port2.postMessage(0);
      });
    }, true);
  }
  const mark = (name) => { window.__probe.marks[name] ??= performance.now(); };
  const watch = new MutationObserver(() => {
    if (!window.__probe.marks.card && [...document.querySelectorAll('.st-view-layer--board.is-active .st-board-card')].some((card) => card.getClientRects().length > 0)) {
      requestAnimationFrame(() => setTimeout(() => mark('card'), 0));
    }
    if (!window.__probe.marks.row && document.querySelector('.st-roadmap-identity .st-view-switch-option')) {
      requestAnimationFrame(() => setTimeout(() => mark('row'), 0));
    }
  });
  document.addEventListener('DOMContentLoaded', () => watch.observe(document.documentElement, { childList: true, subtree: true }));
}

function layoutShare(profile) {
  const byId = new Map(profile.nodes.map((node) => [node.id, node]));
  const parents = new Map();
  for (const node of profile.nodes) for (const child of node.children ?? []) parents.set(child, node.id);
  const selfMicros = new Map();
  profile.samples.forEach((id, index) => selfMicros.set(id, (selfMicros.get(id) ?? 0) + (profile.timeDeltas[index] ?? 0)));
  const named = profile.nodes.some((node) => LAYOUT_FUNCTIONS.test(node.callFrame.functionName));
  if (!named) return null;
  const underLayout = (id) => {
    for (let at = id; at !== undefined; at = parents.get(at)) if (LAYOUT_FUNCTIONS.test(byId.get(at).callFrame.functionName)) return true;
    return false;
  };
  let busy = 0;
  let layout = 0;
  for (const [id, micros] of selfMicros) {
    const name = byId.get(id).callFrame.functionName;
    if (name === '(idle)' || name === '(program)') continue;
    busy += micros;
    if (underLayout(id)) layout += micros;
  }
  return { layoutMs: round(layout / 1000), busyMs: round(busy / 1000), share: Math.round((layout / busy) * 100) / 100 };
}

async function scrollLocked(page, phone) {
  if (phone) await page.getByRole('tab', { name: /^Locked,/ }).click();
  // The Board can show its first cards before a large roadmap's Locked steps have arrived from the server.
  await page.locator(LOCKED_CARD).first().waitFor();
  return page.evaluate(async ({ pixels, frames, locked }) => {
    const card = document.querySelector(locked);
    let scroller = card;
    while (scroller && !(scroller.scrollHeight > scroller.clientHeight && /auto|scroll/.test(getComputedStyle(scroller).overflowY))) scroller = scroller.parentElement;
    const started = performance.now();
    const intervals = [];
    let maxCards = 0;
    let last = started;
    let frame = 0;
    await new Promise((resolve) => {
      const tick = (now) => {
        intervals.push(now - last);
        last = now;
        scroller.scrollTop += pixels;
        maxCards = Math.max(maxCards, document.querySelectorAll('.st-board-card').length);
        frame += 1;
        if (frame >= frames || scroller.scrollTop + scroller.clientHeight >= scroller.scrollHeight - 1) resolve();
        else requestAnimationFrame(tick);
      };
      requestAnimationFrame(tick);
    });
    return { started, ended: performance.now(), intervals: intervals.slice(1), maxCards, scrolled: scroller.scrollTop, height: scroller.scrollHeight };
  }, { pixels: SCROLL_PX_PER_FRAME, frames: SCROLL_FRAMES, locked: LOCKED_CARD });
}

async function inputToPaint(page, act, type) {
  const before = await page.evaluate(() => performance.now());
  await act();
  await page.waitForTimeout(1200);
  const inputs = await page.evaluate(({ since, wanted }) => window.__probe.inputs.filter((input) => input.start >= since && input.type === wanted), { since: before, wanted: type });
  return round(Math.max(0, ...inputs.map((input) => input.duration)));
}

// A new browser on the roadmap's room: a fresh context, so no device copy, with the probes in place and the CPU and network
// as the run asks. The page is not navigated yet.
async function newBrowserOn({ browser, site, viewport }) {
  const context = await browser.newContext({
    viewport: { width: viewport.width, height: viewport.height }, isMobile: viewport.phone, hasTouch: viewport.phone,
    deviceScaleFactor: viewport.phone ? 2 : 1, serviceWorkers: 'block',
  });
  await context.addCookies([{ name: 'wm_session', value: site.cookie, domain: new URL(site.base).hostname, path: '/', httpOnly: true, sameSite: 'Lax' }]);
  await context.addInitScript(installProbes);
  const page = await context.newPage();
  page.setDefaultTimeout(180000);
  const cdp = await context.newCDPSession(page);
  if (NETWORKS[site.network]) {
    await cdp.send('Network.enable');
    await cdp.send('Network.emulateNetworkConditions', NETWORKS[site.network]);
  }
  return { context, page, cdp };
}

// The bytes each pull answered with, as they came over the wire (compressed), from the browser's own count.
function pullBytes(cdp) {
  const pulls = new Map();
  let bytes = 0;
  cdp.on('Network.requestWillBeSent', (event) => {
    if (event.request.method === 'POST' && new URL(event.request.url).pathname === '/roadmap/v1/sync/pull') pulls.set(event.requestId, true);
  });
  cdp.on('Network.loadingFinished', (event) => { if (pulls.has(event.requestId)) bytes += event.encodedDataLength; });
  return () => bytes;
}

async function measureOpening({ browser, site, fixture, viewport, rate }) {
  const { context, page, cdp } = await newBrowserOn({ browser, site, viewport });
  await cdp.send('Network.enable');
  const bytes = pullBytes(cdp);
  await cdp.send('Emulation.setCPUThrottlingRate', { rate });
  await page.goto(`${site.base}/#/app/${fixture.id}`);
  await page.waitForFunction(() => window.__probe.marks.card);
  // A room opening on the Board draws the Graph at most two seconds after the first card; a mark that never comes is a
  // build or a room that no longer says its phases, and the run fails rather than reading it as nothing.
  await page.waitForFunction((name) => performance.getEntriesByName(name, 'mark').length > 0, OPENING_MARKS.graphLaidOut, { timeout: 20000 })
    .catch(() => { throw new Error(`the room left no ${OPENING_MARKS.graphLaidOut} mark within 20 seconds of its first card`); });
  const opened = await page.evaluate((names) => {
    const at = (name) => performance.getEntriesByName(name, 'mark')[0]?.startTime ?? null;
    return { card: window.__probe.marks.card, pulls: window.__probe.pulls, whole: at(names.whole), read: at(names.read), graph: at(names.graphLaidOut) };
  }, OPENING_MARKS);
  for (const [phase, at] of Object.entries({ whole: opened.whole, read: opened.read })) {
    if (at === null) throw new Error(`the room left no ${OPENING_MARKS[phase]} mark`);
  }
  await cdp.detach();
  await context.close();
  const pulls = opened.pulls.filter((pull) => pull.start < opened.whole);
  const since = (from, to) => (from === null ? null : round(to - from));
  const firstPull = pulls[0]?.start ?? null;
  return {
    roadmap: fixture.name, viewport: viewport.name, cpuThrottle: rate, network: site.network, machineLoad: Math.round(loadavg()[0]),
    firstCard: round(opened.card),
    phases: {
      boot: firstPull === null ? null : round(firstPull),
      pulls: pulls.length, pullMs: round(pulls.reduce((sum, pull) => sum + pull.end - pull.start, 0)), pullBytes: bytes(),
      untilWhole: since(firstPull, opened.whole), domainRead: since(opened.whole, opened.read), render: since(opened.read, opened.card),
      graphAfterCard: since(opened.card, opened.graph),
    },
  };
}

function openingLine(result) {
  const { phases } = result;
  const shown = (value) => (value === null ? 'n/a' : `${value}ms`);
  return `${result.roadmap} · ${result.viewport} · ${result.cpuThrottle}× · ${result.network} · machine load ${result.machineLoad}
  first card ${result.firstCard}ms: boot ${shown(phases.boot)}; ${phases.pulls} pulls, ${phases.pullMs}ms, ${Math.round(phases.pullBytes / 1024)}KB pulled in the visit; whole copy after ${shown(phases.untilWhole)}; domain read ${shown(phases.domainRead)}; render ${shown(phases.render)}; Graph laid out ${shown(phases.graphAfterCard)} after the card`;
}

async function measureOne({ browser, site, fixture, viewport, rate }) {
  const { context, page, cdp } = await newBrowserOn({ browser, site, viewport });
  await cdp.send('Performance.enable');
  await cdp.send('Profiler.enable');
  await cdp.send('Profiler.setSamplingInterval', { interval: 500 });
  await cdp.send('Profiler.start');
  await cdp.send('Emulation.setCPUThrottlingRate', { rate });

  await page.goto(`${site.base}/#/app/${fixture.id}`);
  await page.locator('.st-view-layer--board.is-active .st-board-card:visible').first().waitFor();
  await page.locator('.st-roadmap-identity .st-view-switch-option').first().waitFor();
  await page.waitForFunction(() => window.__probe.marks.card && window.__probe.marks.row);
  await page.waitForTimeout(SETTLE_MS * Math.max(1, rate / 2));
  const { profile } = await cdp.send('Profiler.stop');
  const opened = await page.evaluate(() => ({ marks: window.__probe.marks, longTasks: window.__probe.longTasks, ended: performance.now() }));
  await cdp.send('HeapProfiler.collectGarbage');
  const metrics = Object.fromEntries((await cdp.send('Performance.getMetrics')).metrics.map(({ name, value }) => [name, value]));

  const scroll = await scrollLocked(page, viewport.phone);
  const scrollTasks = await page.evaluate(({ from, to }) => window.__probe.longTasks.filter((task) => task.start >= from && task.start <= to).map((task) => task.duration), { from: scroll.started, to: scroll.ended });

  if (viewport.phone) await page.getByRole('tab', { name: /^Up next,/ }).click();
  await page.waitForTimeout(400);
  const upNext = viewport.phone ? page.locator('.st-board-phone-pane.is-shown .st-board-card').first() : page.locator('[data-column="upNext"] .st-board-card').first();
  const openCard = await inputToPaint(page, () => upNext.click(), 'click');
  if (viewport.phone) await page.goBack();
  else await page.keyboard.press('Escape');
  await page.waitForTimeout(600);

  let completeCard = null;
  if (viewport.phone) {
    await page.locator('.st-board-phone-pane.is-shown .st-board-swipe-complete').first().focus();
    completeCard = await inputToPaint(page, () => page.keyboard.press('Enter'), 'click');
  } else {
    await upNext.focus();
    completeCard = await inputToPaint(page, () => page.keyboard.press('c'), 'keydown');
  }
  await page.locator('.st-board-toast-undo').click({ timeout: 8000 }).catch(() => {});
  await cdp.detach();
  await context.close();

  return {
    roadmap: fixture.name, viewport: viewport.name, cpuThrottle: rate, machineLoad: Math.round(loadavg()[0]),
    openMs: { firstCard: round(opened.marks.card), rowInteractive: round(opened.marks.row) },
    openLongTasks: longTaskSummary(opened.longTasks.map((task) => task.duration)),
    heapMb: Math.round((metrics.JSHeapUsedSize / (1024 * 1024)) * 10) / 10,
    scroll: {
      frames: scroll.intervals.length, scrolledPx: round(scroll.scrolled), columnPx: round(scroll.height),
      frameP50: round(quantile(scroll.intervals, 0.5)), frameP95: round(quantile(scroll.intervals, 0.95)),
      longTasks: longTaskSummary(scrollTasks), maxCardsInDom: scroll.maxCards,
    },
    inputToPaintMs: { openCard, completeCard },
    layoutOfOpen: layoutShare(profile),
  };
}

function line(result) {
  const { openMs, openLongTasks, heapMb, scroll, inputToPaintMs, layoutOfOpen } = result;
  const layout = layoutOfOpen ? `${layoutOfOpen.layoutMs}ms of ${layoutOfOpen.busyMs}ms busy, ${Math.round(layoutOfOpen.share * 100)}%` : 'n/a (minified)';
  return `${result.roadmap} · ${result.viewport} · ${result.cpuThrottle}× · machine load ${result.machineLoad}
  open: first card ${openMs.firstCard}ms, row interactive ${openMs.rowInteractive}ms; long tasks ${openLongTasks.count}, p95 ${openLongTasks.p95}ms, max ${openLongTasks.max}ms; heap ${heapMb}MB
  scroll: ${scroll.frames} frames over ${scroll.scrolledPx}px of ${scroll.columnPx}px; rAF p50 ${scroll.frameP50}ms, p95 ${scroll.frameP95}ms; long tasks ${scroll.longTasks.count}, p95 ${scroll.longTasks.p95}ms, max ${scroll.longTasks.max}ms; at most ${scroll.maxCardsInDom} cards in the DOM
  input to next paint: open a card ${inputToPaintMs.openCard}ms, complete a card ${inputToPaintMs.completeCard}ms
  layout of the open: ${layout}`;
}

async function main() {
  const site = argumentsOf(process.argv);
  const roadmaps = await plant(site);
  const browser = await chromium.launch({ headless: true, args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist', '--enable-precise-memory-info'] });
  const results = [];
  for (const fixture of roadmaps) {
    for (const viewport of VIEWPORTS.filter(({ name }) => site.viewports.includes(name))) {
      for (const rate of site.rates) {
        const firstCards = [];
        for (let run = 0; run < site.runs; run++) {
          const result = site.mode === 'opening'
            ? await measureOpening({ browser, site, fixture, viewport, rate })
            : await measureOne({ browser, site, fixture, viewport, rate });
          results.push(result);
          console.log(site.mode === 'opening' ? openingLine(result) : line(result));
          firstCards.push(result.firstCard ?? result.openMs.firstCard);
        }
        if (site.runs > 1) console.log(`  median first card ${round(quantile(firstCards, 0.5))}ms of ${firstCards.length} runs: ${firstCards.join(', ')}`);
      }
    }
  }
  await browser.close();
  if (site.json) writeFileSync(site.json, `${JSON.stringify(results, null, 2)}\n`);
}

await main();
