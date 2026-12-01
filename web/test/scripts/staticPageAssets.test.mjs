import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { checkStaticPage, instrumentTokens, staticPageAssets } from '../../scripts/staticPageAssets.js';

const page = (name) => readFileSync(new URL(`../../public/${name}`, import.meta.url), 'utf8');
const token = (name) => readFileSync(new URL(`../../src/styles/tokens/${name}`, import.meta.url), 'utf8');

// The gate is what forces a page to dress for its look: a page that forgets a link, or the box the switch fills, fails
// the build, not the visitor.
test('a family page must link the family sheets and open .navr with the empty switch box', () => {
  const terms = page('terms.html');
  assert.doesNotThrow(() => checkStaticPage('terms.html', terms));
  const boxless = terms.replace('<span class="wm-appearance" aria-hidden="true"></span>', '');
  assert.throws(() => checkStaticPage('terms.html', boxless), {
    message: 'public/terms.html does not open .navr with <span class="wm-appearance" aria-hidden="true"></span> — /appearance.js mounts into that box, and reserving it in the HTML is what keeps the page from sliding when the script lands',
  });
  const boxLater = terms.replace('<span class="wm-appearance" aria-hidden="true"></span>\n', '').replace('</span>\n    </header>', '<span class="wm-appearance" aria-hidden="true"></span></span>\n    </header>');
  assert.throws(() => checkStaticPage('terms.html', boxLater), /does not open .navr with/, 'a box anywhere but first in .navr is a nav that still slides');
  assert.throws(() => checkStaticPage('terms.html', terms.replace('<script defer src="/appearance.js"></script>', '')), {
    message: 'public/terms.html does not link /appearance.js — it would render outside its look, or light whatever the visitor chose',
  });
});

test('an instrument page must link /fonts.css and /instrument.css, not the family chrome, and hold the Auto switch box in its footer', () => {
  const pricing = page('pricing.html');
  assert.doesNotThrow(() => checkStaticPage('pricing.html', pricing));
  assert.throws(() => checkStaticPage('pricing.html', pricing.replace('<link rel="stylesheet" href="/fonts.css" />', '')), {
    message: 'public/pricing.html does not link /fonts.css — it would render outside its look, or light whatever the visitor chose',
  });
  assert.throws(() => checkStaticPage('pricing.html', pricing.replace('href="/instrument.css"', 'href="/chrome.css"')), {
    message: 'public/pricing.html does not link /instrument.css — it would render outside its look, or light whatever the visitor chose',
  });
  assert.throws(() => checkStaticPage('pricing.html', pricing.replace(' data-choices="system light dark"', '')), {
    message: 'public/pricing.html does not hold <span class="wm-appearance" data-choices="system light dark" aria-hidden="true"></span> alone in .site-switch — /appearance.js mounts into that box, and reserving it in the HTML is what keeps the page from sliding when the script lands',
  });
  assert.throws(() => checkStaticPage('pricing.html', pricing.replace('data-look="instrument"', 'data-look="paper"')), {
    message: 'public/pricing.html wears data-look="paper", and public/ has no sheet for that look',
  });
});

// The front page tells its events in this look, so a static page in it does too: the build fails one that names no page
// /events.js knows, or does not link the file.
test('an instrument page, and any page linking /events.js, must name its page on <html> and link it; terms tells nothing', () => {
  const pricing = page('pricing.html');
  const silent = 'public/pricing.html does not name its page on <html data-page> (pricing or support) and link /events.js deferred — it would tell none of the site\'s events';
  assert.throws(() => checkStaticPage('pricing.html', pricing.replace(' data-page="pricing"', '')), { message: silent });
  assert.throws(() => checkStaticPage('pricing.html', pricing.replace('data-page="pricing"', 'data-page="checkout"')), { message: silent });
  assert.throws(() => checkStaticPage('pricing.html', pricing.replace('<script defer src="/events.js"></script>', '')), { message: silent });
  assert.throws(() => checkStaticPage('pricing.html', pricing.replace('<script defer src="/events.js"></script>', '<script src="/events.js"></script>')), { message: silent });
  assert.equal(/events\.js|data-page=/.test(page('terms.html')), false);
  const support = page('support.html');
  assert.doesNotThrow(() => checkStaticPage('support.html', support));
  assert.throws(() => checkStaticPage('support.html', support.replace(' data-page="support"', '')), { message: silent.replaceAll('pricing.html', 'support.html') });
});

test('an indexable page must unfurl as itself, and a noindex page need not', () => {
  const privacy = page('privacy.html');
  assert.throws(() => checkStaticPage('privacy.html', privacy.replace('<meta property="og:title" content="Privacy — Windmill" />', '<meta property="og:title" content="Windmill" />')), {
    message: 'public/privacy.html unfurls as something other than itself — og:title. og/twitter must repeat this page\'s own <title>, description and canonical',
  });
  assert.throws(() => checkStaticPage('privacy.html', privacy.replace(/<link rel="canonical"[^>]*>/, '')), /names no canonical and is not noindex/);
  assert.doesNotThrow(() => checkStaticPage('404.html', page('404.html')));
});

