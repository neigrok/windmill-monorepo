// Trains on a phone without opening the app, and says where it stands otherwise than it should: the right to notify is
// asked at the first start alone; a set is logged from the notification with the app's process dead, once for a tap and
// once for a double one; the app opened afterwards shows it; what is swiped away can be had again; a locked phone shows as
// much as its person allows; the tile and the launcher's shortcut do what they say. It tells how long a set takes from a
// dead process.
//
//   node drive/outside.mjs [--abi arm64-v8a] [--built]
//
// Pictures of what it saw lie in build/drive afterwards. It clears what the app has kept, and sets a PIN that it takes
// away again.

import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';

import { allHolds, APP, installProbe, OPTIONS, phone, screen, within } from './phone.mjs';
import { openApp, Walk } from './walk.mjs';

const ROUTINE = 'Big day';
const TILE = `${APP}/.outside.WorkoutTile`;
const PIN = '1234';
const WAIT = 20_000;

const { values: asked } = parseArgs({ options: OPTIONS });
const walk = new Walk('outside');

// What Android holds of our notification, or nothing. Another app's is told in the same list.
function card() {
  const [, ...records] = phone('dumpsys notification --noredact').split(/^ {4}NotificationRecord\(/m);
  const ours = records.find((record) => record.includes(`pkg=${APP} `));
  if (!ours) return null;

  const said = (name) => new RegExp(`android\\.${name}=\\w+ \\((.*)\\)`).exec(ours)?.[1] ?? '';
  return { title: said('title'), text: said('text'), record: ours };
}

const waitsFor = async (number) => (await within(WAIT, () => card()?.text.endsWith(`Set ${number}`))) !== null;
const isDead = () => phone(`pidof ${APP} || true`) === '';
const openShade = async () => {
  phone('cmd statusbar expand-notifications');
  await sleep(1_500);
};
const closeShade = async () => {
  phone('cmd statusbar collapse');
  await sleep(1_000);
};

// As Android does to an app that nobody looks at. What it shows stays, which the end from the settings would take away.
async function killProcess() {
  phone('input keyevent KEYCODE_HOME');
  const ended = await within(WAIT, () => {
    phone(`am kill ${APP}`);
    return isDead();
  });
  await walk.say(ended !== null, 'the process of the app is dead');
}

// A card may be folded until its arrow is tapped.
async function unfold() {
  await openShade();
  if (await within(5_000, () => walk.find('Log set'))) return;

  const arrow = screen().find(({ said }) => said === 'Expand');
  if (arrow) phone(`input tap ${arrow.x} ${arrow.y}`);
}

// From the start of the process to the card that Android was given, by the system's own record of both.
function toldTimes() {
  const lines = phone('logcat -b events -d -v epoch').split('\n');
  const at = (line) => Number(line.trim().split(/\s+/)[0]);
  const last = (tag) => lines.findLast((line) => line.includes(tag) && line.includes(APP));
  const [tapped, started, shown] = ['notification_action_clicked', 'am_proc_start', 'notification_enqueue'].map(last);

  if (started && shown) console.log(`         from the start of the process to the new card: ${Math.round((at(shown) - at(started)) * 1000)} ms`);
  if (tapped && shown) console.log(`         from the tap to the new card: ${Math.round((at(shown) - at(tapped)) * 1000)} ms`);
}

async function firstStart(sdk) {
  console.log('\nThe first start');
  await walk.say(!screen().some(({ said }) => said.includes('send you notifications')), 'nobody is asked before a workout');
  await walk.tap(ROUTINE);
  await walk.tap('Start');
  await walk.shows('Set 1, current');

  if (sdk >= 33) {
    await walk.say(await walk.shows('Show this workout on the lock screen?'), 'the workout asks to be shown on the lock screen');
    await walk.say(card() === null, 'and shows nothing before that is answered');
    await walk.keepPicture('question');
    await walk.tap('Show');
    await walk.say(await walk.holds('send you notifications'), 'then Android asks');
    await walk.keepPicture('android-asks');
    await walk.tap('Allow');
    await walk.say(await walk.isGone('Show this workout on the lock screen?'), 'and once it is answered the line is gone');
  }
  await walk.say(await waitsFor(1), 'the notification tells the first set');

  const { record } = card();
  const isSilent = /mSound=\s*(null|,|$)/m.test(record) || record.includes('sound=null');
  console.log(`         ${isSilent ? 'without' : 'it is not told whether without'} a sound; ${/flags=\S+/.exec(record)?.[0]}`);
}

async function logWithoutTheApp() {
  console.log('\nA set with the process dead');
  await killProcess();
  phone('logcat -b events -c');
  await unfold();
  await walk.keepPicture('shade');
  await walk.tap('Log set');
  await walk.say(await waitsFor(2), 'the card goes on to the second set');
  toldTimes();
  await walk.keepPicture('shade-after');

  await sleep(2_000);
  const { x, y } = await walk.place('Log set');
  phone(`input tap ${x} ${y} & input tap ${x} ${y}; wait`);
  await walk.say(await waitsFor(3), 'a double tap logs one more');
  await sleep(3_000);
  await walk.say(await waitsFor(3), 'and no other');
  await closeShade();

  await openApp();
  await walk.say(await walk.shows('Set 3, current'), 'the app opened afterwards waits for the third set');
  await walk.say((await walk.shows('Set 1, logged')) && (await walk.shows('Set 2, logged')), 'and shows the two');
  await walk.keepPicture('in-the-app');
}

async function openFromTheCard() {
  console.log('\nOpened from the card');
  await walk.tap('Big day');
  await walk.tap('Hide workout');
  await walk.shows('New routine');
  await killProcess();
  await unfold();
  await walk.tap('Open');
  await walk.say(await walk.shows('Set 3, current'), 'Open leads to the workout, which was hidden');

  await walk.tap('Big day');
  await walk.tap('Hide workout');
  await walk.shows('New routine');
  phone('settings put system accelerometer_rotation 0; settings put system user_rotation 1');
  await sleep(4_000);
  await walk.say((await walk.shows('New routine')) && !walk.find('Set 3, current'), 'and does not lead there again as the phone is turned');
  phone('settings put system user_rotation 0');
  await sleep(3_000);
}

async function swipeAway(sdk) {
  console.log('\nSwiped away');
  if (sdk < 34) {
    console.log('         before Android 14 nobody can swipe away what goes on');
    return;
  }

  await unfold();
  const { y } = await walk.place('Log set');
  phone(`input swipe 200 ${y - 150} 1050 ${y - 150} 150`);
  await walk.say((await within(WAIT, () => card() === null)) !== null, 'the card is gone');
  await closeShade();

  await openApp();
  await walk.tap('Workout time');
  await walk.tap('This workout');
  await walk.say(await walk.shows('Notification off'), 'the workout says so');
  await walk.keepPicture('notification-off');
  await walk.tap('Show');
  await walk.say(await waitsFor(3), 'and Show brings it back');
  phone('input keyevent KEYCODE_BACK');
}

const lock = async () => {
  phone('input keyevent KEYCODE_SLEEP');
  await sleep(2_000);
  phone('input keyevent KEYCODE_WAKEUP');
  await sleep(2_000);
};
const unlock = async () => {
  phone(`input text ${PIN}`);
  phone('input keyevent KEYCODE_ENTER');
  await sleep(3_000);
};
const isLocked = () => /mDreamingLockscreen=true|isKeyguardShowing=true|KeyguardShowing=true/.test(phone('dumpsys window'));
const allowOnLockScreen = (isWhole) =>
  phone(`settings put secure lock_screen_show_notifications 1; settings put secure lock_screen_allow_private_notifications ${isWhole ? 1 : 0}`);

async function onLockedPhone() {
  console.log('\nOn a locked phone');
  phone(`cmd statusbar add-tile ${TILE}`);
  phone(`locksettings set-pin ${PIN}`);

  allowOnLockScreen(true);
  await killProcess();
  await lock();
  await walk.say(isLocked(), 'the phone is locked');
  if (!(await within(5_000, () => walk.find('Log set')))) await unfold();
  await walk.keepPicture('locked');
  await walk.tap('Log set');
  await walk.say(await waitsFor(4), 'one that shows everything logs the third set');
  await walk.say(isLocked(), 'and stays locked');

  await sleep(2_000);
  phone(`cmd statusbar click-tile ${TILE}`);
  await sleep(4_000);
  const afterTile = card()?.text;
  console.log(`         after a tap on its tile the card says: ${afterTile}`);

  allowOnLockScreen(false);
  await lock();
  await sleep(2_000);
  const said = screen().map(({ said: words }) => words);
  await walk.keepPicture('locked-hiding');
  await walk.say(!said.some((words) => words.includes('kg ×') || words === 'Log set'), 'one that hides says nothing of a set');
  console.log(`         it says: ${said.join(' | ')}`);

  const before = card()?.text;
  phone(`cmd statusbar click-tile ${TILE}`);
  await sleep(4_000);
  await walk.say(card()?.text === before, 'and its tile logs nothing while it is locked');
  await walk.keepPicture('tile-asks');
  phone('input keyevent KEYCODE_MENU');
  await sleep(2_000);
  await unlock();
  await walk.say((await within(WAIT, () => !isLocked())) !== null, 'it is unlocked');
  await sleep(3_000);
  console.log(`         and then the card says: ${card()?.text}, after ${before}`);
}

async function shortcuts() {
  console.log('\nThe launcher');
  const offered = phone(`dumpsys shortcut`);
  await walk.say(offered.includes('Open workout'), 'the launcher is offered the open workout');

  phone('input keyevent KEYCODE_HOME');
  await sleep(2_000);
  phone('input swipe 500 1900 500 500 200');
  const icon = await within(WAIT, () => walk.find('Windmill'));
  if (icon === null) {
    console.log('         its list of apps could not be opened, so its menu is not seen');
    return;
  }
  phone(`input swipe ${icon.x} ${icon.y} ${icon.x} ${icon.y} 1500`);
  await walk.say((await walk.shows('Write tonight')) && (await walk.shows('Open workout')), 'a long press on the icon shows both');
  await walk.keepPicture('launcher');
  await walk.tap('Write tonight');
  await walk.say(await walk.shows('Write'), 'Write tonight leads to the journal');
  await walk.keepPicture('write-tonight');
}

async function end() {
  console.log('\nIts end');
  await killProcess();
  await unfold();
  await walk.tap('Open');
  await walk.shows('Back Squat');
  await walk.tap('Finish');
  await walk.shows('Done');
  await walk.say((await within(WAIT, () => card() === null)) !== null, 'the notification goes with the workout');
}

installProbe(asked);
const sdk = Number(phone('getprop ro.build.version.sdk'));
phone(`pm clear ${APP}`);

await walk.run(async () => {
  console.log('\nA routine');
  await walk.makeRoutine(ROUTINE);
  await firstStart(sdk);
  await logWithoutTheApp();
  await openFromTheCard();
  await swipeAway(sdk);
  await shortcuts();
  await onLockedPhone();
  await end();
});
phone(`locksettings clear --old ${PIN} || true`);
process.exit(allHolds() ? 0 : 1);
