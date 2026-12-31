// Puts a new version of the app over an old one on a phone that holds a year of work, on an emulator, over our own services,
// and says where anything stands otherwise than it should: a person signs in on the version before and gets all of it; they
// write in each room, and again where no service can be reached; the new version comes over that, sends what was not sent,
// and holds every record as the services do. The records are compared one by one, and never by a look at the screen.
//
//   python3 tools/release-e2e/release_stack.py --scratch <folder> --workouts 300 --command-file <this command as a JSON array>
//   node apps/android/drive/grown.mjs --older <apk> --newer <apk> --reader <stored_records> --abi x86_64
//
// Both apps carry the same key, and the reader is the example `stored_records` of packages/device/crates/testing. It takes the
// app that it finds off the phone first. Pictures of the whole way lie in build/drive afterwards.

import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';

import { code, compare, email, heldByServices, kinds, PRODUCTS, server, stack, storesOnPhone, WRITTEN } from './grown-records.mjs';
import { adb, allHolds, APP, install, isEmulator, keyboardIsUp, meetPhone, OPTIONS, phone, say, screen, within } from './phone.mjs';
import { ECHOES_ASKED, openApp, Walk } from './walk.mjs';

const BACK = 4;
// Where every build but the release looks for its services and tells what fails, as src/cable says. The stack takes both at its
// one origin, and a report of either app fails its run.
const PORTS = [8972, 8971];

const ROOMS = ['Gym', 'Journal', 'Roadmap'];

const WHOLE_MS = 5 * 60_000;
const BETWEEN_LOOKS_MS = 15_000;

const { values: asked } = parseArgs({
  options: { abi: OPTIONS.abi, older: { type: 'string' }, newer: { type: 'string' }, reader: { type: 'string' } },
});
if (!asked.older || !asked.newer || !asked.reader) throw new Error('name both apps and the reader: --older, --newer, --reader');

const walk = new Walk('grown');

// The phone has no network, and nobody answers at the other end of the cable, which does not go with it.
async function goAway() {
  phone('cmd connectivity airplane-mode enable');
  await stack('/away');
}

async function comeBack() {
  await stack('/back');
  phone('cmd connectivity airplane-mode disable');
}

// The app is stopped for each look, and goes on where it was. All it has to do until then it does by itself.
async function becomesWhole(who) {
  const began = Date.now();
  let compared;
  do {
    await openApp();
    await sleep(BETWEEN_LOOKS_MS);
    compared = await compare(asked.reader);
  } while (!compared.every(({ isWhole }) => isWhole) && Date.now() - began < WHOLE_MS);

  console.log(`         looked at ${Math.round((Date.now() - began) / 1000)} s after it began`);
  for (const { product, isWhole, held, missing, strange, unsent, notices } of compared) {
    console.log(`         ${product}: ${held.length} records compared: ${kinds(held)}`);
    const butFor = [
      `${missing.length} that it lacks (${kinds(missing)})`,
      `${strange.length} that the service has otherwise (${kinds(strange)})`,
      `${unsent.length} unsent`,
      `${notices.length} refused`,
    ];
    say(isWhole, `${who} holds the ${product} as its service does${isWhole ? '' : `, but for ${butFor.join(', ')}`}`);
  }
  await openApp();
}

const inBar = ({ y }) => y < Number(phone('wm size').match(/\d+x(\d+)/)[1]) * 0.15;

// The symbol of the room at hand has its name, and opens the menu of all of them.
const roomAtHand = (waitMs) => within(waitMs, () => screen().find((part) => ROOMS.includes(part.said) && inBar(part)));

async function enter(room) {
  const symbol = await roomAtHand(40_000);
  if (symbol === null) throw new Error('no room has its symbol on the screen');
  phone(`input tap ${symbol.x} ${symbol.y}`);
  await walk.shows('You');

  const entry = await within(10_000, () => screen().find((part) => part.said === room && !inBar(part)));
  if (entry === null) throw new Error(`the menu has no ${room}`);
  phone(`input tap ${entry.x} ${entry.y}`);
  await walk.isGone('You');
}

async function putKeyboardAway() {
  if (!keyboardIsUp()) return;

  phone(`input keyevent ${BACK}`);
  await within(10_000, () => !keyboardIsUp());
}

