// Trains on a phone without opening the app, and says where it stands otherwise than it should: the right to notify is
// asked at the first start alone; a set is logged from the notification with the app's process dead, once for a tap and
// once for a double one; the app opened afterwards shows it; what is swiped away can be had again; a locked phone shows as
// much as its person allows; the tile and the launcher's shortcut do what they say. It tells how long a set takes from a
// dead process.
//
//   node drive/outside.mjs [--abi arm64-v8a] [--built]
//
// Pictures of what it saw lie in build/drive afterwards. It clears what the app has kept. An emulator it locks with a PIN and
// gives our tile, and takes both away again. On a phone that somebody carries it leaves that part out.

import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';

import { allHolds, APP, colours, installProbe, isEmulator, isLocked, keyboardIsUp, OPTIONS, phone, PIN, say, screen, screenAtRest, TILE, windowInFront, within } from './phone.mjs';
import { ECHOES_ASKED, openApp, Walk } from './walk.mjs';

const ROUTINE = 'Big day';
const WAIT = 20_000;

const { values: asked } = parseArgs({ options: OPTIONS });
await installProbe(asked);
const walk = new Walk('outside');
const sdk = Number(phone('getprop ro.build.version.sdk'));
const [width, height] = phone('wm size').match(/\d+x\d+/g).at(-1).split('x').map(Number);

