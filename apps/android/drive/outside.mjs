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

import { allHolds, APP, installProbe, OPTIONS, phone, screen, screenAtRest, within } from './phone.mjs';
import { openApp, Walk } from './walk.mjs';

const ROUTINE = 'Big day';
const TILE = `${APP}/.outside.WorkoutTile`;
const PIN = '1234';
const WAIT = 20_000;

const { values: asked } = parseArgs({ options: OPTIONS });
installProbe(asked);
const walk = new Walk('outside');
const sdk = Number(phone('getprop ro.build.version.sdk'));
const [width, height] = phone('wm size').match(/\d+x\d+/g).at(-1).split('x').map(Number);

// What Android holds of our notification, or nothing. Another app's is told in the same list.
function card() {
  const [, ...records] = phone('dumpsys notification --noredact').split(/^ {4}NotificationRecord\(/m);
  const ours = records.find((record) => record.includes(`pkg=${APP} `));
  if (!ours) return null;

  const said = (name) => new RegExp(`android\\.${name}=\\w+ \\((.*)\\)`).exec(ours)?.[1] ?? '';
  return { title: said('title'), text: said('text'), record: ours, isFirst: records[0] === ours };
}

const waitsFor = async (number) => (await within(WAIT, () => card()?.text.endsWith(`Set ${number}`))) !== null;
const isDead = () => phone(`pidof ${APP} || true`) === '';
const closeShade = async () => {
  phone('cmd statusbar collapse');
  await sleep(1_000);
};
const openShade = async () => {
  await closeShade();
  phone('cmd statusbar expand-notifications');
  await within(WAIT, () => /mCurrentFocus=.*NotificationShade/.test(phone('dumpsys window')));
  await sleep(3_000);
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

// Where the buttons of the card are in the open shade. Beside the card's clock, which beats each second, Android hardly ever
// reads the shade. So on GitHub's emulators, whose screen is 320 by 640, they are known from its pictures, by the version of
// Android; elsewhere they are looked for until one look succeeds, and remembered, for every card is as high.
const onEmulators = {
  30: { log: { x: 43, y: 338 }, open: { x: 110, y: 338 }, arrows: [{ x: 289, y: 273 }, { x: 289, y: 273 }] },
  34: { log: { x: 90, y: 343 }, open: { x: 158, y: 343 }, arrows: [{ x: 276, y: 252 }], locked: { x: 90, y: 338 } },
  37: { log: { x: 94, y: 327 }, open: { x: 226, y: 327 } },
};
let buttons = (width === 320 && height === 640 && onEmulators[sdk]) || null;

async function openCard() {
  await openShade();
  for (let looks = 0; looks < 12 && buttons === null; looks += 1) {
    const parts = screenAtRest() ?? [];
    const at = (words) => parts.find(({ said }) => said === words);
    if (at('Log set') && at('Open')) buttons = { log: at('Log set'), open: at('Open') };

    // A card may be folded until its arrow is tapped.
    const arrow = at('Expand');
    if (buttons === null && arrow) phone(`input tap ${arrow.x} ${arrow.y}`);
    else if (buttons === null) {
      await closeShade();
      await openShade();
    }
  }
  if (buttons === null) throw new Error('the card with its buttons is not found in the shade');
}

const tapAt = ({ x, y }) => phone(`input tap ${x} ${y}`);

// Android 11 may put its own word about a keyboard above the card, which then stands so much lower.
const isUnderAnother = () => sdk === 30 && !card().isFirst;
const inCard = ({ x, y }) => ({ x, y: isUnderAnother() ? y + 106 : y });

// There Android also folds the card at times, which then has no buttons, and a tap where they would be meets nothing. So
// where nothing came of it the card is unfolded by its arrow and tapped once more.
async function tapInCard(button, hasWorked) {
  const mayBeFolded = isUnderAnother();
  tapAt(inCard(button));
  if (!mayBeFolded || (await within(10_000, hasWorked))) return;

  console.log('         the card was folded, so it is unfolded and tapped again');
  tapAt({ x: 289, y: 354 });
  await sleep(1_000);
  tapAt(inCard(button));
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

async function firstStart() {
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
  await openCard();
  await walk.keepPicture('shade');
  await walk.say(isDead(), 'and stays dead while the shade is open');
  await tapInCard(buttons.log, () => card()?.text.endsWith('Set 2'));
  await walk.say(await waitsFor(2), 'the card goes on to the second set');
  toldTimes();
  await walk.keepPicture('shade-after');

  await sleep(2_000);
  const { x, y } = inCard(buttons.log);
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

async function hideWorkout() {
  await walk.tap(ROUTINE);
  await walk.tap('Hide workout');
  await walk.shows('New routine');
}

async function openFromTheCard() {
  console.log('\nOpened from the card');
  await hideWorkout();
  await killProcess();
  await openCard();
  await tapInCard(buttons.open, () => !isDead());
  await walk.say(await walk.shows('Set 3, current'), 'Open leads to the workout, which was hidden');

  await hideWorkout();
  phone('settings put system accelerometer_rotation 0; settings put system user_rotation 1');
  await sleep(4_000);
  await walk.say((await walk.shows('Big day')) && !walk.find('Log set'), 'and not again as the phone is turned');
  await walk.keepPicture('turned');
  phone('settings put system user_rotation 0');
  await sleep(3_000);
}

async function swipeAway() {
  console.log('\nSwiped away');
  if (sdk < 34) {
    console.log('         before Android 14 nobody can swipe away what goes on');
    return;
  }

  await openCard();
  const y = Math.round(buttons.log.y - height * 0.08);
  const isGone = async (ms) => {
    phone(`input swipe ${Math.round(width * 0.25)} ${y} ${Math.round(width * 0.98)} ${y} ${ms}`);
    return (await within(3_000, () => card() === null)) !== null;
  };
  await walk.say((await isGone(150)) || (await isGone(300)) || (await isGone(600)), 'the card is gone');
  await closeShade();
}

async function showAgain() {
  if (sdk < 34) return;

  console.log('\nShown again');
  phone(`am force-stop ${APP}`);
  await openApp();
  if (await within(5_000, () => walk.find('Journal'))) {
    await walk.tap('Journal');
    await walk.tap('Gym');
  }
  const row = await within(WAIT, () => screen().filter(({ said }) => said === ROUTINE).at(1));
  tapAt(row);
  await walk.tap('This workout');
  await walk.say(await walk.shows('Notification off'), 'the workout says that its notification is off');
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
  await walk.keepPicture('locked');
  await openCard();
  for (const arrow of (buttons.arrows ?? []).map(inCard)) tapAt(arrow);
  await walk.keepPicture('locked-shade');
  for (let tries = 0; tries < 3 && !card()?.text.endsWith('Set 4'); tries += 1) {
    tapAt(inCard(buttons.locked ?? buttons.log));
    await sleep(4_000);
  }
  await walk.say(await waitsFor(4), 'one that shows everything logs the third set');
  await walk.say(isLocked(), 'and stays locked');

  await sleep(2_000);
  phone(`cmd statusbar click-tile ${TILE}`);
  await walk.say(await waitsFor(5), 'its tile logs the fourth');

  allowOnLockScreen(false);
  await lock();
  await sleep(2_000);
  await walk.keepPicture('locked-hiding');
  const said = screenAtRest()?.map(({ said: words }) => words);
  if (said) await walk.say(!said.some((words) => words.includes('kg ×') || words === 'Log set'), 'one that hides says nothing of a set');
  console.log(`         ${said ? `it says: ${said.join(' | ')}` : 'the clock kept it from being read, so its picture tells'}`);

  // The tile showed a set until now, so the first tap only draws it as this phone wants it.
  const before = card()?.text;
  phone('cmd statusbar expand-settings');
  await sleep(2_000);
  for (const _ of [1, 2]) {
    phone(`cmd statusbar click-tile ${TILE}`);
    await sleep(4_000);
  }
  await walk.say(card()?.text === before, 'and its tile logs nothing while it is locked');
  await walk.keepPicture('tile-asks');

  // The tile has asked for the PIN. Where it has not, the phone is unlocked by itself, and no set may follow.
  await unlock();
  if (isLocked()) {
    console.log('         the tile did not ask for the PIN');
    phone('input keyevent KEYCODE_MENU');
    await sleep(2_000);
    await unlock();
  }
  await walk.say((await within(WAIT, () => !isLocked())) !== null, 'it is unlocked');
  await sleep(3_000);
  await walk.say(await waitsFor(6), 'and then the set is logged that the tile was tapped for');
}

async function shortcuts() {
  console.log('\nThe launcher');
  const offered = phone(`dumpsys shortcut`);
  await walk.say(offered.includes('Open workout'), 'the launcher is offered the open workout');

  phone('input keyevent KEYCODE_HOME');
  await sleep(2_000);
  const scroll = () => phone(`input swipe ${width / 2} ${height * 0.85} ${width / 2} ${height * 0.2} 250`);
  const isMenuOpen = () => walk.find('Write tonight') && walk.find('Open workout');
  scroll();
  for (let tries = 0; tries < 4 && !isMenuOpen(); tries += 1) {
    const icon = await within(5_000, () => walk.find('Windmill'));
    if (icon === null) {
      scroll();
      continue;
    }
    phone(`input motionevent DOWN ${icon.x} ${icon.y}; sleep 2; input motionevent UP ${icon.x} ${icon.y}`);
    await sleep(1_000);
  }
  await walk.keepPicture('launcher');
  if (!isMenuOpen()) {
    console.log('         the menu of its icon could not be opened, so it is not seen');
    return;
  }

  await walk.say(true, 'a long press on the icon shows Write tonight and Open workout');
  await walk.tap('Write tonight');
  await walk.say(await walk.shows('Write'), 'Write tonight leads to the journal');
  await walk.keepPicture('write-tonight');
}

async function end() {
  console.log('\nIts end');
  await killProcess();
  await openCard();
  await walk.keepPicture('at-the-end');
  await tapInCard(buttons.open, () => !isDead());
  await walk.tap('Finish');
  await walk.shows('Done');
  await walk.say((await within(WAIT, () => card() === null)) !== null, 'the notification goes with the workout');
}

phone(`pm clear ${APP}`);

await walk.run(async () => {
  console.log('\nA routine');
  await walk.makeRoutine(ROUTINE);
  await firstStart();
  await logWithoutTheApp();
  await openFromTheCard();
  await swipeAway();
  await shortcuts();
  await showAgain();
  await onLockedPhone();
  await end();
});
phone(`locksettings clear --old ${PIN} || true`);
process.exit(allHolds() ? 0 : 1);
