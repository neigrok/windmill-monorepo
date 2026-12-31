// What a phone that holds a year of work has in its stores, beside what the services of tools/release-e2e/release_stack.py hold for
// the same account. The phone's stores are read by the example `stored_records` of packages/device/crates/testing.

import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

import { adb, APP, phone, within } from './phone.mjs';

// What a person writes in each room, as its product keeps it.
export const WRITTEN = { gym: 'routine', journal: 'page', roadmap: 'node' };
export const PRODUCTS = Object.keys(WRITTEN);

export const server = process.env.WM_RELEASE_SERVER;
export const email = process.env.WM_RELEASE_EMAIL;
export const code = process.env.WM_RELEASE_CODE;
const control = process.env.WM_RELEASE_CONTROL;
if (!server || !email || !code || !control) throw new Error('this drive runs as the suite of tools/release-e2e/release_stack.py');

export async function stack(act, body = {}) {
  const answer = await fetch(`${control}${act}`, { method: 'POST', body: JSON.stringify(body) });
  const told = await answer.json();
  if (!answer.ok) throw new Error(`the stack does not do ${act}: ${told.error}`);

  return told;
}

// What the stores of the phone hold, read from a copy of them once nothing of the app runs. An emulator hands them out, and a
// phone does not.
export async function storesOnPhone(reader) {
  phone(`am force-stop ${APP}`);
  if ((await within(10_000, () => !phone(`pidof ${APP} || true`))) === null) throw new Error('the app does not stop');

  const there = '/data/local/tmp/stores';
  phone(`su 0 sh -c 'rm -rf ${there} && cp -R /data/data/${APP}/files/stores ${there} && chmod -R a+rwX ${there}'`);
  const copy = mkdtempSync(join(tmpdir(), 'grown-'));
  try {
    adb('pull', there, copy);
    return JSON.parse(execFileSync(reader, [copy], { encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 }));
  } finally {
    rmSync(copy, { recursive: true });
  }
}

export const heldByServices = async () => {
  const held = await Promise.all(PRODUCTS.map((product) => stack('/held', { product, email })));
  return Object.fromEntries(PRODUCTS.map((product, at) => [product, held[at].records]));
};

// The records that one side has and the other has not, each as often as it is missing.
function without(records, others) {
  const counts = new Map();
  for (const other of others) counts.set(other, (counts.get(other) ?? 0) + 1);

  return records.filter((record) => {
    const count = counts.get(record) ?? 0;
    counts.set(record, count - 1);
    return count <= 0;
  });
}

export const kinds = (records) => {
  const counts = new Map();
  for (const { t } of records.map((record) => JSON.parse(record))) counts.set(t, (counts.get(t) ?? 0) + 1);
  return [...counts].map(([kind, count]) => `${count} ${kind}`).join(', ') || 'none';
};

// Each product of the phone beside the same of the services.
export async function compare(reader) {
  const stores = await storesOnPhone(reader);
  const held = await heldByServices();

  return PRODUCTS.map((product) => {
    const { records, unsent, notices } = stores[product];
    const missing = without(held[product], records);
    const strange = without(records, held[product]);
    const isWhole = held[product].length > 0 && missing.length + strange.length + unsent.length + notices.length === 0;
    return { product, isWhole, held: held[product], missing, strange, unsent, notices };
  });
}