// The static pricing page and the front page wear one look: its colours are read off the same tokens, never copied.
test('the instrument tokens are the front page\'s, resolved off the family ramp by day and by night', () => {
  const lines = {
    '--look-line-faint': 'color-mix(in srgb, var(--look-ink-1) 8%, transparent)',
    '--look-line': 'color-mix(in srgb, var(--look-ink-1) 12%, transparent)',
    '--look-line-firm': 'color-mix(in srgb, var(--look-ink-1) 16%, transparent)',
    '--look-wash': 'color-mix(in srgb, var(--look-ink-1) 7%, transparent)',
  };
  assert.deepEqual(instrumentTokens(token('looks.css'), token('colors.css')), {
    day: {
      '--look-ground': '#F9F5EB', '--look-panel': '#FDFBF5',
      '--look-ink-1': '#211B13', '--look-ink-2': '#5C5246', '--look-ink-3': '#766C5E',
      '--look-accent': '#BC6C42', '--look-pill': '#9D5330', '--look-pill-ink': '#FFFFFF', ...lines,
    },
    night: {
      '--look-ground': '#0B0B0C', '--look-panel': '#111112',
      '--look-ink-1': '#F2F0EB', '--look-ink-2': '#B4B2AC', '--look-ink-3': '#86847E',
      '--look-accent': '#D98B5F', '--look-pill': '#D98B5F', '--look-pill-ink': '#1B1408', ...lines,
    },
  });
});

test('a look token naming a colour the family ramp lacks stops the build', () => {
  assert.throws(() => instrumentTokens('[data-look="instrument"] { --look-ink-1: var(--neutral-950); }', token('colors.css')), {
    message: 'staticPageAssets: the instrument look names --neutral-950, which tokens/colors.css does not resolve — a static page would draw a colour the front page does not',
  });
});

test('/fonts.css is the app\'s font tokens with each face served under /fonts/, and the look sheets declare no face', () => {
  const emitted = new Map();
  staticPageAssets().generateBundle.call({ emitFile: ({ fileName, source }) => emitted.set(fileName, source) });
  const app = token('fonts.css');
  assert.equal(emitted.get('fonts.css'), [
    '/* Generated by scripts/staticPageAssets.js from styles/tokens/fonts.css — do not edit, do not commit. */',
    app.replaceAll("url('@fontsource-variable/inter/files/", 'url(/fonts/').replaceAll(".woff2')", '.woff2)'),
  ].join('\n'));
  assert.deepEqual([...emitted.keys()].filter((name) => name.startsWith('fonts/')), ['fonts/inter-latin-ext-wght-normal.woff2', 'fonts/inter-latin-wght-normal.woff2', 'fonts/inter-cyrillic-wght-normal.woff2']);
  assert.deepEqual(emitted.get('fonts/inter-latin-wght-normal.woff2'), readFileSync(new URL('../../node_modules/@fontsource-variable/inter/files/inter-latin-wght-normal.woff2', import.meta.url)));
  assert.equal(/@font-face/.test(emitted.get('instrument.css') + emitted.get('chrome.css')), false);
});

test('each look\'s sheet carries the app\'s radius scale, so a static page draws the app\'s corners', () => {
  const emitted = new Map();
  staticPageAssets().generateBundle.call({ emitFile: ({ fileName, source }) => emitted.set(fileName, source) });
  for (const sheet of ['chrome.css', 'instrument.css']) {
    assert.ok(emitted.get(sheet).includes(token('radius.css')), `${sheet} does not carry styles/tokens/radius.css`);
  }
});

test('/instrument.css holds the day tokens, only what night changes, then the look\'s chrome', () => {
  const emitted = new Map();
  staticPageAssets().generateBundle.call({ emitFile: ({ fileName, source }) => emitted.set(fileName, source) });
  const sheet = emitted.get('instrument.css');
  assert.equal(/\[data-look="instrument"\]\[data-theme="dark"\] \{\n([^}]*)\}/.exec(sheet)[1], [
    '  --look-ground: #0B0B0C;', '  --look-panel: #111112;', '  --look-ink-1: #F2F0EB;', '  --look-ink-2: #B4B2AC;',
    '  --look-ink-3: #86847E;', '  --look-accent: #D98B5F;', '  --look-pill: #D98B5F;', '  --look-pill-ink: #1B1408;', '',
  ].join('\n'));
  assert.ok(sheet.endsWith(readFileSync(new URL('../../scripts/staticInstrument.css', import.meta.url), 'utf8')));
  assert.ok(sheet.indexOf('[data-look="instrument"] {') < sheet.indexOf('/* The instrument look\'s chrome'));
});
