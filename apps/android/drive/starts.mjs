// Whether one version of the app opens slower than another. All of them stand on one emulator, each signed in to an account that
// holds nothing, and are started from the icon taking turns, for two emulators on two machines lie further apart than most
// changes do (android.md §11.5). It tells how long each took, and nothing is judged: whoever asked reads it.
//
//   node drive/starts.mjs --abi x86_64 <apk> <apk> …
//
// Android keeps two versions side by side where each has an application id of its own: the app's, a dot and the name of its
// file. Pictures of what each came to lie in build/drive afterwards.

import { basename } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';

import { Account, CODE, USER } from './account.mjs';
import { coldStart } from './cold-start.mjs';
import { adb, allHolds, APP, install, isEmulator, meetPhone, open, OPTIONS, phone, within } from './phone.mjs';
import { Services, SERVICES_PORT } from './services.mjs';
import { ECHOES_ASKED, Walk } from './walk.mjs';

const STARTS = 22;
// The first starts of each, which find nothing of it in the phone's memory yet.
const LEFT_OUT = 2;

const { values: asked, positionals: apks } = parseArgs({ options: { abi: OPTIONS.abi }, allowPositionals: true });
if (apks.length < 2) throw new Error('name two versions or more, the oldest first');

const versions = apks.map((apk) => {
  const name = basename(apk, '.apk');
  return { name, apk, id: `${APP}.${name}`, page: `${APP}.${name}/${APP}.MainActivity`, starts: [] };
});

const account = new Account();
const walk = new Walk('starts');

// The products' records are with nobody. A sign-in to a phone that holds nothing is whole without them.
const services = new Services(null, (method, address, body) => {
  const [path] = address.split('?');
  const played = account.answer(method, path, body);
  if (played) return played;

  return path.includes('/v1/sync/') ? { status: 503, told: { error: 'unavailable' } } : null;
});

async function reachJournal({ name, apk, id, page }) {
  console.log(`\n${name}`);
  phone(`pm uninstall ${id} || true`);
  await install(apk);

  await open(page);
  await walk.tap('Skip');
  await walk.shows('Where to start?');
  await walk.enterAccount(USER.email, CODE);
  await walk.shows('Where to start?');
  await walk.tap('Journal');
  // The account keeps the answer, so the version after the first is not asked.
  if (await within(10_000, () => walk.find(ECHOES_ASKED))) await walk.leaveEchoesOff();
  await walk.keepPicture(name);
  phone(`am force-stop ${id}`);
}

async function takeTurns() {
  for (let turn = 0; turn < STARTS; turn += 1) {
    for (const { id, page, starts } of versions) {
      const start = await coldStart(page);
      phone(`am force-stop ${id}`);
      await sleep(1_000);
      if (turn >= LEFT_OUT) starts.push(start);
    }
  }
}

const inOrder = (times) => times.toSorted((one, other) => one - other);
const middle = (times) => inOrder(times)[Math.floor(times.length / 2)];

function spread(times) {
  const ordered = inOrder(times);
  const quarter = Math.floor(ordered.length / 4);
  const half = `half of them ${ordered[quarter]} to ${ordered.at(-1 - quarter)}`;
  return `${middle(times)} ms, ${half}, all ${ordered[0]} to ${ordered.at(-1)}`;
}

// Two starts of one turn stand next to each other, whatever the machine does meanwhile, so each is held against its neighbour.
function tellBeside(first, version, what) {
  const further = version.starts.map((start, turn) => start[what] - first.starts[turn][what]);
  const slower = further.filter((ms) => ms > 0).length;
  const often = `slower in ${slower} of ${further.length} turns`;
  console.log(`         ${version.name} beside ${first.name}: ${middle(further)} ms in the middle, and ${often}`);
}

function tell() {
  const [first, ...others] = versions;
  for (const [what, words] of [['picture', 'the first picture'], ['room', 'the empty Journal']]) {
    console.log(`\nFrom the icon to ${words}`);
    for (const { name, starts } of versions) {
      const times = starts.map((start) => start[what]);
      console.log(`         ${name}: ${spread(times)}`);
      console.log(`         turn by turn: ${times.join(' ')}`);
    }
    for (const version of others) tellBeside(first, version, what);
  }
}

meetPhone(asked);
if (!isEmulator()) throw new Error('this drive leaves a copy of the app for each version, so it goes on an emulator alone');
await services.listen();
adb('reverse', `tcp:${SERVICES_PORT}`, `tcp:${SERVICES_PORT}`);

try {
  await walk.run(async () => {
    for (const version of versions) await reachJournal(version);
    await takeTurns();
    tell();
  }, () => services.told);
} finally {
  adb('reverse', '--remove', `tcp:${SERVICES_PORT}`);
  services.close();
}

process.exit(allHolds() ? 0 : 1);
