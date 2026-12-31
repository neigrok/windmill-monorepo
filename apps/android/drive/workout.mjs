// Trains on a phone as a person does, in the app itself, and says where it stands otherwise than it should: a routine is
// made and started; two sets are logged; after the end of the app the workout is still under way with both; one set more
// and its finish lead to the receipt; and the log tells of it, and of a weigh-in, after the end of the app too. To share it
// leads to an account.
//
//   node drive/workout.mjs [--abi arm64-v8a] [--built]
//
// Pictures of what it saw lie in build/drive afterwards. It clears what the app has kept on the phone.

import { parseArgs } from 'node:util';
import { setTimeout as sleep } from 'node:timers/promises';

import { allHolds, APP, installProbe, OPTIONS, phone, say } from './phone.mjs';
import { openApp, Walk } from './walk.mjs';

const ROUTINE = 'Big day';

const { values: asked } = parseArgs({ options: OPTIONS });
const walk = new Walk('workout');

async function logSet(number) {
  await walk.tap('Log set');
  say(await walk.shows(`Set ${number}, logged`), `set ${number} is logged`);
  say(await walk.shows(`Set ${number + 1}, current`), 'and the next one waits');
}

async function train() {
  console.log('\nA workout');
  await walk.tap(ROUTINE);
  await walk.tap('Start');
  say(await walk.shows('Set 1, current'), 'a workout starts from the routine, and its first set waits');
  if (Number(phone('getprop ro.build.version.sdk')) >= 33) await walk.tap('Close');
  await walk.keepPicture('started');

  await logSet(1);
  await logSet(2);
  await walk.keepPicture('two-sets');
}

async function openAgain() {
  console.log('\nOpened again');
  phone(`am force-stop ${APP}`);
  await openApp();
  say(await walk.shows('Set 3, current'), 'the app opens on the workout, which is still under way');
  say((await walk.shows('Set 1, logged')) && (await walk.shows('Set 2, logged')), 'with both sets');
  await walk.keepPicture('opened-again');

  await logSet(3);
}

async function finish() {
  console.log('\nIts end');
  await walk.tap('Finish');
  say(await walk.shows('Ended early.'), 'the receipt says that three sets are few');
  say((await walk.holds('3 sets')) && (await walk.shows('Back Squat')), 'and what was lifted');
  await walk.keepPicture('receipt');

  await walk.tap('Done');
  say((await walk.shows('Share this workout')) && (await walk.shows('Set 3, logged')), 'Done leads to the workout in the log');
  await walk.tap('Back');
  say((await walk.shows('Weigh in')) && (await walk.isGone('Workout time')), 'and Back to all of it, where no workout is under way any more');
}

// Nobody is signed in on this phone.
async function askToShare() {
  await walk.tap('Share this workout');
  say(await walk.shows('Sign in to share'), 'a link to it takes an account');
  await walk.keepPicture('share');

  await walk.tap('Sign in to share');
  say(await walk.shows('Keep your log'), 'and leads to one');
  phone('input keyevent BACK');
  say(await walk.shows('Sign in to share'), 'from where Back leads to the sheet again');
  phone('input keyevent BACK');
  say(await walk.shows('Set 1, logged'), 'and then to the workout');
}

async function weighIn() {
  console.log('\nThe log');
  say(await walk.shows(ROUTINE), 'the workout stands in the log');
  await walk.tap(ROUTINE);
  say((await walk.shows('Set 1, logged')) && (await walk.shows('Set 3, logged')), 'and opens with its sets');
  await walk.keepPicture('in-the-log');
  await askToShare();

  await walk.tap('Back');
  await walk.tap('Weigh in');
  await walk.shows('Date');
  await sleep(2_000);
  phone('input text 82.4');
  await walk.tap('Save');
  say(await walk.shows('82.4 kg'), 'a weigh-in is made beside it');
  await walk.keepPicture('weighed-in');

  phone(`am force-stop ${APP}`);
  await openApp();
  await walk.tap('The log');
  say((await walk.shows('82.4 kg')) && (await walk.shows(ROUTINE)), 'and both are there after the end of the app');
  await walk.keepPicture('log-again');
}

await installProbe(asked);
phone(`pm clear ${APP}`);

await walk.run(async () => {
  console.log('\nA routine');
  await walk.makeRoutine(ROUTINE);
  await train();
  await openAgain();
  await finish();
  await weighIn();
});
process.exit(allHolds() ? 0 : 1);
