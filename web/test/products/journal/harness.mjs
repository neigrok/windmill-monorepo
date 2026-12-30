// The journal's browser, for the tests that need its engine. Named `.mjs`: the runner takes any `.js` under test/ as a test file.

import { JournalProduct } from '../../../../packages/api-contract/sync/reference/journal/product.js';
import { SCOPE } from '../../../src/products/journal/pages.js';
import { registry } from '../../../src/products/journal/registry.js';
import { Harness } from '../../platform/domain-kit/harness.js';
import { FakeTransport } from '../../platform/sync/fakes.js';
import { journal as engineRegistry } from '../../platform/sync/registries.js';

// The journal in a browser at noon of `day`, over the reference server: signed out, or signed in as `account` and holding all the
// account does.
export async function openJournal(t, { day, account = null }) {
  const phone = await Harness.open({ registry, product: new JournalProduct(), scope: SCOPE, start: Date.parse(`${day}T12:00:00Z`), anonymous: true });
  t.after(() => phone.close());
  if (account !== null) {
    await phone.signIn(account);
    await phone.sync();
  }
  return phone;
}

// The reference server the journal syncs with, which serves A.
export function journalServer() {
  const server = new FakeTransport({ registry: engineRegistry, product: new JournalProduct(), now: () => Date.now() });
  server.account = 'A';
  return server;
}

// The journal writes of `device` that wait to be sent, oldest first: the day, the words with the text they were typed over, and
// the fields beside them.
export function queuedPages(device) {
  return device.activeReplica.entries(SCOPE).flatMap(({ intent, baseTexts }) => intent.d
    .filter(({ t }) => t === 'page')
    .map(({ id, f = {}, x }) => ({ day: id, ...(x && { body: x.body.text, over: Object.values(baseTexts)[0] }),
      ...Object.fromEntries(Object.entries(f).map(([name, [value]]) => [name, value])) })));
}

// An account's page of `day` as its server holds it, `seq` its order among the account's.
export function accountPage(day, seq, text, { source = 'typed', mood = null, energy = null } = {}) {
  const stamp = `${seq}:0:srv`;
  return { t: 'page', id: day, seq, rc: 1, ru: seq, f: { mood: [mood, stamp], energy: [energy, stamp], source: [source, stamp] },
    x: { body: { text, rev: seq, merged: false } } };
}

// What the browser hands over as a download, each file as it was made.
export function downloads(t) {
  const files = [];
  t.mock.method(URL, 'createObjectURL', (blob) => { files.push(blob); return 'blob:journal'; });
  t.mock.method(URL, 'revokeObjectURL', () => {});
  const previous = globalThis.document;
  globalThis.document = { createElement: () => ({ click() {}, remove() {} }), body: { appendChild() {} } };
  t.after(() => { globalThis.document = previous; });
  return files;
}
