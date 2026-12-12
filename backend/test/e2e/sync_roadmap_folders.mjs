#!/usr/bin/env node
// Roadmap folders end to end (roadmap-on-the-engine.md §5): three browser engines, two of one account and one of another,
// driven by roadmap's domain on the kit, against windmill_server serving roadmap's scopes on :$PORT and a THROWAWAY
// Postgres. This script wipes every sync_* row of $WM_E2E_DB, and roadmap's engine rows with them.
// - The first browser makes two roadmaps, a subtree, and a folder with a guide, and files both roots in it. The account's
//   second browser draws the folder, both roots in it, the subtree under its root and in its folder, and the folder's
//   guide first among the subtree's guides; the other account, reading the public root, draws no folder and holds no
//   folder id.
// - Filing the subtree is refused as no root, and nothing is sent.
// - The first browser deletes the folder and Undoes inside the hold: the server holds what it held. Deleted again and
//   left to the hold's end, the server holds the folder and both roots dead, the subtree gone with its root.
// - Both browsers, out of touch, make "Work" and "work", and each files a roadmap in its own: both read one folder, the
//   one born first, holding both. The second settles them, and once the hold ends the server holds one present folder, every
//   root in it.
// - The second browser ungroups it: once the hold ends its roadmaps are in no folder on the first, and the server holds
//   the folder dead.
// - The server's log carries a `sync.admit` line for these writes and never a folder's name or guide, nor a roadmap's
//   title, guide or step.
// The output names checks and counts only, never a record id, a title, a name or a guide.
//
// Prereqs: npm ci --prefix web, psql "$WM_E2E_DB" -f db/schema.sql, and the server serving roadmap on it at debug, where
// each admission's own line is written, its output in one file:
//   DATABASE_URL="postgresql:///$WM_E2E_DB?host=/tmp" PORT=8096 WINDMILL_LOG_LEVEL=debug ./build/windmill_server > server.log 2>&1
// Run:  WM_E2E_DB=<database> PORT=8096 WM_E2E_SERVER_LOG=server.log node test/e2e/sync_roadmap_folders.mjs

import { execFileSync } from 'node:child_process';
import { createHash, randomBytes, randomInt, randomUUID } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { BrowserSyncEngine } from '../../../web/src/platform/sync/engine.js';
import { registry } from '../../../web/src/platform/sync/schema.js';
import { HttpTransport } from '../../../web/src/platform/sync/transport.js';
import { ActionRunner, EngineReplica } from '../../../web/src/platform/domain-kit/runner.js';
import { FixedZone } from '../../../web/src/platform/domain-kit/time.js';
import { Stamp } from '../../../packages/api-contract/sync/reference/core/stamp.js';
import { CreateFolder, DeleteFolder, FileRoadmap, Folder, SettleFolderTwins, UngroupFolder } from '../../../web/src/products/roadmap/domain/folders.js';
import { CreateRoadmap, CreateSubtree, Roadmap, SetVisibility, WriteRoadmap } from '../../../web/src/products/roadmap/domain/roadmaps.js';
import { RoadmapScopes } from '../../../web/src/products/roadmap/domain/roadmapRules.js';
import { HeldRoadmap, ReplicaRoadmap } from '../../../web/src/products/roadmap/room/ReplicaRoadmap.js';
import { FakeLocks, FakeTimers } from '../../../web/test/platform/sync/fakes.js';

const DEADLINE_MS = 180_000;
const REQUEST_MS = 10_000;
const HOLD_MS = 9_000;
const DB = process.env.WM_E2E_DB;
const PORT = Number(process.env.PORT);
const SERVER_LOG = process.env.WM_E2E_SERVER_LOG;
if (!DB || !Number.isInteger(PORT) || PORT < 1 || PORT > 65535 || !SERVER_LOG || process.argv.length > 2) {
  console.error('set WM_E2E_DB to a throwaway database, PORT to the server\'s port, and WM_E2E_SERVER_LOG to the file the server '
    + 'writes its output to; the script takes no arguments');
  process.exit(2);
}
setTimeout(() => {
  console.log(`Deadline exceeded after ${DEADLINE_MS / 1000} s`);
  process.exit(1);
}, DEADLINE_MS).unref();

