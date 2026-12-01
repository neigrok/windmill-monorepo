import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

// The gym room's sheets: every one under products/gym but the landing's pictures, which draw the product rather than
// being it.
const room = fileURLToPath(new URL('../../../src/products/gym/', import.meta.url));
const sheets = (dir) => fs.readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
  const at = path.join(dir, entry.name);
  if (entry.isDirectory()) return entry.name === 'marketing' ? [] : sheets(at);
  return entry.name.endsWith('.css') ? [at] : [];
});
const declarations = (file) => {
  const text = fs.readFileSync(file, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
  return [...text.matchAll(/([^{};]+)\{([^{}]*)\}/g)].flatMap(([, selector, body]) => body.split(';').map((line) => line.trim()).filter(Boolean)
    .map((line) => ({ file: path.relative(room, file), selector: selector.trim().replace(/\s+/g, ' '), prop: line.split(':')[0].trim(), value: line.slice(line.indexOf(':') + 1).replace('!important', '').trim() })));
};

// The one label the room draws beside a design-system field: it wears that field's label, which the shared parts keep.
const BESIDE_THE_DESIGN_SYSTEM = new Set(['gym.css .gym-name-label']);

test('every type rule in the gym room takes a role of its ramp: weights 400 and 500, nothing under 12px', () => {
  const strays = [];
  for (const each of sheets(room).flatMap(declarations)) {
    if (each.file === 'gymTokens.css' || BESIDE_THE_DESIGN_SYSTEM.has(`${each.file} ${each.selector}`)) continue;
    const stray = (each.prop === 'font' && !/^(var\(--gym-type-[a-z]+\)|inherit)$/.test(each.value))
      || (each.prop === 'font-weight' && !['400', '500'].includes(each.value))
      || (each.prop === 'font-size' && /^[\d.]+px$/.test(each.value) && parseFloat(each.value) < 12)
      || (each.prop === 'letter-spacing' && !/^var\(--gym-tracking-(title|heading)\)$/.test(each.value));
    if (stray) strays.push(`${each.file} ${each.selector} { ${each.prop}: ${each.value} }`);
  }
  assert.deepEqual(strays, []);
});

test('the ramp is stated once, on the skin, with the title and the entry a step down under 744', () => {
  const tokens = fs.readFileSync(path.join(room, 'gymTokens.css'), 'utf8');
  const roles = Object.fromEntries([...tokens.matchAll(/--gym-type-([a-z]+): ([^;]+);/g)].map(([, role, value]) => [role, value]).slice(0, 9));
  assert.deepEqual(roles, {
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
});
