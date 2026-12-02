// Writes oldStores.json: what the last old bundle left in a browser for each scene the carry-over is tested from, written
// by that bundle's own code (`bearImportedTree`, `SyncSession`, `WorkspaceStore`) and read back from its IndexedDB
// database and localStorage. It runs only beside the old bundle's code, which the commit after its own deletes; the file
// it wrote is the fixture from then on.

import { writeFileSync } from 'node:fs';
import { IDBFactory } from 'fake-indexeddb';
import { DEFAULT_KINDS } from '../../../../../src/products/roadmap/model/Legend.js';
import { addLink, addSubtask, emptyWorkspace, setNote, toggleSubtask } from '../../../../../src/products/roadmap/model/NodeWorkspace.js';
import { WorkspaceStore } from '../../../../../src/products/roadmap/persistence/WorkspaceStore.js';
import { bearImportedTree } from '../../../../../src/products/roadmap/sync/localTrees.js';
import { SyncSession } from '../../../../../src/products/roadmap/sync/SyncSession.js';

const SERVER_AT = '1700000000000:0:server';

// A browser that ran only the old bundle: its storage and an IndexedDB of its own, as the page's globals.
function browser() {
  const storage = {};
  Object.defineProperties(storage, {
    getItem: { value: (key) => (Object.hasOwn(storage, key) ? storage[key] : null) },
    setItem: { value: (key, value) => { storage[key] = String(value); } },
    removeItem: { value: (key) => { delete storage[key]; } },
    key: { value: (index) => Object.keys(storage)[index] ?? null },
    length: { get: () => Object.keys(storage).length },
  });
  const listening = { addEventListener() {}, removeEventListener() {} };
  const page = { indexedDB: new IDBFactory(), window: { localStorage: storage, ...listening }, localStorage: storage, document: { visibilityState: 'visible', ...listening },
    WebSocket: class { constructor() { this.readyState = 0; } addEventListener() {} send() {} close() { this.readyState = 3; } },
    fetch: async () => { throw new TypeError('the old bundle runs offline'); } };
  for (const [key, value] of Object.entries(page)) Object.defineProperty(globalThis, key, { configurable: true, writable: true, value });
  return storage;
}

// Everything the browser holds now: each roadmap's record of the old sync database, and every localStorage key.
async function snapshot(storage, id) {
  const database = await new Promise((done, fail) => {
    const request = indexedDB.open('windmill-sync');
    request.onsuccess = () => done(request.result);
    request.onerror = () => fail(request.error);
  });
  const all = (method) => new Promise((done, fail) => {
    const request = database.transaction('trees').objectStore('trees')[method]();
    request.onsuccess = () => done(request.result);
    request.onerror = () => fail(request.error);
  });
  const [keys, values] = [await all('getAllKeys'), await all('getAll')];
  database.close();
  const records = keys.map((key, index) => [key, values[index]]);
  if (JSON.stringify(JSON.parse(JSON.stringify(records))) !== JSON.stringify(records)) throw new Error('a record does not survive JSON');
  return { id, records, storage: { ...storage } };
}

// A roadmap planted with nobody signed in (or under `owner`) from a paste of `nodes`.
function planted(title, nodes, owner = null) {
  globalThis.window.wmDeviceConfirmation = { owner };
  return bearImportedTree({ title, kinds: DEFAULT_KINDS, nodes });
}

// The old room on `tree`, opened, changed by `change` and saved.
async function inRoom(tree, title, change) {
  const room = new SyncSession({ treeId: tree, title });
  await room.start();
  change(room);
  await room.persistNow();
  room.close();
}

// The old room's graft of a roadmap the server keeps, as the old server sent it, with no marks.
function grafted(room, title, nodes, edges) {
  room.receiveState({ t: 'subgraph', intent: 'graft', seq: 4, reach: 'writer', title: { v: title, at: SERVER_AT },
    nodes: nodes.map(([id, label, order], index) => ({ id, createdAt: SERVER_AT, label, labelAt: SERVER_AT, order: order ?? `a${index}`, orderAt: SERVER_AT })),
    edges: edges.map(([from, to]) => ({ from, to, addedAt: SERVER_AT })),
    kinds: DEFAULT_KINDS.map((kind, rank) => ({ id: kind.id, createdAt: SERVER_AT, hue: kind.hue, hueAt: SERVER_AT, label: kind.label, labelAt: SERVER_AT,
      description: kind.description, descriptionAt: SERVER_AT, rank, rankAt: SERVER_AT })) });
  room.receiveProgressGraft({ marks: [] });
}

const SAIL = [
  { id: 'wind', label: 'Read the wind', color: 'olive', prerequisites: [] },
  { id: 'dock', label: 'Leave the dock', color: 'terracotta', prerequisites: ['wind'], description: 'Quietly, at slack water' },
  { id: 'solo', label: 'Sail solo', color: 'gold', prerequisites: ['dock'] },
];

