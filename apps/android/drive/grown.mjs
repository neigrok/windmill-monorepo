// Puts a new version of the app over an old one on a phone that holds a year of work, on an emulator, over our own services,
// and says where anything stands otherwise than it should: a person signs in on the version before and gets all of it; they
// write in each room, and again where no service can be reached; the new version comes over that, sends what was not sent,
// and holds every record as the services do. It is killed in the middle of a workout, of a page and of Coach's answer, and once
// more after something was written without a network. Its person signs out and in again, and signs in on a phone that never had
// the app. The records are compared one by one, and never by a look at the screen. At the end it tells what the app costs.
//
//   python3 tools/release-e2e/release_stack.py --scratch <folder> --workouts 300 --command-file <this command as a JSON array>
//   node apps/android/drive/grown.mjs --older <apk> --newer <apk> --reader <stored_records> --abi x86_64
//
// Both apps carry the same key, and the reader is the example `stored_records` of packages/device/crates/testing. It takes the
// app that it finds off the phone first. Pictures of the whole way lie in build/drive afterwards.

import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';

import { tellMachine } from './cold-start.mjs';
import { memoryAfterPasses, startsIn, tell, timesOfSignIn } from './grown-figures.mjs';
import { code, compare, email, heldByServices, kinds, PRODUCTS, server, stack, storesOnPhone, WRITTEN } from './grown-records.mjs';
import { adb, allHolds, APP, install, isEmulator, keyboardIsUp, meetPhone, OPTIONS, phone, say, screen, within } from './phone.mjs';
import { ECHOES_ASKED, openApp, Walk } from './walk.mjs';

const BACK = 4;
// Where every build but the release looks for its services and tells what fails, as src/cable says. The stack takes both at its
// one origin, and a report of either app fails its run.
const PORTS = [8972, 8971];

const ROOMS = ['Gym', 'Journal', 'Roadmap'];
// Another account, which holds nothing.
const EMPTY = 'empty@example.com';
const QUESTION = 'Small question';
const ANSWER = 'One small task a day is enough.';
const COMING_BACK = 'Bringing it back';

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
const roomInBar = () => screen().find((part) => ROOMS.includes(part.said) && inBar(part));
const roomAtHand = (waitMs) => within(waitMs, roomInBar);

async function choose(entry) {
  const symbol = await roomAtHand(40_000);
  if (symbol === null) throw new Error('no room has its symbol on the screen');
  phone(`input tap ${symbol.x} ${symbol.y}`);
  await walk.shows('You');

  const part = await within(10_000, () => screen().find(({ said, y }) => said === entry && !inBar({ y })));
  if (part === null) throw new Error(`the menu has no ${entry}`);
  phone(`input tap ${part.x} ${part.y}`);
}

