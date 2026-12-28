// Trains on a phone as a person does, in the app itself, and says where it stands otherwise than it should: a routine is
// made and started; two sets are logged; after the end of the app the workout is still under way with both; one set more
// and its finish lead to the receipt; and the log tells of it, and of a weigh-in, after the end of the app too.
//
//   node drive/workout.mjs [--abi arm64-v8a] [--built]
//
// Pictures of what it saw lie in build/drive afterwards. It clears what the app has kept on the phone.

import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';

import { allHolds, APP, installProbe, open, OPTIONS, phone, picture, say as tell, screen, within } from './phone.mjs';

const ROUTINE = 'Big day';

// The clocks of a workout beat each second, and a screen that moves is read only once it rests between two beats.
const WAIT = 40_000;

const { values: asked } = parseArgs({ options: OPTIONS });
const pictures = join(import.meta.dirname, '../build/drive');

// What is said of a set goes on with what was lifted.
const find = (words) => screen().find(({ said }) => said === words || said.startsWith(`${words}, `));
const shows = async (words) => (await within(WAIT, () => find(words))) !== null;
const holds = async (words) => (await within(WAIT, () => screen().some(({ said }) => said.includes(words)))) !== null;
const openApp = () => open(`${APP}/.MainActivity`);

let taken = 0;
async function keepPicture(name) {
  await sleep(1_000);
  taken += 1;
  writeFileSync(join(pictures, `workout-${taken}-${name}.png`), picture());
}

// What went wrong is seen best at once.
async function say(isSo, text) {
  tell(isSo, text);
  if (!isSo) await keepPicture('wrong');
}

async function tap(words) {
  const part = await within(WAIT, () => find(words));
  if (part === null) throw new Error(`no ${words} on the screen, only: ${screen().map(({ said }) => said).join(', ')}`);
  phone(`input tap ${part.x} ${part.y}`);
}

async function makeRoutine() {
  console.log('\nA routine');
  await openApp();
  await tap('Skip');
  await shows('Where to start?');
  await tap('Gym');

  await tap('New routine');
  await tap('Add movement');
  await tap('Back Squat');
  await tap('Add');
  await tap('Routine name');
  await sleep(2_000);
  phone('input text Big%sday');
  await tap('Save');
  await say(await shows(ROUTINE), 'a routine stands in the list once it is saved');
}

async function logSet(number) {
  await tap('Log set');
  await say(await shows(`Set ${number}, logged`), `set ${number} is logged`);
  await say(await shows(`Set ${number + 1}, current`), 'and the next one waits');
}

async function train() {
  console.log('\nA workout');
  await tap(ROUTINE);
  await tap('Start');
  await say(await shows('Set 1, current'), 'a workout starts from the routine, and its first set waits');
  await keepPicture('started');

  await logSet(1);
  await logSet(2);
  await keepPicture('two-sets');
}

async function openAgain() {
  console.log('\nOpened again');
  phone(`am force-stop ${APP}`);
  await openApp();
  await say(await shows('Set 3, current'), 'the app opens on the workout, which is still under way');
  await say((await shows('Set 1, logged')) && (await shows('Set 2, logged')), 'with both sets');
  await keepPicture('opened-again');

  await logSet(3);
}

async function finish() {
  console.log('\nIts end');
  await tap('Finish');
  await say(await shows('Ended early.'), 'the receipt says that three sets are few');
  await say((await holds('3 sets')) && (await shows('Back Squat')), 'and what was lifted');
  await keepPicture('receipt');

  await tap('Done');
  await say(await shows('New routine'), 'and leads back to the routines');
  await say((await within(WAIT, () => !find('Workout time'))) !== null, 'where no workout is under way any more');
}

async function weighIn() {
  console.log('\nThe log');
  await tap('The log');
  await say(await shows(ROUTINE), 'the workout stands in the log');
  await tap(ROUTINE);
  await say((await shows('Set 1, logged')) && (await shows('Set 3, logged')), 'and opens with its sets');
  await keepPicture('in-the-log');

  await tap('Back');
  await tap('Weigh in');
  await shows('Date');
  await sleep(2_000);
  phone('input text 82.4');
  await tap('Save');
  await say(await shows('82.4 kg'), 'a weigh-in is made beside it');
  await keepPicture('weighed-in');

  phone(`am force-stop ${APP}`);
  await openApp();
  await tap('The log');
  await say((await shows('82.4 kg')) && (await shows(ROUTINE)), 'and both are there after the end of the app');
  await keepPicture('log-again');
}

mkdirSync(pictures, { recursive: true });
installProbe(asked);
phone(`pm clear ${APP}`);
phone('logcat -b crash -c');

try {
  await makeRoutine();
  await train();
  await openAgain();
  await finish();
  await weighIn();
} catch (error) {
  await keepPicture('where-it-ended');
  await say(false, error.message);
}

const crashes = phone('logcat -b crash -d -v raw');
const whole = !crashes.includes(APP);
await say(whole, `the app has not crashed on the way${whole ? '' : `:\n${crashes}`}`);
process.exit(allHolds() ? 0 : 1);
