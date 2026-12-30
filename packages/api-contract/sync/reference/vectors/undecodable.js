// refusal/undecodable.json (§2.5 A stored row that does not decode): a row the server gives again takes its scope with
// it, and a row nothing else holds stops the store's engine. Each device is a reachable one with one stored row
// replaced by a body its type does not read.

import { freshMeta } from '../client/replica.js';
import { row, st } from './fixtures.js';
import { runSteps, settle, stepsVector } from './steps.js';

const REPLICA = 'rp_00000000000000000000000000000001';
const DORMANT = 'rp_000000000000000000000000000000b1';
const TREE = 'tree/b_00000001';
const CARDS = [1, 2].map((k) => row({ t: 'card', id: `card000${k}`, life: ['alive', st(1000 + k)], born: st(1000 + k), f: { title: [`Card ${k}`, st(1000 + k)] }, seq: k }));
const BOARD = row({ t: 'board', id: 'b_00000001', life: ['alive', st(900)], born: st(900), seq: 3 });
const TAG = row({ t: 'tag', id: 'elm', life: ['alive', st(1000)], born: st(1000), f: { label: ['Elm', st(1000)] }, seq: 1 });

const rename = (title, deviceNow, opts) => ({ op: 'commit', scope: 'self/probe', changes: [{ op: 'update', t: 'card', id: 'card0001', f: { title } }], ...(opts ? { opts } : {}), deviceNow });
const pull = (scopes, deviceNow) => ({ op: 'pull', scopes, deviceNow });
const view = (scope) => ({ op: 'view', scope, withHeld: true });

// A bound replica holding its product scope and one tree, after `steps`.
function replica(steps = []) {
  const device = settle({ active: REPLICA, replicas: [{ meta: freshMeta(REPLICA, 'bound', 'A'), confirmed: { 'self/probe': [...CARDS, BOARD], [TREE]: [TAG] } }] });
  return runSteps({ device, steps }).device.replicas[0];
}

const device = (stored, others = []) => ({ active: REPLICA, replicas: [stored, ...others] });

export function files() {
  const unread = { t: 'card', id: 'card0002', born: 'not a stamp', seq: 2 };
  const withConfirmed = (stored) => ({ ...stored, confirmed: { ...stored.confirmed, 'self/probe': [CARDS[0], unread, BOARD] } });
  const withEntry = (stored, entry) => ({ ...stored, outbox: [{ ...stored.outbox[0], ...entry }] });
  const dormant = { ...withEntry(replica([rename('Kept', 5000)]), { stamp: 'not a stamp' }), meta: { ...freshMeta(DORMANT, 'dormant', 'B') }, confirmed: {}, cursors: {} };
  const act = { op: 'commitAct', deviceNow: 5000, segments: [{ scope: 'self/probe', changes: [{ op: 'update', t: 'card', id: 'card0001', f: { title: 'Act' } }] }],
    opts: { undo: { version: 1, segments: [{ index: 0, recipes: [{ kind: 'fields', restoreCommand: 'probe.restore', targets: [{ target: { scope: 'self/probe', t: 'card', id: 'card0001', slot: { kind: 'field', name: 'title' } } }] }] }] } } };
  const journaled = replica([act]);
  return {
    'refusal/undecodable.json': [
      stepsVector('a confirmed row that does not decode takes its scope with it: the transaction that reads it forgets the scope, the pull asks for it from nothing, and the scopes beside it stand', {
        device: device(withConfirmed(replica())),
        steps: [pull(['self/probe', TREE], 6000), view('self/probe'), view(TREE)],
      }),
      stepsVector('a staged row that does not decode forgets its scope the same way, the confirmed rows it was to replace with it', {
        device: device({ ...replica(), staging: { [TREE]: { digest: '0'.repeat(64), rows: [{ t: 'tag', id: 'oak', life: ['alive', 'not a stamp'], seq: 2 }] } } }),
        steps: [pull([TREE], 6000), view(TREE)],
      }),
      stepsVector('a spent id that does not decode forgets its scope', {
        device: device({ ...replica(), spentIds: { [TREE]: [{ t: 'tag', id: 'oak', born: 'not a stamp', seq: 2 }] } }),
        steps: [pull([TREE], 6000)],
      }),
      stepsVector('a cursor record that does not decode forgets its scope', {
        device: device({ ...replica(), cursors: { ...replica().cursors, [TREE]: { cursor: 7, digest: replica().cursors[TREE].digest, booted: true } } }),
        steps: [pull([TREE], 6000)],
      }),
      stepsVector('unsent work of a forgotten scope stays: its entries wait in the outbox, are drawn over nothing, and are sent', {
        device: device(withConfirmed(replica([rename('Unsent', 5000)]))),
        steps: [pull(['self/probe'], 6000), view('self/probe'), { op: 'push', deviceNow: 6001 }],
      }),
      stepsVector('an outbox entry that does not decode stops the store\'s engine: every step answers the table\'s name, and nothing is written, sent or dropped', {
        device: device(withEntry(replica([rename('Unsent', 5000)]), { stamp: 'not a stamp' })),
        steps: [{ op: 'push', deviceNow: 6000 }, rename('Later', 6001), pull(['self/probe'], 6002), view('self/probe')],
      }),
      stepsVector('a replica\'s meta that does not decode stops the engine too', {
        device: device({ ...replica(), meta: { ...replica().meta, nextN: 'seven' } }),
        steps: [rename('Later', 6000)],
      }),
      stepsVector('a reversible act of a version this build does not read stops the engine: its journal is not dropped', {
        device: device({ ...journaled, journal: journaled.journal.map((stored) => ({ ...stored, version: 2 })) }),
        steps: [{ op: 'requestInverse', actId: journaled.journal[0].actId, deviceNow: 6000 }],
      }),
      stepsVector('a dormant replica\'s entry that does not decode stops the whole store, the active replica with it', {
        device: device(replica(), [dormant]),
        steps: [rename('Later', 6000)],
      }),
    ],
  };
}