async function enter(room) {
  await choose(room);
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
  say((await walk.shows('New routine')) && (await walk.reaches(words)), 'and stands in the list');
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

// At once and from outside, whatever the app is at. An emulator lets it be done, and a phone does not.
async function kill() {
  const process = phone(`pidof ${APP} || true`).split(' ')[0];
  if (process === '') throw new Error('there is no app to kill');

  phone(`su 0 kill -9 ${process}`);
  const isDead = await within(10_000, () => !phone(`pidof ${APP} || true`).split(' ').includes(process));
  if (isDead === null) throw new Error(`the process ${process} does not die`);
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

// The app posts what it tells of itself a while after it happened.
async function tellSignIn(which) {
  let times = null;
  for (const end = Date.now() + 60_000; times === null && Date.now() < end; await sleep(1_000)) {
    times = timesOfSignIn((await stack('/told')).events, which);
  }

  if (times === null) throw new Error('the app has not told how its sign-in went');
  const [open, whole] = times;
  console.log(`         by the app itself: a room open ${open} s after the sign-in, and all there after ${whole} s, looked for every 5 s once a room is open`);
}

let signIns = 0;

// From the page that asks where to start. Nobody chooses a room there: the one that was written to last opens once all of it has
// come. A small room is here before the page that says so can be seen, and nobody waits for that page then.
async function signIn(who) {
  await walk.enterAccount(email, code);
  const began = Date.now();
  const shown = await within(WHOLE_MS, () => walk.find(COMING_BACK) ?? roomInBar());
  if (shown?.said === COMING_BACK) await walk.keepPicture('coming-back');
  const room = await roomAtHand(WHOLE_MS);
  const seconds = Math.round((Date.now() - began) / 1000);
  say(room !== null, `a person signs in, and is led into ${room?.said ?? 'no room'} after ${seconds} s`);
  await becomesWhole(who);
  await walk.keepPicture('whole');
  await tellSignIn(signIns);
  signIns += 1;
}

// As on a phone that never had the app.
async function installAnew(apk) {
  phone(`pm uninstall ${APP} || true`);
  await install(apk);
}

async function signInBefore() {
  console.log('\nThe version before');
  await installAnew(asked.older);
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

async function killInWorkout() {
  await enter('Gym');
  await walk.tap('Routines');
  await walk.tap('Older sent');
  await walk.tap('Start');
  await walk.shows('Set 1, current');
  // The first workout asks for the right to notify, from Android 13 on.
  if (Number(phone('getprop ro.build.version.sdk')) >= 33) await walk.tap('Close');
  await walk.tap('Log set');
  say(await walk.shows('Set 1, logged'), 'a set is logged in a workout');

  await kill();
  await openApp();
  const stands = (await walk.shows('Set 1, logged')) && (await walk.shows('Set 2, current'));
  say(stands, 'killed in the middle of it, the app opens on the workout, with its set');
  await walk.keepPicture('workout-again');

  await walk.tap('Log set');
  await walk.shows('Set 2, logged');
  await walk.tap('Finish');
  await walk.tap('Done');
  await walk.tap('Back');
  say(await walk.isGone('Workout time'), 'which goes on to its end');
}

// What was typed is on the disk 600 ms after the last letter.
async function killOnPage() {
  await enter('Journal');
  await walk.tap('Write');
  await walk.type(' Kept line.');
  await sleep(2_000);
  phone("input text '%sand'");

  await kill();
  await openApp();
  say(await walk.holds('Kept line.'), 'killed in the middle of a line, the page has all that was written up to the last pause');
  await walk.keepPicture('page-again');
}

async function killInAnswer() {
  await stack('/hold');
  await enter('Gym');
  await walk.tap('Coach');
  await walk.tap('Ask about your training');
  await walk.type(QUESTION);
  await walk.tap('Ask Coach');
  if (await within(10_000, () => walk.find('Turn on Coach?'))) await walk.tap('Turn on');
  say(await walk.holds('One small task'), 'Coach begins to answer');
  await walk.keepPicture('answering');

  await kill();
  await stack('/go-on');
  await openApp();
  await walk.tap('Coach');
  await walk.tap('History');
  await walk.tap(QUESTION);
  say(await walk.holds(ANSWER), 'killed in the middle of the answer, the app has the whole of it');
  say(await walk.isGone('Stop response'), 'and nothing is under way');
  await walk.keepPicture('answered');

  const { questions } = await stack('/asked');
  const times = questions.filter(({ question }) => question.includes(QUESTION)).length;
  say(times === 1, `and the question was asked once: ${times}`);
}

async function killInTheMiddle() {
  console.log('\nKilled in the middle of something');
  await killInWorkout();
  await killOnPage();
  await killInAnswer();
  await becomesWhole('the new version');
}

async function writeAway() {
  console.log('\nWritten without a network, and killed');
  await goAway();
  await writeInEachRoom('Newer unsent');
  await kill();
  await comeBack();
  await becomesWhole('the new version');
  await isWithServicesOnce('Newer unsent');
}

async function signOutAndIn() {
  console.log('\nSigned out and in again');
  await choose('You');
  // Who gave no name is known by their address, or by the first part of it.
  const person = await within(40_000, () => screen().find(({ said }) => said.startsWith(email.split('@')[0])));
  if (person === null) throw new Error('You does not name its person');
  phone(`input tap ${person.x} ${person.y}`);
  await walk.tap('Sign out');
  await walk.shows('Sign out?');
  await walk.keepPicture('sign-out');
  await walk.tap('Sign out');
  say(await walk.shows('Where to start?'), 'a person signs out, and the app asks where to start');

  await signIn('the same phone');
}

async function signInElsewhere() {
  console.log('\nThe same account on another phone');
  await installAnew(asked.newer);
  await walk.skipIntroduction();
  await signIn('another phone');
}

const figures = async (until) => ({ starts: await startsIn(ROOMS, enter, until), memory: await memoryAfterPasses(ROOMS, enter) });

async function figuresOfEmpty(apk, until) {
  await installAnew(apk);
  await walk.signIn(EMPTY, code);
  await walk.tap('Gym');
  await walk.isGone('Where to start?');
  await enter('Journal');
  // The account keeps the answer, so it is asked by the first version alone.
  if (await within(5_000, () => walk.find(ECHOES_ASKED))) await walk.leaveEchoesOff();

  return figures(until);
}

// The version before is measured on the same machine, right after the new one, and as far as its first picture: it does not tell
// Android yet when a room has what is kept there.
async function tellFigures() {
  console.log('\nWhat it costs');
  tellMachine();
  const year = await figures();
  const empty = await figuresOfEmpty(asked.newer);
  const before = await figuresOfEmpty(asked.older, 'picture');

  tell({ year, empty, before });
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
    await killInTheMiddle();
    await writeAway();
    await signOutAndIn();
    await signInElsewhere();
    await tellFigures();
  });
} finally {
  phone('cmd connectivity airplane-mode disable');
  for (const port of PORTS) adb('reverse', '--remove', `tcp:${port}`);
}

process.exit(allHolds() ? 0 : 1);