const repo = fileURLToPath(new URL('../../../', import.meta.url));
const { IDBFactory, IDBKeyRange } = createRequire(`${repo}web/package.json`)('fake-indexeddb');
const base = `http://127.0.0.1:${PORT}`;
const results = { pass: 0, fail: 0 };
const check = (ok, label, detail) => {
  if (ok) results.pass++;
  else results.fail++;
  console.log(`  ${ok ? 'ok  ' : 'FAIL'} ${label}${ok ? '' : ` — ${detail}`}`);
};

// The words this script writes, which the server's log must never carry.
const WORDS = { work: 'Work', twin: 'work', guide: 'Ship one small thing each week', rootGuide: 'Practise before reading on',
  first: 'First roadmap', second: 'Second roadmap', third: 'Third roadmap', fourth: 'Fourth roadmap', step: 'Start here' };

// ── a clean engine, the two accounts and a session for each ───────────────────────────────────────────────────────
const psql = (sql) => execFileSync('psql', [DB, '-tAq', '-v', 'ON_ERROR_STOP=1', '-c', sql], { encoding: 'utf8', timeout: REQUEST_MS }).trim();
for (const table of ['sync_spent', 'sync_requests', 'sync_replicas', 'sync_scopes']) psql(`delete from ${table}`);
const OWNER = randomUUID();
const OTHER = randomUUID();
psql(`insert into users (id, email, name) values ('${OWNER}', 'sync-roadmap-folders-${OWNER}@example.com', 'Owner')`);
psql(`insert into users (id, email, name) values ('${OTHER}', 'sync-roadmap-folders-${OTHER}@example.com', 'Other')`);
const sessionOf = (account) => {
  const secret = randomBytes(24).toString('hex');
  psql(`insert into sessions (token_hash, user_id, expires_ms) values ('${createHash('sha256').update(secret).digest('hex')}', '${account}', ${Date.now() + 3_600_000})`);
  return secret;
};
const count = (sql) => Number(psql(sql));
const inList = (ids) => ids.map((id) => `'${id}'`).join(', ');
const logOffset = readFileSync(SERVER_LOG, 'utf8').length;

// ── a browser: its engine over HTTP, signed in as an account, and the kit's runner over it ───────────────────────
const failures = [];
const timers = new FakeTimers();
timers.time = Date.now();
async function browser(name, account) {
  const secret = sessionOf(account);
  const transport = new HttpTransport({ schema: registry.version, base, timers: globalThis,
    reading: () => ({ wall: timers.time, mono: timers.time, boot: name }),
    scopedCommands: [...registry.commands.values()].filter((command) => command.scopedEffects).map((command) => command.name),
    socket: () => ({ readyState: 0, close() { this.readyState = 3; } }),
    fetch: (url, options) => {
      const signal = options.signal ? AbortSignal.any([options.signal, AbortSignal.timeout(REQUEST_MS)]) : AbortSignal.timeout(REQUEST_MS);
      return fetch(url, { ...options, signal, headers: { ...options.headers, Authorization: `Bearer ${secret}` } });
    } });
  // The engine draws as a browser does, since the domain mints ids from it, and the device clock follows the wall clock,
  // so no stamp runs ahead of the server's skew bound.
  const engine = await BrowserSyncEngine.open({ indexedDB: new IDBFactory(), keyRange: IDBKeyRange, name, registry, transport, timers,
    draw: (bound) => randomInt(bound), now: () => timers.time, monotonic: () => timers.time, navigator: { onLine: true, locks: new FakeLocks() },
    document: null, window: null, telemetry: { limit: 100, event() {}, failure(operation) { failures.push(operation); } } });
  await engine.signIn(account);
  await engine.start();
  engine.observe(RoadmapScopes.account);
  const pending = () => engine.device.activeReplica.outbox.filter((entry) => ['ready', 'sent', 'held'].includes(entry.state));
  const round = async () => {
    for (let turn = 0; !engine.leader; turn++) {
      if (turn === 1000) throw new Error('the engine never became the leader');
      await new Promise((done) => setImmediate(done));
    }
    timers.time = Math.max(timers.time + 1, Date.now());
    engine.kick();
    await engine.send();
    engine.kickPull();
    await engine.pull();
  };
  const snapshot = (scope) => engine.observe(scope).getSnapshot();
  return {
    engine,
    pending,
    runner: new ActionRunner(new EngineReplica(engine), engine.registry, new FixedZone(0)),
    async settle() {
      for (let turn = 0; turn < 30 && pending().some((entry) => entry.state !== 'held'); turn++) await round();
      for (let turn = 0; turn < 5; turn++) await round();
    },
    // Every roadmap of the account's list, and `also`, opened as the room opens them.
    async open(also = []) {
      const listed = snapshot(RoadmapScopes.account).drawn.filter((record) => record.t === Roadmap.type).map((record) => String(record.id));
      for (const id of new Set([...listed, ...also])) await engine.subscribe(RoadmapScopes.tree(id));
      await this.settle();
    },
    // The account as the room reads it: the list's roadmaps and `also`, each with its tree scope and overlay, and the
    // list's folders.
    account(also = []) {
      const list = snapshot(RoadmapScopes.account);
      const listed = new Map(list.drawn.filter((record) => record.t === Roadmap.type).map((record) => [String(record.id), record]));
      const made = engine.readDeviceRows('roadmap');
      const whole = (scope) => scope.firstPullComplete && scope.loaded;
      const held = [...new Set([...listed.keys(), ...also])].map((id) => {
        const tree = snapshot(RoadmapScopes.tree(id));
        const overlay = snapshot(RoadmapScopes.overlay(id));
        const record = listed.get(id) ?? null;
        return new HeldRoadmap({ id, record, tree: tree.drawn, stored: tree.stored, overlay: overlay.drawn, queued: overlay.pending,
          read: record === null ? whole(tree) : whole(tree) && whole(overlay), made: Object.hasOwn(made, RoadmapScopes.made(id)) });
      });
      return new ReplicaRoadmap(engine.registry, null, held,
        { listRead: whole(list), folders: list.drawn.filter((record) => record.t === Folder.type) }).account;
    },
  };
}