// A routine, a line on the page of today and a step, each with these words.
async function writeInEachRoom(words) {
  await enter('Gym');
  await walk.tap('Routines');
  await walk.saveRoutine(words);
  // The version before stays on the list, and the new one opens the routine.
  const opened = await within(40_000, () => walk.find('Start') ?? walk.find('New routine'));
  if (opened?.said === 'Start') await walk.tap('Back');
  say((await walk.shows('New routine')) && (await walk.shows(words)), 'and stands in the list');
  await walk.keepPicture('routine');

  await enter('Journal');
  if (await within(5_000, () => walk.find(ECHOES_ASKED))) await walk.leaveEchoesOff();
  await walk.tap('Write');
  await walk.type(` ${words}.`);
  await putKeyboardAway();
  say(await walk.holds(words), 'a line stands on the page of today');
  await walk.keepPicture('page');

  await enter('Roadmap');
  await walk.tap('New step');
  await walk.shows('Name this step');
  await walk.type(words);
  await walk.tap('Create');
  say(await walk.isGone('Name this step'), 'and a step in a roadmap');
  await walk.keepPicture('step');
}

async function isWithServicesOnce(words) {
  const held = await heldByServices();
  const counts = PRODUCTS.map((product) => {
    const written = held[product].filter((record) => JSON.parse(record).t === WRITTEN[product]);
    return written.join('\n').split(words).length - 1;
  });
  const told = PRODUCTS.map((product, at) => `${counts[at]} in the ${product}`).join(', ');
  say(counts.every((count) => count === 1), `the services have "${words}" once in each: ${told}`);
}

// From the page that asks where to start. Nobody chooses a room there: the one that was written to last opens once all of it has
// come.
async function signIn(who) {
  await walk.enterAccount(email, code);
  const began = Date.now();
  if (await walk.shows('Bringing it back')) await walk.keepPicture('coming-back');
  const room = await roomAtHand(WHOLE_MS);
  const seconds = Math.round((Date.now() - began) / 1000);
  say(room !== null, `a person signs in, and is led into ${room?.said ?? 'no room'} after ${seconds} s`);
  await becomesWhole(who);
  await walk.keepPicture('whole');
}

async function signInBefore() {
  console.log('\nThe version before');
  phone(`pm uninstall ${APP} || true`);
  await install(asked.older);
  await walk.skipIntroduction();
  await signIn('the version before');
}

async function writeBefore() {
  console.log('\nWritten on the version before');
  await writeInEachRoom('Older sent');
  await becomesWhole('the version before');
  await isWithServicesOnce('Older sent');

  await goAway();
  await writeInEachRoom('Older unsent');
  const stores = await storesOnPhone(asked.reader);
  const counts = PRODUCTS.map((product) => stores[product].unsent.filter((entry) => entry.includes('Older unsent')).length);
  const told = PRODUCTS.map((product, at) => `${counts[at]} in the ${product}`).join(', ');
  say(counts.every((count) => count > 0), `what is written with no service at hand waits in the stores: ${told}`);
}

async function update() {
  console.log('\nThe new version over it');
  await install(asked.newer);
  await comeBack();
  await becomesWhole('the new version');
  await isWithServicesOnce('Older sent');
  await isWithServicesOnce('Older unsent');
  await walk.keepPicture('updated');
}

async function lookAround() {
  await enter('Gym');
  await walk.tap('Routines');
  say((await walk.shows('Older sent')) && (await walk.shows('Older unsent')), 'both routines stand in the list');
  await walk.keepPicture('routines');
  await enter('Journal');
  say((await walk.holds('Older sent')) && (await walk.holds('Older unsent')), 'and both lines on the page of today');
  await walk.keepPicture('journal');
  await enter('Roadmap');
  say(await walk.shows('New step'), 'and the roadmap opens where it was left');
  await walk.keepPicture('roadmap');
}

meetPhone(asked);
if (!isEmulator()) throw new Error('this drive takes the app off the phone and reads its stores, so it goes on an emulator alone');
for (const port of PORTS) adb('reverse', `tcp:${port}`, `tcp:${new URL(server).port}`);

try {
  await walk.run(async () => {
    await signInBefore();
    await writeBefore();
    await update();
    await lookAround();
  });
} finally {
  phone('cmd connectivity airplane-mode disable');
  for (const port of PORTS) adb('reverse', '--remove', `tcp:${port}`);
}

process.exit(allHolds() ? 0 : 1);
