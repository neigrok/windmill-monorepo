// Goes through the app on a phone as a person does, and says where it stands otherwise than it should: the way in; the
// rooms and You by their menu; every way back, the gesture and its preview among them; what You offers; a routine that is
// made and outlives the app; the page and the one beneath it after Android has ended the app; the app's own language; a
// phone turned on its side; and a wide window.
//
//   node drive/app.mjs [--abi arm64-v8a] [--built]
//
// Pictures of what it saw lie in build/drive afterwards. It leaves the phone's settings as it found them.

import { mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';

import { allHolds, APP, installProbe, keepMoment, OPTIONS, phone, picture, pictures, say, screen, within } from './phone.mjs';
import { Walk } from './walk.mjs';

const GESTURES = 'com.android.internal.systemui.navbar.gestural';
const BACK = 4;
const HOME = 3;
const END = 123;
const DELETE = 67;
const ESCAPE = 111;
const ALL_APPS = 284;

// The first Android, by the number of its SDK, that has each.
const LIFE_AFTER_BACK = 31;
const OWN_LANGUAGE = 33;
const PREVIEW_OF_BACK = 34;

const { values: asked } = parseArgs({ options: OPTIONS });

const size = () => phone('wm size').match(/(\d+)x(\d+)/).slice(1).map(Number);
const find = (said, where = () => true) => screen().find((part) => part.said === said && where(part));
const words = () => screen().map((part) => part.said).join(', ');
const inBar = ({ y }) => y < size()[1] * 0.15;
const atSide = ({ x }) => x < size()[0] * 0.2;

async function shows(said, where) {
  return (await within(10_000, () => find(said, where))) !== null;
}

function touch(part, said) {
  if (part === null) throw new Error(`no ${said} on the screen, only: ${words()}`);
  phone(`input tap ${part.x} ${part.y}`);
}

const tap = async (said, where) => touch(await within(10_000, () => find(said, where)), said);

// What still moves stands elsewhere by the time the finger comes, so it is touched only once it was twice in one place.
function onceStill(said, where) {
  let last;
  return within(20_000, () => {
    const before = last;
    last = find(said, where);
    return last && last.x === before?.x && last.y === before?.y ? last : null;
  });
}

const press = (key) => phone(`input keyevent ${key}`);
const inFront = () => new RegExp(`ResumedActivity.*${APP}/`).test(phone('dumpsys activity activities'));
const openApp = () => phone(`am start -n ${APP}/.MainActivity`);

// A finger at half the height, and how far from the left edge it is, as a part of the screen's width.
const finger = (does, far) => {
  const [width, height] = size();
  phone(`input motionevent ${does} ${Math.max(1, Math.round(width * far))} ${Math.round(height / 2)}`);
};
const swipe = (...ends) => {
  const [width, height] = size();
  const places = ends.flatMap(([across, down]) => [Math.max(1, Math.round(width * across)), Math.round(height * down)]);
  phone(`input swipe ${places.join(' ')} 300`);
};
const swipeBack = () => swipe([0, 0.5], [0.5, 0.5]);

// A page turns at a flick, or where it is let go past its half. A machine that halts for a moment makes a flick into a
// finger that stood still, so this one goes past the half and needs no speed.
const drawPageAway = () => {
  finger('DOWN', 0.8);
  for (const far of [0.6, 0.4, 0.2, 0.1]) finger('MOVE', far);
  finger('UP', 0.1);
};

const icon = () => find('Windmill', ({ isField }) => !isField);

// A home screen does not hear every swipe, so each second time the key for the list of all apps asks it, which Android 11
// does not have yet.
async function openAllApps() {
  press(HOME);
  await sleep(1_000);
  const atHome = words();

  for (let tries = 0; tries < 10 && !icon(); tries += 1) {
    if (tries % 2 === 1 && words() === atHome) press(ALL_APPS);
    else swipe([0.5, 0.7], [0.5, 0.1]);
    await sleep(3_000);
  }
}

// The whole name, in place of the letter that a tap has written.
async function searchByName(field) {
  touch(field);
  press(END);
  for (const _ of field.said) press(DELETE);
  phone('input text Windmill');
  await within(10_000, icon);
}

// As a person does, out of the list of all apps. Android keeps an app after its last Back only where the home screen
// has opened it. The list may raise its keyboard under the finger, soon after a start of the phone above all, and a
// letter is typed instead, which may leave no icon of ours. Whatever a tap has opened, only our own app in front ends this.
// A home screen may tell of an icon that it does not show, so what stood there before a fruitless tap is kept as well.
let fruitless = 0;
async function openByIcon() {
  await openAllApps();

  for (let taps = 0; taps < 3; taps += 1) {
    if (taps > 0) {
      const field = icon() ? null : screen().find((part) => part.isField);
      if (field) await searchByName(field);
      if (!icon()) await openAllApps();
    }
    const still = await onceStill('Windmill', ({ isField }) => !isField);
    const stood = picture();
    touch(still, 'Windmill');
    if (await within(10_000, inFront)) return;

    fruitless += 1;
    console.log(`         the tap on the icon at ${still.x}, ${still.y} opened nothing`);
    writeFileSync(join(pictures, `app-icon-${fruitless}-before.png`), stood);
    keepMoment(`icon-${fruitless}`);
  }
}

let taken = 0;
async function keepPicture(name) {
  await sleep(1_000);
  taken += 1;
  writeFileSync(join(pictures, `${taken}-${name}.png`), picture());
}

async function comeIn() {
  console.log('\nThe way in');
  await openByIcon();
  say(await shows('Three ways to grow.'), 'the app opens on its introduction');
  await keepPicture('introduction');

  await tap('Next');
  say(await shows('Map what you’re learning.'), 'Next turns a page');
  drawPageAway();
  say(await shows('A page a night.'), 'and so does a finger');
  swipeBack();
  say((await shows('Map what you’re learning.')) && inFront(), 'the gesture of Back turns one back');

  await tap('Skip');
  say(await shows('Where to start?'), 'Skip leads to the choice of a room');
  await keepPicture('where-to-start');
  await tap('Journal');
  await new Walk('app').leaveEchoesOff();
  say(await shows('Journal', inBar), 'and the choice has led into the journal');
  await keepPicture('journal');
}

async function goThroughRooms() {
  console.log('\nThe rooms and You');

  await tap('Journal', inBar);
  say(await shows('You'), 'the symbol of the room opens the menu');
  await keepPicture('menu');

  press(BACK);
  say((await shows('Journal', inBar)) && !find('You') && inFront(), 'Back closes the menu and nothing else');

  await tap('Journal', inBar);
  await shows('You');
  press(ESCAPE);
  say((await shows('Journal', inBar)) && !find('You') && inFront(), 'and so does Escape on a keyboard');

  await tap('Journal', inBar);
  await tap('Gym');
  say(await shows('Hi, I’m Coach. I can help you with:'), 'the menu leads to the gym, where Coach speaks first');
  await keepPicture('gym');
  await tap('Routines');
  say(await shows('Routines', inBar), 'and the routines stand behind their name at the foot');

  const log = find('The log');
  await tap('Gym', inBar);
  await shows('You');
  phone(`input tap ${log.x} ${log.y}`);
  say((await shows('Routines', inBar)) && !find('You'), 'a tap beside the menu closes it and presses nothing there');
}

async function goBack() {
  console.log('\nThe ways back');
  await tap('The log');
  say(await shows('The log', inBar), 'the log stands behind its name at the foot');
  press(BACK);
  say(await shows('Routines', inBar), 'Back leads from the log to the routines');

  await tap('Gym', inBar);
  await tap('You');
  say(await shows('You', inBar), 'the menu leads to You');
  await keepPicture('you');

  if (version >= PREVIEW_OF_BACK) {
    finger('DOWN', 0);
    for (const far of [0.05, 0.1, 0.2, 0.3, 0.4]) finger('MOVE', far);
    await keepPicture('preview-of-back');
    say(find('You') && find('Routines'), 'the gesture shows the room beneath You while the finger is down');

    for (const far of [0.3, 0.1, 0]) finger('MOVE', far);
    finger('UP', 0);
    say(await shows('You', inBar), 'a finger that goes back to the edge leaves You where it is');
  }

  swipeBack();
  say(await shows('Routines', inBar), 'the gesture leads from You to the room beneath');

  await tap('Gym', inBar);
  await shows('You');
  swipeBack();
  say((await shows('Routines', inBar)) && !find('You') && inFront(), 'over the open menu it closes the menu alone');
}

async function lookAtYou() {
  console.log('\nYou');
  await tap('Gym', inBar);
  await tap('You');
  await shows('You', inBar);

  await tap('Appearance');
  await shows('Dark');
  await keepPicture('appearance');
  await tap('Dark');
  say((await shows('Dark')) && !find('System'), 'the appearance is Dark once it is chosen');
  await keepPicture('you-dark');

  await tap('About Windmill');
  say(await shows('Three ways to grow.'), 'About Windmill has the introduction again');
  await keepPicture('about-windmill');
  await tap('Back');
  say(await shows('You', inBar), 'and its arrow leads back to You');

  await tap('Appearance');
  await tap('System');
  say((await shows('System')) && !find('Dark'), 'and the phone decides once more');
  press(BACK);
  await shows('Routines', inBar);
}

async function makeRoutine() {
  console.log('\nA routine');
  await tap('New routine');
  await tap('Add movement');
  await tap('Back Squat');
  await tap('Add');
  await tap('Routine name');
  await sleep(2_000);
  phone('input text Big%sday');
  await keepPicture('new-routine');
  await tap('Save');
  say((await shows('Big day')) && (await shows('Routines', inBar)), 'a routine stands in the list once it is saved');

  phone(`am force-stop ${APP}`);
  await openByIcon();
  say(await shows('Big day'), 'and is there when the app is opened again');
  await keepPicture('routines');
}

async function comeBackAfterItsEnd() {
  console.log('\nAfter Android has ended the app');
  await tap('Gym', inBar);
  await tap('You');
  await shows('You', inBar);
  press(HOME);
  const ended = await within(20_000, () => {
    phone(`am kill ${APP}`);
    return !phone(`pidof ${APP} || true`);
  });
  say(ended !== null, 'Android ends it once it is out of sight');

  await openByIcon();
  say(await shows('You', inBar), 'it stands on You again');
  press(BACK);
  say(await shows('Routines', inBar), 'with the gym beneath');

  swipeBack();
  say((await within(10_000, () => !inFront())) !== null, 'the last Back leaves the app');

  await openByIcon();
  if (version >= LIFE_AFTER_BACK) {
    say(await shows('Routines', inBar), 'which stands in the gym still when it is opened again');
  } else {
    say(await shows('Routines', inBar), 'which opens in the gym, where it was left');
  }
}

async function speakItsOwnLanguage() {
  console.log('\nIts own language');
  await tap('Gym', inBar);
  await tap('You');
  await shows('You', inBar);

  phone(`cmd locale set-app-locales ${APP} --locales id`);
  say(await shows('Kamu', inBar), 'the page in front stays, and speaks Indonesian, whose code has changed');
  phone(`cmd locale set-app-locales ${APP} --locales de`);
  say(await shows('Profil', inBar), 'and German');
  await keepPicture('german');

  // Which of them is marked there is not asked: after its start Android 17 marks none for a while, whatever the app has
  // done, and even before it was ever opened.
  phone(`am start -a android.settings.APP_LOCALE_SETTINGS -d package:${APP}`);
  say(await shows('Deutsch'), "Android's own page offers the app's languages");
  await keepPicture('the-system-s-page');
  phone(`cmd locale set-app-locales ${APP} --locales ''`);
}

async function lieOnItsSide() {
  console.log('\nOn its side');
  phone(`pm clear ${APP}`);
  phone('settings put system accelerometer_rotation 0');
  phone('settings put system user_rotation 1');
  openApp();
  await sleep(3_000);
  say(await shows('Three ways to grow.'), 'an app with nothing kept begins with its introduction');
  await keepPicture('introduction-on-its-side');

  await tap('Skip');
  await shows('Where to start?');
  await keepPicture('where-to-start-on-its-side');
  await tap('Roadmap');
  say(await shows('Roadmap', inBar), 'the rooms are rows, and a row leads into its room');

  await tap('Roadmap', inBar);
  await tap('Gym');
  await tap('The log');
  say(await shows('The log', inBar), 'the gym is whole, and its last place can be reached');
  await keepPicture('on-its-side');
  phone('settings put system user_rotation 0');
}

// Everything drawn smaller makes a wide window of any phone.
async function standInWideWindow() {
  console.log('\nIn a wide window');
  phone(`wm density ${Math.floor((size()[0] * 160) / 700)}`);
  say(await shows('The log', atSide), "the names of the gym's places stand at its side");
  await keepPicture('wide');
}

rmSync(pictures, { recursive: true, force: true });
mkdirSync(pictures, { recursive: true });
await installProbe(asked);
phone(`pm clear ${APP}`);
phone('logcat -b crash -c');

const version = Number(phone('getprop ro.build.version.sdk'));
const turns = phone('settings get system accelerometer_rotation');
const byGesture = phone('cmd overlay list').includes(`[x] ${GESTURES}`);

try {
  if (!byGesture) phone(`cmd overlay enable ${GESTURES}`);
  await sleep(3_000);

  await comeIn();
  await goThroughRooms();
  await goBack();
  await lookAtYou();
  await makeRoutine();
  await comeBackAfterItsEnd();
  if (version >= OWN_LANGUAGE) await speakItsOwnLanguage();
  await lieOnItsSide();
  await standInWideWindow();
} catch (error) {
  say(false, error.message);
} finally {
  phone('wm density reset');
  if (!byGesture) phone(`cmd overlay disable ${GESTURES}`);
  phone('settings put system user_rotation 0');
  phone(`settings put system accelerometer_rotation ${turns}`);
}

const crashes = phone('logcat -b crash -d -v raw');
const whole = !crashes.includes(APP);
say(whole, `the app has not crashed on the way${whole ? '' : `:\n${crashes}`}`);
process.exit(allHolds() ? 0 : 1);