// The hold ends on the wall clock: the devices' clock catches up with it, and each engine releases what it held.
const holdEnds = async (releaseAt) => {
  await new Promise((done) => setTimeout(done, Math.max(0, releaseAt - Date.now()) + 50));
  timers.advance(Math.max(0, Date.now() - timers.time));
  for (let turn = 0; turn < 20; turn++) await new Promise((done) => setImmediate(done));
};
const kinds = (...outcomes) => outcomes.map((outcome) => outcome.kind).join(',');
const serverHolds = () => psql(`select coalesce(string_agg(id || ':' || life || ':' || coalesce(folder, '-'), ',' order by id), '') from roadmap_trees`)
  + '|' + psql(`select coalesce(string_agg(id || ':' || life || ':' || seq, ',' order by id), '') from roadmap_folders`);

const first = await browser('folders-first', OWNER);
const second = await browser('folders-second', OWNER);
const other = await browser('folders-other', OTHER);
try {
  // ── a folder with a guide, two roots in it, and a subtree under one ──────────────────────────────────────────────
  const one = await first.runner.runAct(new CreateRoadmap(WORDS.first, { steps: [{ key: 'start', label: WORDS.step }], links: [] }));
  const two = await first.runner.runAct(new CreateRoadmap(WORDS.second, { steps: [{ key: 'start', label: WORDS.step }], links: [] }));
  const rootOne = String(one.result?.tree);
  const rootTwo = String(two.result?.tree);
  const sub = await first.runner.runAct(new CreateSubtree(rootOne, String(one.result?.steps?.start)));
  const subtree = String(sub.result?.subtree);
  const guided = await first.runner.runAct(new WriteRoadmap(rootOne, { guide: WORDS.rootGuide }));
  const shown = await first.runner.runAct(new SetVisibility(rootOne, 'public'));
  const made = await first.runner.runAct(new CreateFolder(WORDS.work, WORDS.guide));
  const work = String(made.result);
  const filed = [await first.runner.runAct(new FileRoadmap(rootOne, work)), await first.runner.runAct(new FileRoadmap(rootTwo, work))];
  await first.settle();
  check([one, two, sub, guided, shown, made, ...filed].every((outcome) => outcome.kind === 'committed'),
    'the first browser makes two roadmaps, a subtree, a folder with a guide, and files both roots', kinds(one, two, sub, guided, shown, made, ...filed));
  check(count(`select count(*) from roadmap_folders where id = '${work}' and life = 'alive'`) === 1
    && count(`select count(*) from roadmap_trees where id in (${inList([rootOne, rootTwo])}) and folder = '${work}'`) === 2,
  'the server holds the folder and both roots filed in it', 'another count');

  await second.settle();
  await second.open([subtree]);
  const drawn = second.account();
  const listed = drawn.folders();
  const guides = drawn.guides(subtree);
  check(listed.length === 1 && listed[0].id === work && listed[0].name === WORDS.work && listed[0].guide === WORDS.guide
    && [...listed[0].roadmaps].sort().join() === [rootOne, rootTwo].sort().join(),
  'the account\'s second browser draws the folder, its name and guide, and both roots in it', `${listed.length} folders`);
  check(drawn.locate(subtree).standing === 'standing' && drawn.locate(subtree).place?.root === rootOne && drawn.folderOf(subtree) === work,
    'and the subtree under its root, in its root\'s folder', drawn.locate(subtree).standing);
  check(guides.length === 2 && guides[0].folder === work && guides[0].text === WORDS.guide && guides[1].tree === rootOne && guides[1].text === WORDS.rootGuide,
    'the folder\'s guide comes first among the subtree\'s guides, before its root\'s', `${guides.length} guides`);

  await other.settle();
  await other.open([rootOne]);
  const theirs = other.account([rootOne]);
  const held = JSON.stringify(other.engine.device.activeReplica.toJSON());
  check(theirs.locate(rootOne).standing === 'standing' && theirs.folders().length === 0 && theirs.folderOf(rootOne) === null
    && theirs.guides(rootOne).every((guide) => !('folder' in guide)) && !/f_[0-9a-f]{16}/.test(held)
    && !held.includes(WORDS.guide) && !other.engine.device.activeReplica.confirmedRows(RoadmapScopes.account).some((row) => row.t === Folder.type),
  'the other account reads the public root and draws no folder of it, its guide, or any folder id', 'it holds one');

  // ── a subtree files nowhere ─────────────────────────────────────────────────────────────────────────────────────
  const refused = await first.runner.runAct(new FileRoadmap(subtree, work));
  check(refused.kind === 'refused' && refused.refusal.kind === 'notARoot' && refused.refusal.refused.code === 'not-a-root' && first.pending().length === 0,
    'filing the subtree is refused not-a-root, and nothing is queued', refused.kind);
  await first.settle();
  check(count(`select count(*) from roadmap_trees where id = '${subtree}' and folder is not null`) === 0, 'and the server files no subtree', 'it does');

  // ── a folder's delete, undone in its hold, then let stand ──────────────────────────────────────────────────────
  const before = serverHolds();
  const deleting = await first.runner.runAct(new DeleteFolder(work));
  const cancelled = deleting.kind === 'committed' && await first.runner.cancelHeld(deleting.receipt.gestureId);
  await first.settle();
  check(deleting.kind === 'committed' && deleting.receipt.releaseAt !== null && cancelled === true && serverHolds() === before
    && first.account().folders().length === 1,
  'the folder\'s delete is held, and an Undo inside the hold leaves the server and the list as they were', kinds(deleting));
  const deleted = await first.runner.runAct(new DeleteFolder(work));
  await first.settle();
  check(deleted.kind === 'committed' && count(`select count(*) from roadmap_folders where id = '${work}' and life = 'alive'`) === 1,
    'deleted again, the server still holds the folder while the hold lasts', kinds(deleted));
  await holdEnds(deleted.receipt.releaseAt);
  await first.settle();
  check(count(`select count(*) from roadmap_folders where id = '${work}' and life = 'dead'`) === 1
    && count(`select count(*) from roadmap_trees where id in (${inList([rootOne, rootTwo, subtree])}) and life = 'dead'`) === 3,
  'once the hold ends, the server holds the folder and both roots dead, and the subtree gone with its root', 'another count');

  // ── twins made out of touch read as one folder, and a settle leaves one ────────────────────────────────────────
  const three = await first.runner.runAct(new CreateRoadmap(WORDS.third));
  const four = await first.runner.runAct(new CreateRoadmap(WORDS.fourth));
  const rootThree = String(three.result?.tree);
  const rootFour = String(four.result?.tree);
  await first.settle();
  await second.settle();
  await second.open();
  const upper = await first.runner.runAct(new CreateFolder(WORDS.work));
  const lower = await second.runner.runAct(new CreateFolder(WORDS.twin));
  const intoUpper = await first.runner.runAct(new FileRoadmap(rootThree, String(upper.result)));
  const intoLower = await second.runner.runAct(new FileRoadmap(rootFour, String(lower.result)));
  check([three, four, upper, lower, intoUpper, intoLower].every((outcome) => outcome.kind === 'committed'),
    'out of touch, each browser makes the same folder name in other capitals and files a roadmap in its own', kinds(three, four, upper, lower, intoUpper, intoLower));
  await first.settle();
  await second.settle();
  await first.settle();
  const born = new Map(psql(`select id || ' ' || born from roadmap_folders where id in (${inList([String(upper.result), String(lower.result)])})`)
    .split('\n').map((line) => line.split(' ')));
  const elder = { result: [String(upper.result), String(lower.result)].sort((a, b) => Stamp.compare(born.get(a), born.get(b)))[0] };
  const together = [first.account().folders(), second.account().folders()];
  check(born.size === 2 && together.every((folders) => folders.length === 1 && folders[0].id === elder.result
    && [...folders[0].roadmaps].sort().join() === [rootThree, rootFour].sort().join()),
  'on both browsers they read as one folder, the one born first, holding both roadmaps', together.map((folders) => folders.length).join(','));
  const settled = await second.runner.runAct(new SettleFolderTwins());
  await second.settle();
  check(settled.kind === 'committed' && count(`select count(*) from roadmap_folders where life = 'alive'`) === 2,
    'the second browser settles them, and the server holds both while the hold lasts', kinds(settled));
  await holdEnds(settled.receipt.releaseAt);
  await second.settle();
  await first.settle();
  check(count(`select count(*) from roadmap_folders where life = 'alive'`) === 1
    && count(`select count(*) from roadmap_folders where id = '${elder.result}' and life = 'alive'`) === 1
    && count(`select count(*) from roadmap_trees where (parent is null or parent = 'null'::jsonb) and life = 'alive'`) === 2
    && count(`select count(*) from roadmap_trees where (parent is null or parent = 'null'::jsonb) and life = 'alive' and folder = '${elder.result}'`) === 2,
  'once the hold ends, the server holds one present folder, the elder, and every root in it', 'another count');

  // ── a folder ungrouped ─────────────────────────────────────────────────────────────────────────────────────────
  const ungrouped = await second.runner.runAct(new UngroupFolder(String(elder.result)));
  await second.settle();
  await holdEnds(ungrouped.kind === 'committed' ? ungrouped.receipt.releaseAt : Date.now());
  await second.settle();
  await first.settle();
  const after = first.account();
  check(ungrouped.kind === 'committed' && after.folders().length === 0 && after.folderOf(rootThree) === null && after.folderOf(rootFour) === null
    && after.list().length === 2,
  'the second browser ungroups the folder: once the hold ends its roadmaps are in no folder on the first, and both still listed', kinds(ungrouped));
  check(count(`select count(*) from roadmap_folders where id = '${elder.result}' and life = 'dead'`) === 1,
    'and the server holds the folder dead', 'it is alive');

  // ── what Postgres holds, in counts ─────────────────────────────────────────────────────────────────────────────
  const folderRows = `${count(`select count(*) from roadmap_folders`)} folders, ${count(`select count(*) from roadmap_folders where life = 'alive'`)} present`;
  const treeRows = `${count(`select count(*) from roadmap_trees where life = 'alive'`)} present roadmaps, `
    + `${count(`select count(*) from roadmap_trees where life = 'alive' and folder is not null`)} of them naming a folder`;
  check(folderRows === '3 folders, 0 present' && treeRows === '2 present roadmaps, 2 of them naming a folder',
    `Postgres holds ${folderRows}, and ${treeRows} (a dead one, read as none)`, `${folderRows}; ${treeRows}`);

  // ── what the server's log carries ──────────────────────────────────────────────────────────────────────────────
  const log = readFileSync(SERVER_LOG, 'utf8').slice(logOffset);
  const admits = log.split('\n').filter((line) => line.includes('"operation":"sync.admit"') && line.includes('"product":"roadmap"')).length;
  const said = Object.values(WORDS).filter((words) => new RegExp(`\\b${words}\\b`).test(log)).length;
  check(admits > 0, `the server's log carries ${admits} roadmap sync.admit lines`, 'none');
  check(said === 0, 'and never a folder\'s name, a guide, or a roadmap\'s title, guide or step', `${said} of the ${Object.keys(WORDS).length} words appear`);

  check(failures.length === 0, 'the engines report no failure', `failures ${[...new Set(failures)].sort().join(',')}`);
} catch (error) {
  check(false, 'the run completes', error instanceof Error ? `${error.constructor.name} ${error.stack?.split('\n')[1]?.trim() ?? ''}` : 'a thrown value');
} finally {
  for (const phone of [first, second, other]) phone.engine.close();
}
console.log(`\n${results.pass} passed, ${results.fail} failed`);
process.exit(results.fail ? 1 : 0);