// Learn to sail as the old bundle kept it: planted, its first step marked in its room, a workspace on two steps, and a mark
// left undrained from before roadmap's own sync.
async function sail(owner = null) {
  const id = await planted('Learn to sail', SAIL, owner);
  await inRoom(id, 'Learn to sail', (room) => room.markProgress(['wind'], 'complete'));
  let wind = addSubtask(addSubtask(emptyWorkspace(), 'Check the forecast'), 'Watch the flags');
  wind = toggleSubtask(wind, wind.subtasks[0].id);
  wind = setNote(addLink(wind, 'www.example.org/wind'), 'Gusts come in from the left.');
  new WorkspaceStore().save(id, { wind, solo: addSubtask(emptyWorkspace(), 'x'.repeat(300)) });
  globalThis.window.localStorage.setItem(`windmill:progress:${id}`, JSON.stringify({ completed: ['dock'], completedAt: { dock: 1_700_000_000_000 } }));
  return id;
}

// The old room on a roadmap of `owner`'s the server keeps, then changes made offline and never sent: a rename, a new step
// after the second, a deleted step, a mark and a subtask on the first.
async function editedOffline(tree, title, owner, [grip, stroke, turn], labels) {
  globalThis.window.wmDeviceConfirmation = { owner };
  await inRoom(tree, title, (room) => {
    grafted(room, title, [[grip, labels[0]], [stroke, labels[1]], [turn, labels[2]]], [[grip, stroke]]);
    room.dispatch({ kind: 'RenameNode', id: grip, label: 'Grip the oars lightly' });
    room.dispatch({ kind: 'CreateNode', id: 'mile', label: 'Row a mile', prerequisites: [stroke] });
    room.dispatch({ kind: 'DeleteNode', id: turn });
    room.markProgress([stroke], 'complete');
  });
  new WorkspaceStore().save(tree, { [grip]: addSubtask(emptyWorkspace(), 'Loosen the wrists') });
}

