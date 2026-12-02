import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { closingDeal } from '../../../src/shell/settings/accountClosure.js';
import { PRODUCTS } from '../../../src/shell/products.js';

const SRC = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../../src');

// The deal's lines, in the dialog's order: on the server, on this person's devices, then the exports to take first.
const lines = (deal) => [...deal.server, ...deal.devices, deal.exportFirst].filter(Boolean);

test('the deal names every product the account holds, not the one the screen grew up in', () => {
  const deal = lines(closingDeal(PRODUCTS.map((product) => product.label), [])).join(' ');
  for (const product of PRODUCTS) assert.equal(deal.includes(product.label), true, `${product.label} is missing from the close deal`);
});

test('the deal says what happens on the server and on this person\'s devices, products and exports from the registry in its order', () => {
  assert.deepEqual(closingDeal(['One', 'Two', 'Three'], ['One', 'Two']), {
    server: [
      'Every session ends, and every connected tool and API key stops working, now.',
      'One, Two and Three close together.',
      'Kept for 30 days: signing in within them brings back your roadmaps, journal and training log, and your tools and keys need connecting again. Then deleted for good.',
    ],
    devices: [
      'This browser removes the account’s copy, changes not yet sent included.',
      'Every other device signs out now.',
    ],
    exportFirst: 'Export first: One and Two each have an export above.',
  });
  assert.equal(closingDeal(['Only'], ['Only']).exportFirst, 'Export first: Only has an export above.');
  assert.equal(closingDeal(['Only'], []).exportFirst, null, 'no line names an export that does not exist');
});

test('the deal names the exports the registry says exist, and no other', () => {
  const exporting = PRODUCTS.filter((product) => product.settingsSections?.exports).map((product) => product.label);
  assert.deepEqual(exporting, ['Roadmap', 'Journal']);
  assert.equal(closingDeal(PRODUCTS.map((product) => product.label), exporting).exportFirst, 'Export first: Roadmap and Journal each have an export above.');
});

test('no line of the deal promises an undo without a limit', () => {
  for (const line of lines(closingDeal(PRODUCTS.map((product) => product.label), ['Roadmap'])))
    assert.equal(/\b(the undo|back whole|any time|forever)\b/i.test(line), false, `"${line}" promises more than 30 days`);
});

function sourceFiles(dir) {
  const files = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) files.push(...sourceFiles(full));
    else if (['.js', '.jsx', '.mjs'].includes(path.extname(entry.name))) files.push(full);
  }
  return files;
}

test('no product closes the account — the shell owns that door alone', () => {
  const offenders = sourceFiles(path.join(SRC, 'products'))
    .filter((file) => /\bcloseAccount\b/.test(fs.readFileSync(file, 'utf8')))
    .map((file) => `src/${path.relative(SRC, file)} reaches for closeAccount — the account's close lives once, in shell/settings/DangerSection.jsx`);
  assert.deepEqual(offenders, []);
});

test('settings mounts Danger, the close, after every product section', () => {
  const page = fs.readFileSync(path.join(SRC, 'shell', 'settings', 'SettingsPage.jsx'), 'utf8');
  assert.equal(page.indexOf('products.map(') < page.indexOf('<DangerSection />'), true);
});
