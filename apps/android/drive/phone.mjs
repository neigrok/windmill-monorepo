// The phone on the cable, for every drive: the build that goes onto it, the way to it, and what is found on it.

import { execFileSync, spawnSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { basename, join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

export const APP = 'works.windmill.app';
export const COLLECTOR_PORT = 8971;

const project = join(import.meta.dirname, '..');
export const sdk = process.env.ANDROID_HOME ?? join(homedir(), 'Library/Android/sdk');
export const outputs = join(project, 'app/build/outputs');
export const pictures = join(project, 'build/drive');

// What every drive may be asked: --built takes the app as it was last built, and --abi names the phone's processor.
export const OPTIONS = {
  abi: { type: 'string', default: 'arm64-v8a' },
  built: { type: 'boolean', default: false },
};

// No answer takes a phone this long, the putting on of an app included. One that never comes would hold a drive for good.
const ANSWER_MS = 120_000;

// A phone's log is longer than the megabyte Node keeps of an answer by itself.
function wire(command, encoding, timeout = ANSWER_MS) {
  try {
    return execFileSync(join(sdk, 'platform-tools/adb'), command, { encoding, timeout, maxBuffer: 256 * 1024 * 1024 });
  } catch (error) {
    if (error.code !== 'ETIMEDOUT') throw error;
    throw new Error(`the phone has not answered in ${timeout / 1000} seconds: ${command.join(' ')}`, { cause: error });
  }
}
export const adb = (...command) => wire(command, 'utf8');
export const phone = (command) => adb('shell', command).trim();
export const picture = () => wire(['exec-out', 'screencap', '-p'], 'buffer');

// The same as bare colours, four bytes to a place, after a head whose length depends on the version of Android.
export function colours() {
  const drawn = wire(['exec-out', 'screencap'], 'buffer');
  const [width, height] = [drawn.readUInt32LE(0), drawn.readUInt32LE(4)];
  const head = drawn.length - width * height * 4;
  const at = (x, y) => {
    const place = head + (y * width + x) * 4;
    return [...drawn.subarray(place, place + 3)];
  };

  return { width, height, at };
}

// A look holds this process for as long as the phone takes over it. So the services it plays have their turn before each one,
// also where one look after the other finds what it is for.
export async function within(waitMs, look) {
  for (const end = Date.now() + waitMs; Date.now() < end; await sleep(500)) {
    await sleep(20);
    const found = look();
    if (found) return found;
  }
  return null;
}

export const keyboardIsUp = () => /mInputShown=true/.test(phone('dumpsys input_method'));
export const windowInFront = () => phone('dumpsys window').match(/mCurrentFocus=.*/)?.[0] ?? 'nothing';

// Whatever lies over the window that has the focus and takes the touches meant for it, seen or not. It is looked for the way
// Android gives a touch away, from the front window to the back, in the middle and near the top, where a message comes down.
function windowOver() {
  const told = phone('dumpsys input');
  const [width, height] = phone('wm size').match(/\d+x\d+/g).at(-1).split('x').map(Number);

  const WINDOW = /^\s+\d+: name='?(.*?)'?, (?:id|displayId)=.* touchableRegion=(\S*)/;
  // The last of these is how Android 11 writes that a window lets touches through.
  const LETS_THROUGH = /visible=false|\b(?:NOT_VISIBLE|NOT_TOUCHABLE|SPY)\b| flags=0x\w*[13579bdf]\w,/;
  const windows = told.split('\n').filter((line) => !LETS_THROUGH.test(line)).flatMap((line) => {
    const [, name, region] = WINDOW.exec(line) ?? [];
    if (name === undefined) return [];

    const places = [...region.matchAll(/\[(-?\d+),(-?\d+)\]\[(-?\d+),(-?\d+)\]/g)].map((place) => place.slice(1).map(Number));
    return [{ name, places }];
  });
  const windowAt = (x, y) =>
    windows.find(({ places }) => places.some(([left, top, right, bottom]) => left <= x && x < right && top <= y && y < bottom))?.name;

  const focused = /FocusedWindows:\s+displayId=0, name='(.*)'/.exec(told)?.[1];
  return [windowAt(width / 2, height / 8), windowAt(width / 2, height / 2)].find((name) => name !== focused) ?? null;
}

const isInFront = (page) =>
  phone('dumpsys activity activities')
    .split('\n')
    .some((line) => line.includes('ResumedActivity') && line.includes(` ${page} `));

// Starts a page of the app and waits until it is in front and nothing lies over it. Android may still be ending the app that was
// there before a clearing, and then takes the new one with it, or puts the old page back: so this one is started once more, and
// that is said. Android never answers for a page it has taken away, so its answer is not waited for without an end.
export async function open(page, extras = '') {
  const start = () => phone(`timeout 30 am start -W -n ${page} ${extras} || true`);

  start();
  if ((await within(5_000, () => isInFront(page))) === null) {
    console.log('         the app was not in front once it had started, so it is started again');
    start();
    await within(5_000, () => isInFront(page));
  }

  const over = windowOver();
  if (over === null) return;

  console.log(`         ${over} lies over the page and takes its touches, so it is waited for`);
  if ((await within(60_000, () => windowOver() === null)) === null) throw new Error(`${over} does not go away from over ${page}`);
}

// What Android said last where it did not write down the screen.
let refusal = '';

// All that stands on the screen as Android writes it down, or nothing where it moves for as long as Android waits. What it wrote
// before is of another screen, and is gone by then.
function partsAtRest() {
  const file = '/sdcard/windmill.xml';
  const answer = phone(`rm -f ${file}; uiautomator dump ${file} 2>&1; cat ${file} 2>/dev/null || true`);
  if (!answer.includes('<hierarchy')) {
    refusal = answer;
    return null;
  }

  const attribute = (node, name) => new RegExp(`${name}="([^"]*)"`).exec(node)[1];
  // What no line's end may take apart is read like any other.
  const words = (node, name) => attribute(node, name).replace(/\u00A0|&#160;/g, ' ');
  const bounds = (node) => attribute(node, 'bounds').match(/-?\d+/g).map(Number);

  const nodes = [...answer.matchAll(/<node [^>]*>/g)].map(([node]) => node);
  if (nodes.length === 0) return [];

  // The first node is the window. What was moved out of it, or has no area, is written down like the rest, but nobody sees it and
  // no tap reaches it.
  const [windowLeft, windowTop, windowRight, windowBottom] = bounds(nodes[0]);
  return nodes.flatMap((node) => {
    const [left, top, right, bottom] = bounds(node);
    const isOutside = right <= windowLeft || left >= windowRight || bottom <= windowTop || top >= windowBottom;
    if (left >= right || top >= bottom || isOutside) return [];

    return {
      text: words(node, 'text'),
      says: words(node, 'content-desc'),
      isField: attribute(node, 'class').endsWith('EditText'),
      isFocused: attribute(node, 'focused') === 'true',
      x: (left + right) / 2,
      y: (top + bottom) / 2,
    };
  });
}

export function parts() {
  for (const end = Date.now() + 60_000; Date.now() < end; ) {
    const written = partsAtRest();
    if (written !== null) return written;
  }
  throw new Error(`the screen has not come to rest: ${refusal}`);
}

// What stands on the screen, as TalkBack would find it: its words, where each is, and whether it is a field to write in.
const inWords = (written) =>
  written.flatMap(({ text, says, isField, x, y }) => (text || says ? [{ said: text || says, isField, x, y }] : []));
export const screen = () => inWords(parts());

// The same by one look, or nothing where the screen moved.
export function screenAtRest() {
  const written = partsAtRest();
  return written && inWords(written);
}

// The one a drive sets where it needs a locked phone, and takes away again. The lock of a phone that somebody carries is not
// touched: this may be its own PIN, and any other would count as a wrong try.
export const PIN = '1234';

// The same goes for our tile in the shade. While it is there Android binds it, and starts the app for it with nobody asking.
export const TILE = `${APP}/.outside.WorkoutTile`;
export const isEmulator = () => phone('getprop ro.boot.qemu; getprop ro.kernel.qemu').split('\n').includes('1');

export const isLocked = () => /mDreamingLockscreen=true|isKeyguardShowing=true|KeyguardShowing=true/.test(phone('dumpsys window'));

// What Android has yet to tell its apps may close what a drive has opened. A home screen folds its list of all apps when it
// hears that the screen went dark, and soon after a start of the phone it has heard so 41 seconds late.
function waitForBroadcasts() {
  const told = phone('timeout 60 am wait-for-broadcast-idle >/dev/null && echo told || true');
  if (told !== 'told') console.log('         Android has more to tell its apps than it could in a minute');
}

// However the drive before this one ended: the phone is awake, unlocked and upright, with its shade closed, nothing open and
// nothing that starts the app by itself.
async function bringToRest() {
  phone('input keyevent KEYCODE_WAKEUP; wm dismiss-keyguard; settings put system user_rotation 0');
  if ((await within(3_000, () => !isLocked())) === null) {
    if (!isEmulator()) throw new Error('the phone is locked. Unlock it by hand, and start the drive again');
    // Android 11 lets a phone without its PIN be opened only once it has been dark.
    const darkAndLit = 'input keyevent KEYCODE_SLEEP; sleep 2; input keyevent KEYCODE_WAKEUP; sleep 1';
    phone(`locksettings clear --old ${PIN} || true; ${darkAndLit}; wm dismiss-keyguard`);
  }
  if (isEmulator()) phone(`cmd statusbar remove-tile ${TILE}`);
  phone('cmd statusbar collapse; input keyevent KEYCODE_HOME');
  waitForBroadcasts();

  const isAtRest = () =>
    phone('dumpsys power').includes('mWakefulness=Awake') &&
    !isLocked() &&
    !/=null|NotificationShade|StatusBar/.test(windowInFront()) &&
    windowOver() === null;
  if (await within(60_000, isAtRest)) return;

  const over = windowOver();
  const why = over === null ? windowInFront() : `${over} lies over ${windowInFront()}`;
  throw new Error(`the phone does not come to rest: ${isLocked() ? 'it stays locked' : why}`);
}

// Builds the app as one of its builds, unless it is taken as it was last built. Its reports go to the other end of the cable.
export function build(name, { abi, built }) {
  if (built) return;

  const dsn = `http://probe@127.0.0.1:${COLLECTOR_PORT}/1`;
  const task = `:app:assemble${name[0].toUpperCase()}${name.slice(1)}`;
  const options = [`-Pwindmill.sentryDsn=${dsn}`, `-Pwindmill.abis=${abi}`];
  const ended = spawnSync(join(project, 'gradlew'), [task, ...options], { cwd: project, stdio: 'inherit' });
  if (ended.status !== 0) process.exit(1);
}

// Waits for a phone that runs what was built, and says which one came.
export function meetPhone({ abi }) {
  console.log('Waiting for a phone on the cable, with debugging allowed on it.');
  // A person may still be looking for the cable, so this alone is waited for without an end.
  wire(['wait-for-device'], 'utf8', 0);
  console.log(
    `${phone('getprop ro.product.manufacturer')} ${phone('getprop ro.product.model')}, ` +
      `Android ${phone('getprop ro.build.version.release')}, pages of ${phone('getconf PAGE_SIZE')} bytes`,
  );

  const processors = phone('getprop ro.product.cpu.abilist');
  if (!processors.split(',').includes(abi)) {
    console.error(`This phone does not run ${abi}. Name one of its own with --abi: ${processors}`);
    process.exit(1);
  }
}

// Android opens an app again that it renews in front of a person, and ends that one a moment later, with the one the drive
// has started by then. So none stands open.
export async function install(app) {
  phone(`am force-stop ${APP}`);
  adb('install', '-r', app);
  await bringToRest();
}

export const PROBE = join(outputs, 'apk/probe/app-probe.apk');

// Puts the probe on a phone, which is the release with the probe's own page beside it.
export async function installProbe(asked) {
  build('probe', asked);
  meetPhone(asked);
  await install(PROBE);
}

// What each thread of the app is at, in its own words, after those Android asked for where the app gave no answer. An
// emulator hands them out, and a phone does not.
function threadsOfTheApp() {
  const told = phone(`su 0 kill -3 $(pidof ${APP}) 2>/dev/null && sleep 1; su 0 sh -c 'cat /data/anr/*' 2>/dev/null || true`);
  return told.includes(APP) ? told : '';
}

// What a walk stood before, and what Android and the app said until then, while it can still be asked.
export function keepMoment(name) {
  mkdirSync(pictures, { recursive: true });
  const kept = join(pictures, `${basename(process.argv[1], '.mjs')}-${name}`);

  writeFileSync(`${kept}.png`, picture());
  writeFileSync(`${kept}.log`, adb('logcat', '-d', '-b', 'main,system,events,crash', '-t', '40000'));
  const threads = threadsOfTheApp();
  if (threads !== '') writeFileSync(`${kept}-threads.txt`, threads);
  console.log(`         kept as ${basename(kept)}, with ${windowInFront()}`);
}

const found = [];
export const say = (holds, text) => {
  found.push(holds);
  console.log(`${holds ? '  ok   ' : '  FAIL '} ${text}`);
  if (!holds) keepMoment(`fail-${found.filter((held) => !held).length}`);
};
export const allHolds = () => found.every(Boolean);