// Each scene in a browser of its own: `capture(storage, keep)` writes it and keeps each snapshot it names.
const SCENES = {
  async sail(storage, keep) {
    const id = await sail();
    keep('sail', await snapshot(storage, id));
    await inRoom(id, 'Learn to sail', (room) => room.dispatch({ kind: 'RenameNode', id: 'solo', label: 'Sail alone' }));
    keep('sail-renamed-by-an-old-tab', await snapshot(storage, id));
  },
  async sailOfA(storage, keep) {
    keep('sail-of-A', await snapshot(storage, await sail('A')));
  },
  // The old bundle's claim of Learn to sail, cut short once the server had answered it: its session took the server's
  // graft of the roadmap the claim created, its title and genesis legend, and sent nothing the server confirmed.
  async sailClaimAnswered(storage, keep) {
    const id = await sail();
    await inRoom(id, 'Learn to sail', (room) => room.receiveState({ t: 'subgraph', intent: 'graft', seq: 1, reach: 'writer', title: { v: 'Learn to sail', at: SERVER_AT },
      nodes: [], edges: [], kinds: DEFAULT_KINDS.map((kind, rank) => ({ id: kind.id, createdAt: SERVER_AT, hue: kind.hue, hueAt: SERVER_AT, label: kind.label,
        labelAt: SERVER_AT, description: kind.description, descriptionAt: SERVER_AT, rank, rankAt: SERVER_AT })) }));
    keep('sail-claim-answered', await snapshot(storage, id));
  },
  // Learn to sail, and Learn to row planted after it with nobody signed in, one step of which opens Learn to sail.
  async sailAndRow(storage, keep) {
    const sailed = await sail();
    const row = await planted('Learn to row', [{ id: 'sea', label: 'Row out to sea', color: 'olive', prerequisites: [] }]);
    await inRoom(row, 'Learn to row', (room) => room.dispatch({ kind: 'SetNodeTree', id: 'sea', opens: sailed }));
    keep('sail-and-row-pointing-at-it', { ...await snapshot(storage, sailed), row });
  },
  // A roadmap the server keeps, its ids stood in for by `t_00000000000fa001` and `grip-step`, `stroke-step`, `turn-step`,
  // for the test to name as the server minted them.
  async rowEditedOffline(storage, keep) {
    await editedOffline('t_00000000000fa001', 'Learn to row', 'A', ['grip-step', 'stroke-step', 'turn-step'], ['Grip the oars', 'Pull a stroke', 'Turn the boat']);
    keep('row-edited-offline-by-A', await snapshot(storage, 't_00000000000fa001'));
  },
  async knitOfA(storage, keep) {
    const id = await planted('Learn to knit', [{ id: 'cast', label: 'Cast on', color: 'olive', prerequisites: [] }], 'A');
    keep('knit-made-while-A-was-signed-in', await snapshot(storage, id));
  },
  // Learn to sail with no marks and no workspace.
  async sailBare(storage, keep) {
    const id = await planted('Learn to sail', [
      { id: 'wind', label: 'Read the wind', color: 'olive', prerequisites: [] },
      { id: 'dock', label: 'Leave the dock', color: 'terracotta', prerequisites: ['wind'] },
    ]);
    keep('sail-bare', await snapshot(storage, id));
  },
  // A roadmap of 300 steps in a chain.
  async big(storage, keep) {
    const nodes = Array.from({ length: 300 }, (_, index) => ({ id: `s${index}`, label: `Step ${index}`, color: 'olive', prerequisites: index ? [`s${index - 1}`] : [] }));
    keep('big', await snapshot(storage, await planted('Big', nodes)));
  },
  // The roadmaps of accounts A and B the server keeps, each changed offline, under the ids the tests name.
  async accounts(storage, keep) {
    const steps = ['grip', 'stroke', 'turn'];
    for (const [tree, title, owner, name] of [['t_00000000000000a1', 'Learn to row', 'A', 'row-a1-of-A'], ['t_00000000000000a2', 'Learn to dive', 'A', 'dive-a2-of-A'],
      ['t_00000000000000b1', 'Learn to knit', 'B', 'knit-b1-of-B']]) {
      browser();
      const own = globalThis.localStorage;
      await editedOffline(tree, title, owner, steps, steps);
      keep(name, await snapshot(own, tree));
      if (tree !== 't_00000000000000a2') continue;
      await inRoom(tree, title, (room) => room.dispatch({ kind: 'RenameNode', id: 'stroke', label: 'Kick slowly' }));
      keep('dive-a2-renamed-by-an-old-tab', await snapshot(own, tree));
    }
  },
  // A one-step roadmap planted with nobody signed in, once under each title.
  async windOnly(storage, keep) {
    for (const title of ['Learn to sail', 'Learn to swim', 'Learn to dive']) {
      browser();
      const own = globalThis.localStorage;
      const id = await planted(title, [{ id: 'wind', label: 'Read the wind', color: 'olive', prerequisites: [] }]);
      const name = title.toLowerCase().replaceAll(' ', '-');
      keep(`${name}-one-step`, await snapshot(own, id));
      if (title !== 'Learn to swim') continue;
      await inRoom(id, title, (room) => room.dispatch({ kind: 'RenameNode', id: 'wind', label: 'Float on your back' }));
      keep('learn-to-swim-one-step-renamed-by-an-old-tab', await snapshot(own, id));
    }
  },
  // The replica e2e's: Learn to swim planted signed out, its first step marked, a workspace on it and a mark left undrained
  // on the second; and Learn to dive of an account the server keeps, its ids stood in for by `t_00000000000fd001`,
  // `breathe-step`, `sink-step` and the account `account-of-the-diver`, changed offline.
  async e2e(storage, keep) {
    const id = await planted('Learn to swim', [
      { id: 'float', label: 'Float on your back', color: 'olive', prerequisites: [] },
      { id: 'kick', label: 'Kick from the hips', color: 'terracotta', prerequisites: ['float'] },
    ]);
    await inRoom(id, 'Learn to swim', (room) => room.markProgress(['float'], 'complete'));
    new WorkspaceStore().save(id, { float: setNote(addSubtask(emptyWorkspace(), 'Relax the neck'), 'Breathe out through the nose.') });
    globalThis.window.localStorage.setItem(`windmill:progress:${id}`, JSON.stringify({ completed: ['kick'], completedAt: { kick: 1_700_000_000_000 } }));
    keep('e2e-swim-made-signed-out', await snapshot(storage, id));

    browser();
    const own = globalThis.localStorage;
    const tree = 't_00000000000fd001';
    globalThis.window.wmDeviceConfirmation = { owner: 'account-of-the-diver' };
    await inRoom(tree, 'Learn to dive', (room) => {
      grafted(room, 'Learn to dive', [['breathe-step', 'Breathe in', 'a0'], ['sink-step', 'Sink down', 'a0']], [['breathe-step', 'sink-step']]);
      room.dispatch({ kind: 'RenameNode', id: 'breathe-step', label: 'Breathe in slowly' });
      room.dispatch({ kind: 'CreateNode', id: 'hold', label: 'Hold your breath', prerequisites: ['breathe-step'] });
      room.markProgress(['breathe-step'], 'complete');
    });
    new WorkspaceStore().save(tree, { 'breathe-step': addSubtask(emptyWorkspace(), 'Count to four') });
    keep('e2e-dive-edited-offline', await snapshot(own, tree));
  },
};

const fixtures = {};
for (const capture of Object.values(SCENES)) {
  const storage = browser();
  await capture(storage, (name, value) => { fixtures[name] = value; });
}
const out = new URL('./oldStores.json', import.meta.url);
const lines = Object.entries(fixtures).map(([name, value]) => `  ${JSON.stringify(name)}: ${JSON.stringify(value)}`);
writeFileSync(out, `{\n "capturedFrom": "the old bundle at 65698fb15",\n "fixtures": {\n${lines.join(',\n')}\n }\n}\n`);
console.log(`wrote ${Object.keys(fixtures).length} fixtures to ${out.pathname}`);