// What Android holds of our notification, or nothing. Another app's is told in the same list.
function card() {
  const records = phone('dumpsys notification --noredact').split(/^ {4}NotificationRecord\(/m);
  const ours = records.find((record) => record.includes(`pkg=${APP} `));
  if (!ours) return null;

  const said = (name) => new RegExp(`android\\.${name}=\\w+ \\((.*)\\)`).exec(ours)?.[1] ?? '';
  return { title: said('title'), text: said('text'), record: ours };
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
  say(ended !== null, 'the process of the app is dead');
}

// Where the buttons of the card are in the open shade. Beside the card's clock, which beats each second, Android hardly ever
// reads the shade. So on GitHub's emulators, whose screen is 320 by 640, they are known from its pictures, by the version of
// Android, and on Android 11 only how far from the left; elsewhere they are looked for until one look succeeds, and remembered, for every card is as high.
const onEmulators = {
  30: { log: { x: 43 }, open: { x: 110 }, arrow: { x: 289 } },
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

// On Android 11 the card may stand under Android's own word about a keyboard, or be folded, and the order in which Android
// tells of the two is not the one it shows. So there it is found by its green, which nothing else in the shade has: its
// symbol at the left, and further down the words of its buttons, unless it is folded.
function greensOfTheCard() {
  const drawn = colours();
  const isGreen = (x, y) => {
    const [red, green, blue] = drawn.at(x, y);
    return green - red > 60 && Math.abs(green - blue) < 40 && red < 90;
  };

  const marks = [];
  for (let y = 0; y < drawn.height; y += 1) {
    const greens = Array.from({ length: 150 }, (_, x) => x).filter((x) => isGreen(x, y));
    if (greens.length === 0) continue;

    const mark = marks.at(-1);
    if (mark && y - mark.bottom <= 3) Object.assign(mark, { bottom: y, right: Math.max(mark.right, greens.at(-1)) });
    else marks.push({ top: y, bottom: y, right: greens.at(-1) });
  }

  const middle = (mark) => mark && Math.round((mark.top + mark.bottom) / 2);
  return { symbol: middle(marks.find(({ right }) => right < 40)), buttons: middle(marks.find(({ right }) => right > 100)) };
}

// The same twice, for the shade may still move.
function cardAtRest(holds) {
  let last;
  return within(WAIT, () => {
    const before = last;
    last = greensOfTheCard();
    return holds(last) && last.symbol === before?.symbol && last.buttons === before?.buttons ? last : null;
  });
}

// On a locked phone Android 11 answers the first tap on a card's arrow with "Tap again", and unfolds the card at a second one
// within 1.2 seconds.
function tapArrow({ x, y }) {
  const tap = `input tap ${x} ${y}`;
  phone(isLocked() ? `${tap}; ${tap}` : tap);
}

async function placeInShade(button) {
  if (button.y !== undefined) return button;

  const isThere = ({ symbol }) => symbol !== undefined;
  const isUnfolded = (seen) => seen.buttons !== undefined;
  let card = await cardAtRest(isThere);
  for (let tries = 0; tries < 3 && card !== null && !isUnfolded(card); tries += 1) {
    console.log('         the card is folded, so it is unfolded');
    tapArrow({ x: buttons.arrow.x, y: card.symbol });
    await within(5_000, () => isUnfolded(greensOfTheCard()));
    card = await cardAtRest(isThere);
  }

  if (card === null) throw new Error('the card is not in the picture of the shade');
  if (!isUnfolded(card)) throw new Error('the card in the shade does not unfold');
  return { x: button.x, y: card.buttons };
}

// What the finger met is seen best in what stands there now.
async function tapInCard(button, hasWorked) {
  const { x, y } = await placeInShade(button);
  tapAt({ x, y });
  if (await within(10_000, hasWorked)) return;

  console.log(`         nothing came of the tap at ${x}, ${y}: the card says "${card()?.text}", with ${windowInFront()}`);
  await walk.keepPicture('missed');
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
  say(!screen().some(({ said }) => said.includes('send you notifications')), 'nobody is asked before a workout');
  await walk.tap(ROUTINE);
  await walk.tap('Start');
  await walk.shows('Set 1, current');

  if (sdk >= 33) {
    say(await walk.shows('Show this workout on the lock screen?'), 'the workout asks to be shown on the lock screen');
    say(card() === null, 'and shows nothing before that is answered');
    await walk.keepPicture('question');
    await walk.tap('Show');
    say(await walk.holds('send you notifications'), 'then Android asks');
    await walk.keepPicture('android-asks');
    await walk.tap('Allow');
    say(await walk.isGone('Show this workout on the lock screen?'), 'and once it is answered the line is gone');
  }
  say(await waitsFor(1), 'the notification tells the first set');

  const { record } = card();
  say(/mSound=\s*(null|,|$)/m.test(record) || record.includes('sound=null'), `without a sound: ${/flags=\S+/.exec(record)?.[0]}`);
}

async function logWithoutTheApp() {
  console.log('\nA set with the process dead');
  await killProcess();
  phone('logcat -b events -c');
  await openCard();
  await walk.keepPicture('shade');
  say(isDead(), 'and stays dead while the shade is open');
  await tapInCard(buttons.log, () => card()?.text.endsWith('Set 2'));
  say(await waitsFor(2), 'the card goes on to the second set');
  toldTimes();
  await walk.keepPicture('shade-after');

  await sleep(2_000);
  const { x, y } = await placeInShade(buttons.log);
  phone(`input tap ${x} ${y} & input tap ${x} ${y}; wait`);
  say(await waitsFor(3), 'a double tap logs one more');
  await sleep(3_000);
  say(await waitsFor(3), 'and no other');
  await closeShade();

  await openApp();
  say(await walk.shows('Set 3, current'), 'the app opened afterwards waits for the third set');
  say((await walk.shows('Set 1, logged')) && (await walk.shows('Set 2, logged')), 'and shows the two');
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
  say(await walk.shows('Set 3, current'), 'Open leads to the workout, which was hidden');

  await hideWorkout();
  phone('settings put system accelerometer_rotation 0; settings put system user_rotation 1');
  await sleep(4_000);
  say((await walk.shows('Big day')) && !walk.find('Log set'), 'and not again as the phone is turned');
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
  say((await isGone(150)) || (await isGone(300)) || (await isGone(600)), 'the card is gone');
  await closeShade();
}

async function showAgain(isInJournal) {
  if (sdk < 34) return;

  console.log('\nShown again');
  phone(`am force-stop ${APP}`);
  await openApp();
  if (isInJournal) {
    await walk.place('Write');
    // Longer than the question waits for the answers of an account.
    await sleep(5_000);
    say(!walk.find(ECHOES_ASKED), 'the journal has its answer about echoes, and does not ask again');
    await walk.tap('Journal');
    await walk.tap('Gym');
  }
  const row = await within(WAIT, () => screen().filter(({ said }) => said === ROUTINE).at(1));
  if (row === null) throw new Error(`no open workout beside its routine, only: ${screen().map(({ said }) => said).join(', ')}`);
  tapAt(row);
  await walk.tap('This workout');
  say(await walk.shows('Notification off'), 'the workout says that its notification is off');
  await walk.keepPicture('notification-off');
  await walk.tap('Show');
  say(await waitsFor(3), 'and Show brings it back');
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
const allowOnLockScreen = (isWhole) =>
  phone(`settings put secure lock_screen_show_notifications 1; settings put secure lock_screen_allow_private_notifications ${isWhole ? 1 : 0}`);

// What a locked phone that hides what is sensitive may show, by Android's own record of the card: its public face, and that
// alone while the card is private. Android 11 writes only that there is such a face, and OutsideTest holds its words.
function sayWhatStrangersMayRead() {
  const { record } = card() ?? {};
  const visibility = / vis=(\w+)/.exec(record)?.[1];
  if (visibility === undefined) return say(false, `the record of the card could not be read: ${record?.slice(0, 300)}`);
  const hasFace = / publicVersion=Notification\(/.test(record);
  say(visibility === 'PRIVATE' && hasFace, `the card is ${visibility}, ${hasFace ? 'with' : 'without'} a public face`);
  if (sdk < 34) return;

  const told = /publicNotification=\n([^]*?)\n {6}stats=/.exec(record)?.[1];
  if (told === undefined) return say(false, `the record of the public face could not be read: ${record.slice(0, 300)}`);
  const [title, text] = ['title', 'text'].map((name) => new RegExp(`android\\.${name}=\\w+ \\((.*)\\)`).exec(told)?.[1]);
  const isOfTheSet = /kg ×|Back Squat|Set \d|Log set/.test(told);
  say(title === ROUTINE && text === undefined && !isOfTheSet, `strangers may read "${title}" and ${text === undefined ? 'no text' : `"${text}"`}${isOfTheSet ? ', and of the set' : ''}`);
}

async function onLockedPhone() {
  console.log('\nOn a locked phone');
  if (!isEmulator()) {
    console.log('         this phone keeps its own lock, so it is not seen');
    return;
  }

  phone(`cmd statusbar add-tile ${TILE}`);
  phone(`locksettings set-pin ${PIN}`);

  allowOnLockScreen(true);
  await killProcess();
  await lock();
  say(isLocked(), 'the phone is locked');
  await walk.keepPicture('locked');
  await openCard();
  for (const arrow of buttons.arrows ?? []) tapAt(arrow);
  await walk.keepPicture('locked-shade');
  for (let tries = 0; tries < 3 && !card()?.text.endsWith('Set 4'); tries += 1) {
    await tapInCard(buttons.locked ?? buttons.log, () => card()?.text.endsWith('Set 4'));
  }
  say(await waitsFor(4), 'one that shows everything logs the third set');
  say(isLocked(), 'and stays locked');

  await sleep(2_000);
  phone(`cmd statusbar click-tile ${TILE}`);
  say(await waitsFor(5), 'its tile logs the fourth');

  allowOnLockScreen(false);
  await lock();
  await sleep(2_000);
  await walk.keepPicture('locked-hiding');
  sayWhatStrangersMayRead();

  // The tile showed a set until now, so the first tap only draws it as this phone wants it.
  const before = card()?.text;
  phone('cmd statusbar expand-settings');
  await sleep(2_000);
  for (const _ of [1, 2]) {
    phone(`cmd statusbar click-tile ${TILE}`);
    await sleep(4_000);
  }
  say(card()?.text === before, 'and its tile logs nothing while it is locked');
  await walk.keepPicture('tile-asks');

  // The tile has asked for the PIN. Where it has not, the phone is unlocked by itself, and no set may follow.
  await unlock();
  if (isLocked()) {
    console.log('         the tile did not ask for the PIN');
    phone('input keyevent KEYCODE_MENU');
    await sleep(2_000);
    await unlock();
  }
  say((await within(WAIT, () => !isLocked())) !== null, 'it is unlocked');
  await sleep(3_000);
  say(await waitsFor(6), 'and then the set is logged that the tile was tapped for');
}

// Answers whether it has led into the journal, where the app opens again then.
async function shortcuts() {
  console.log('\nThe launcher');
  const offered = phone(`dumpsys shortcut`);
  say(offered.includes('Open workout'), 'the launcher is offered the open workout');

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
  const isOpen = Boolean(isMenuOpen());
  say(isOpen, 'a long press on the icon shows Write tonight and Open workout');
  if (!isOpen) return false;

  await walk.tap('Write tonight');
  await walk.leaveEchoesOff();
  say((await within(WAIT, keyboardIsUp)) !== null, 'Write tonight leads to the journal, and the keyboard comes by itself');

  // It says that it is up before it takes letters.
  await sleep(2_000);
  phone('input text Small%stask');
  say(await walk.shows('Small task'), 'for tonight to be written on');
  await walk.keepPicture('write-tonight');
  return true;
}

async function end() {
  console.log('\nIts end');
  await killProcess();
  await openCard();
  await walk.keepPicture('at-the-end');
  await tapInCard(buttons.open, () => !isDead());
  await walk.tap('Finish');
  await walk.shows('Done');
  say((await within(WAIT, () => card() === null)) !== null, 'the notification goes with the workout');
}

phone(`pm clear ${APP}`);

try {
  await walk.run(async () => {
    console.log('\nA routine');
    await walk.makeRoutine(ROUTINE);
    await firstStart();
    await logWithoutTheApp();
    await openFromTheCard();
    await swipeAway();
    const isInJournal = await shortcuts();
    await showAgain(isInJournal);
    await onLockedPhone();
    await end();
  });
} finally {
  if (isEmulator()) phone(`cmd statusbar remove-tile ${TILE}; locksettings clear --old ${PIN} || true`);
}
process.exit(allHolds() ? 0 : 1);
