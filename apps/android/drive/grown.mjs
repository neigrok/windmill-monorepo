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

import { execFileSync } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';

import { adb, allHolds, APP, install, isEmulator, keyboardIsUp, meetPhone, OPTIONS, phone, say, screen, within } from './phone.mjs';
import { ECHOES_ASKED, openApp, Walk } from './walk.mjs';

const BACK = 4;
// Where every build but the release looks for its services and tells what fails, as src/cable says. The stack takes both at its
// one origin, and a report of either app fails its run.
const PORTS = [8972, 8971];

const ROOMS = ['Gym', 'Journal', 'Roadmap'];
// What is written in each room, as its product keeps it.
const WRITTEN = { gym: 'routine', journal: 'page', roadmap: 'node' };
const PRODUCTS = Object.keys(WRITTEN);

const WHOLE_MS = 15 * 60_000;
const BETWEEN_LOOKS_MS = 15_000;

const { WM_RELEASE_SERVER: server, WM_RELEASE_CONTROL: control, WM_RELEASE_EMAIL: email, WM_RELEASE_CODE: code } = process.env;
if (!server || !control || !email || !code) throw new Error('this drive runs as the suite of tools/release-e2e/release_stack.py');

const { values: asked } = parseArgs({
  options: { abi: OPTIONS.abi, older: { type: 'string' }, newer: { type: 'string' }, reader: { type: 'string' } },
});
if (!asked.older || !asked.newer || !asked.reader) throw new Error('name both apps and the reader: --older, --newer, --reader');

const walk = new Walk('grown');

async function stack(act, body = {}) {
  const answer = await fetch(`${control}${act}`, { method: 'POST', body: JSON.stringify(body) });
  const told = await answer.json();
  if (!answer.ok) throw new Error(`the stack does not do ${act}: ${told.error}`);

  return told;
}

// The phone has no network, and nobody answers at the other end of the cable, which does not go with it.
async function goAway() {
  phone('cmd connectivity airplane-mode enable');
  await stack('/away');
}

async function comeBack() {
  await stack('/back');
  phone('cmd connectivity airplane-mode disable');
}

// What the stores of the phone hold, read from a copy of them once nothing of the app runs. An emulator hands them out, and a
// phone does not.
async function storesOnPhone() {
  phone(`am force-stop ${APP}`);
  if ((await within(10_000, () => !phone(`pidof ${APP} || true`))) === null) throw new Error('the app does not stop');

  const there = '/data/local/tmp/stores';
  phone(`su 0 sh -c 'rm -rf ${there} && cp -R /data/data/${APP}/files/stores ${there} && chmod -R a+rwX ${there}'`);
  const copy = mkdtempSync(join(tmpdir(), 'grown-'));
  try {
    adb('pull', there, copy);
    return JSON.parse(execFileSync(asked.reader, [copy], { encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 }));
  } finally {
    rmSync(copy, { recursive: true });
  }
}

const heldByServices = async () => {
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

const kinds = (records) => {
  const counts = new Map();
  for (const { t } of records.map((record) => JSON.parse(record))) counts.set(t, (counts.get(t) ?? 0) + 1);
  return [...counts].map(([kind, count]) => `${count} ${kind}`).join(', ') || 'none';
};

// Each product of the phone beside the same of the services.
async function compare() {
  const stores = await storesOnPhone();
  const held = await heldByServices();

  return PRODUCTS.map((product) => {
    const { records, unsent, notices } = stores[product];
    const missing = without(held[product], records);
    const strange = without(records, held[product]);
    const isWhole = held[product].length > 0 && missing.length + strange.length + unsent.length + notices.length === 0;
    return { product, isWhole, compared: held[product].length, held: held[product], records, missing, strange, unsent, notices };
  });
}

// The app is stopped for each look, and goes on where it was. All it has to do until then it does by itself.
async function becomesWhole(who) {
  const began = Date.now();
  let compared;
  do {
    await openApp();
    await sleep(BETWEEN_LOOKS_MS);
    compared = await compare();
  } while (!compared.every(({ isWhole }) => isWhole) && Date.now() - began < WHOLE_MS);

  console.log(`         looked at ${Math.round((Date.now() - began) / 1000)} s after it began`);
  for (const { product, isWhole, compared: count, held, missing, strange, unsent, notices } of compared) {
    console.log(`         ${product}: ${count} records compared: ${kinds(held)}`);
    say(isWhole, `${who} holds the ${product} as its service does${isWhole ? '' : `, but for ${missing.length} that it lacks (${kinds(missing)}), ` +
      `${strange.length} that the service has otherwise (${kinds(strange)}), ${unsent.length} unsent and ${notices.length} refused`}`);
  }
  await openApp();
}

const inBar = ({ y }) => y < Number(phone('wm size').match(/\d+x(\d+)/)[1]) * 0.15;

// The symbol of the room at hand has its name, and opens the menu of all of them.
const roomAtHand = (waitMs) => within(waitMs, () => screen().find((part) => ROOMS.includes(part.said) && inBar(part)));

async function enter(room) {
  const symbol = await roomAtHand(40_000);
  if (symbol === null) throw new Error(`no room has its symbol on the screen, only: ${screen().map(({ said }) => said).join(', ')}`);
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
  await walk.addRoutine(words);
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

const having = (records, product, words) =>
  records.filter((record) => JSON.parse(record).t === WRITTEN[product] && record.includes(words)).length;

async function isWithServicesOnce(words) {
  const held = await heldByServices();
  const counts = PRODUCTS.map((product) => `${having(held[product], product, words)} in the ${product}`);
  say(counts.every((count) => count.startsWith('1 ')), `the services have "${words}" once in each: ${counts.join(', ')}`);
}

async function signInBefore() {
  console.log('\nThe version before');
  phone(`pm uninstall ${APP} || true`);
  await install(asked.older);
  await walk.enterAccount(email, code);

  // Nobody chooses a room here: the one that was written to last opens once all of it has come.
  const began = Date.now();
  if (await walk.shows('Bringing it back')) await walk.keepPicture('coming-back');
  const room = await roomAtHand(WHOLE_MS);
  say(room !== null, `a person signs in, and is led into ${room?.said ?? 'no room'} after ${Math.round((Date.now() - began) / 1000)} s`);
  await becomesWhole('the version before');
  await walk.keepPicture('whole');
}

async function writeBefore() {
  console.log('\nWritten on the version before');
  await writeInEachRoom('Older sent');
  await becomesWhole('the version before');
  await isWithServicesOnce('Older sent');

  await goAway();
  await writeInEachRoom('Older unsent');
  const stores = await storesOnPhone();
  const counts = PRODUCTS.map((product) => `${stores[product].unsent.filter((entry) => entry.includes('Older unsent')).length} in the ${product}`);
  say(counts.every((count) => !count.startsWith('0 ')), `what is written with no service at hand waits in the stores: ${counts.join(', ')}`);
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
