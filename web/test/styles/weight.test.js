import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

// The brand's chrome on the light ramp: the /app bar, the seat and its menu, and the site's header, footer and switch on the
// landings and the static pages. A label or a button at 500, the rest at 400, the current room or page told by its ink.
const CHROME = ['src/shell/chrome/chrome.css', 'src/shell/ProductSwitcher.jsx', 'src/shell/auth/AccountSeat.jsx',
  'src/shell/marketing/site.css', 'scripts/staticInstrument.css', 'scripts/staticPageChrome.css'];

// The word "Windmill" beside the mark keeps the weight the Logo canon names for it (docs/design/brand-foundations.md, Logo).
const WORDMARKS = ['src/shell/marketing/site.css .front-brand', 'scripts/staticInstrument.css .site-brand',
  'scripts/staticPageChrome.css .wm', 'scripts/staticPageChrome.css .fl b'];

// Every weight a file sets, with the rule it sits in: a stylesheet's selector, or a script's name.
function weightsOf(file) {
  const code = readFileSync(new URL(`../../${file}`, import.meta.url), 'utf8')
    .replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');
  const found = (text) => [
    ...[...text.matchAll(/font-weight\s*:\s*([\w.]+)/g), ...text.matchAll(/fontWeight\s*:\s*'?([\w.]+)/g)].map(([, weight]) => weight),
    ...[...text.matchAll(/\bfont\s*:\s*'?([^;'\n]+)/g)].flatMap(([, value]) => value.split(/\s+/).filter((token) => /^(\d00|bold|bolder)$/.test(token))),
  ];
  if (!file.endsWith('.css')) return found(code).map((weight) => ({ rule: file, weight }));
  return [...code.matchAll(/([^{}]+)\{([^{}]*)\}/g)]
    .flatMap(([, selector, body]) => found(body).map((weight) => ({ rule: `${file} ${selector.trim().replace(/\s+/g, ' ')}`, weight })));
}

const weights = CHROME.flatMap(weightsOf);

test('the chrome sets its words at 400 and 500, and the wordmark at the 600 its canon names', () => {
  assert.deepEqual(CHROME.filter((file) => !weights.some((each) => each.rule.startsWith(file))), [], 'every file the guard reads sets weights');
  assert.deepEqual(WORDMARKS.map((rule) => weights.filter((each) => each.rule === rule).map((each) => each.weight)), WORDMARKS.map(() => ['600']));
  assert.deepEqual(weights.filter((each) => !WORDMARKS.includes(each.rule) && !['400', '500'].includes(each.weight))
    .map((each) => `${each.rule} ${each.weight}`), []);
});
