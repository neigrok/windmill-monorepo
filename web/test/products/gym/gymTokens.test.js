import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

// Gym web's type: every sheet under products/gym but the landing's pictures, which draw the product rather than being it,
// and the scripts that write type of their own, as the /app home's card and Settings' gym section do outside the room.
const gym = fileURLToPath(new URL('../../../src/products/gym/', import.meta.url));
const files = (dir, ending) => fs.readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
  const at = path.join(dir, entry.name);
  if (entry.isDirectory()) return entry.name === 'marketing' ? [] : files(at, ending);
  return ending.test(entry.name) ? [at] : [];
});
const SHEETS = ['coach/coach.css', 'gym.css', 'gymTokens.css', 'logbook/table.css', 'notes/notes.css', 'planning/planning.css',
  'progress/progress.css', 'recovery/recovery.css', 'share/logShare.css', 'workout/workout.css'];
const declarationsIn = (text, file) => [...text.replace(/\/\*[\s\S]*?\*\//g, '').matchAll(/([^{};]+)\{([^{}]*)\}/g)]
  .flatMap(([, selector, body]) => body.split(';').map((line) => line.trim()).filter(Boolean)
    .map((line) => ({ file, selector: selector.trim().replace(/\s+/g, ' '), prop: line.split(':')[0].trim(), value: line.slice(line.indexOf(':') + 1).replace('!important', '').trim() })));
const declarations = (file) => declarationsIn(fs.readFileSync(file, 'utf8'), path.relative(gym, file));

// The ramp (gym web type ramp, ramp.md): its sizes on their lines, at 400 and 500, and nothing smaller than 12px anywhere.
const RAMP_SIZES = new Set(['32px/40px', '28px/36px', '20px/28px', '16px/24px', '14px/20px', '13px/18px', '12px/16px']);
const tooSmall = (value) => {
  const [, amount, unit] = /^([\d.]+)(px|rem|em|%)$/.exec(value) ?? [];
  if (unit === 'px') return Number(amount) < 12;
  if (unit === 'rem' || unit === 'em') return Number(amount) < 0.75;
  if (unit === '%') return Number(amount) < 75;
  return ['xx-small', 'x-small', 'small', 'smaller'].includes(value);
};
const strayOf = (each) => (each.prop === 'font' && !/^(var\(--gym-type-[a-z]+\)|inherit)$/.test(each.value))
  || (each.prop === 'font-weight' && !['400', '500'].includes(each.value))
  || (each.prop === 'font-size' && tooSmall(each.value))
  || (each.prop === 'letter-spacing' && !/^var\(--gym-tracking-(title|heading)\)$/.test(each.value))
  || each.prop === 'font-variation-settings'
  || (/^--gym-type-/.test(each.prop) && each.file !== 'gymTokens.css');

// The one label the room draws beside a design-system field: it wears that field's label, which the shared parts keep.
const BESIDE_THE_DESIGN_SYSTEM = new Set(['gym.css .gym-name-label']);

test('the guard reads every gym sheet, and finds rules in each', () => {
  const read = files(gym, /\.css$/).map((file) => path.relative(gym, file)).sort();
  assert.deepEqual(read, SHEETS);
  assert.deepEqual(SHEETS.filter((sheet) => declarations(path.join(gym, sheet)).length === 0), []);
});

test('every type rule in the gym room takes a role of its ramp: weights 400 and 500, nothing under 12px', () => {
  const strays = SHEETS.flatMap((sheet) => declarations(path.join(gym, sheet)))
    .filter((each) => !BESIDE_THE_DESIGN_SYSTEM.has(`${each.file} ${each.selector}`) && strayOf(each))
    .map((each) => `${each.file} ${each.selector} { ${each.prop}: ${each.value} }`);
  assert.deepEqual(strays, []);
});

test('gym web outside the room writes the ramp too: no script sets a weight but 400 or 500, or a size under 12px', () => {
  const strays = files(gym, /\.jsx?$/).flatMap((file) => {
    const code = fs.readFileSync(file, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');
    const where = path.relative(gym, file);
    return [
      ...[...code.matchAll(/font-weight\s*:\s*([\w.]+)/g), ...code.matchAll(/fontWeight\s*:\s*'?([\w.]+)/g),
        ...code.matchAll(/\bfont\s*:\s*'?(\d{3})\s/g)].filter(([, weight]) => !['400', '500'].includes(weight)).map(([found]) => `${where}: ${found}`),
      ...[...code.matchAll(/font-size\s*:\s*([\d.]+(?:px|rem|em|%))/g), ...code.matchAll(/fontSize\s*:\s*'?([\d.]+(?:px|rem|em|%)?)'?/g),
        ...code.matchAll(/\bfont\s*:\s*'?\d{3}\s+([\d.]+px)/g)]
        .filter(([, size]) => tooSmall(/^[\d.]+$/.test(size) ? `${size}px` : size)).map(([found]) => `${where}: ${found}`),
    ];
  });
  assert.deepEqual(strays, []);
});

test('the ramp is stated once, on the skin, at 400 and 500 in its own sizes, the title and the entry a step down under 744', () => {
  const tokens = fs.readFileSync(path.join(gym, 'gymTokens.css'), 'utf8');
  const roles = [...tokens.matchAll(/--gym-type-([a-z]+): ([^;]+);/g)].map(([, role, value]) => [role, value]);
  assert.deepEqual(roles.filter(([, value]) => {
    const [, weight, size] = /^(\d{3}) (\d+px\/\d+px) var\(--font-text\)$/.exec(value) ?? [];
    return !['400', '500'].includes(weight) || !RAMP_SIZES.has(size);
  }), [], 'every role at 400 or 500, in one of the ramp’s sizes');
  assert.deepEqual(Object.fromEntries(roles.slice(0, 9)), {
    title: '500 32px/40px var(--font-text)', heading: '500 20px/28px var(--font-text)', subhead: '500 16px/24px var(--font-text)',
    label: '500 14px/20px var(--font-text)', body: '400 14px/20px var(--font-text)', small: '400 13px/18px var(--font-text)',
    head: '500 12px/16px var(--font-text)', caption: '400 12px/16px var(--font-text)', entry: '400 32px/40px var(--font-text)',
  });
  assert.ok(tokens.includes(`@media (max-width: 743px) {
  .gym-skin {
    --gym-type-title: 500 28px/36px var(--font-text);
    --gym-type-entry: 400 28px/36px var(--font-text);
  }
}`));
  assert.ok(tokens.includes('.gym-skin *'), 'tabular figures are stated once, on every element of the skin');
  assert.match(fs.readFileSync(path.join(gym, 'gym.css'), 'utf8'), /\.gym-root :where\(strong, b, th, h1, h2, h3, h4, h5, h6\) \{\s*font-weight: 500;\s*\}/,
    'what the browser would set bold, the room sets at 500');
});
