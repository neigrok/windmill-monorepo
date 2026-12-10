import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { closingDeal, storeChargeLine } from '../../../src/shell/settings/accountClosure.js';
import { formatMoney, shortDayMonth } from '../../../src/shell/settings/format.js';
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

test('the store charge line says what each store goes on doing, with the amount and the date only where both are known', () => {
  const at = Date.UTC(2026, 11, 14, 12);
  const charge = { amount: '12.00', currency: 'USD' };
  const notice = (fields) => ({ kind: 'none', stores: [], charge: null, date: null, links: [], ...fields });
  assert.deepEqual([
    storeChargeLine(notice({ kind: 'renewing', stores: ['app_store'], charge, date: at })),
    storeChargeLine(notice({ kind: 'renewing', stores: ['app_store'], charge })),
    storeChargeLine(notice({ kind: 'renewing', stores: ['app_store'], date: at })),
    storeChargeLine(notice({ kind: 'renewing', stores: ['app_store'], charge: { amount: '', currency: 'USD' }, date: at })),
    storeChargeLine(notice({ kind: 'retrying', stores: ['play_store'], date: at })),
    storeChargeLine(notice({ kind: 'retrying', stores: ['play_store'] })),
    storeChargeLine(notice({ kind: 'renewalOff', stores: ['app_store'] })),
    storeChargeLine(notice({ kind: 'twice', stores: ['app_store', 'play_store'] })),
    storeChargeLine(notice({ kind: 'unknown', stores: ['app_store'] })),
    storeChargeLine(notice({})),
  ], [
    `Closing your account doesn’t cancel Windmill One. Apple charges ${formatMoney('12.00', 'USD')} on ${shortDayMonth(at)} and keeps renewing until you cancel with Apple.`,
    'Closing your account doesn’t cancel Windmill One. Apple keeps renewing it until you cancel with Apple.',
    'Closing your account doesn’t cancel Windmill One. Apple keeps renewing it until you cancel with Apple.',
    'Closing your account doesn’t cancel Windmill One. Apple keeps renewing it until you cancel with Apple.',
    `Closing your account doesn’t cancel Windmill One. Google Play keeps retrying the ${shortDayMonth(at)} payment until you cancel with Google Play.`,
    'Closing your account doesn’t cancel Windmill One. Google Play keeps retrying the payment until you cancel with Google Play.',
    'Windmill One won’t renew, so Apple won’t charge again.',
    'Closing your account doesn’t cancel Windmill One. Apple and Google Play keep charging until you cancel with each.',
    'Closing your account doesn’t cancel a subscription. If you have Windmill One, cancel it with Apple.',
    null,
  ]);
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
