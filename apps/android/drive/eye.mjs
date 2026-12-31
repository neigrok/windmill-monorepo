// What stands on the screen, and what Android tells TalkBack, as the eye sees both (apps/android/eye): a small app of the
// drives' own that stays on the phone while a drive goes on. No build of ours holds it.

import { spawnSync } from 'node:child_process';
import { join } from 'node:path';

import { adb, isEmulator, phone, project, timed } from './cable.mjs';

const EYE = 'works.windmill.eye';
export const EYE_APK = join(project, 'eye/build/outputs/apk/debug/eye-debug.apk');
const PORT = 8973;

// curl's own numbers for an answer that came and for one that says there is nothing.
const TOLD = 0;
const NOTHING_TO_TELL = 22;

const curl = (what) =>
  timed('questions to the eye', () =>
    spawnSync('curl', ['--silent', '--fail', '--max-time', '20', `http://127.0.0.1:${PORT}/${what}`], {
      encoding: 'utf8',
      maxBuffer: 64 * 1024 * 1024,
    }),
  );
const pause = (ms) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);

// It runs until it is stopped, so nothing waits for its end.
function openEye() {
  adb('install', '-r', EYE_APK);
  adb('forward', `tcp:${PORT}`, 'localabstract:windmill-eye');
  phone(`nohup am instrument -w ${EYE}/.Eye </dev/null >/dev/null 2>&1 &`);

  for (const end = Date.now() + 20_000; Date.now() < end; pause(100)) {
    if ([TOLD, NOTHING_TO_TELL].includes(curl('screen').status)) return;
  }
  throw new Error('the eye does not open on this phone');
}

export const closeEye = () => phone(`am force-stop ${EYE}`);

// A phone that somebody carries keeps nothing of it.
let isOpen = false;
process.once('exit', () => {
  if (!isOpen) return;

  if (isEmulator()) closeEye();
  else phone(`pm uninstall ${EYE}`);
});

function ask(what) {
  const known = curl(what);
  if (known.status === TOLD) return JSON.parse(known.stdout);
  if (known.status === NOTHING_TO_TELL) return null;

  if (isOpen) console.log(`         the eye has gone, as curl says by ${known.status}, and is opened anew`);
  openEye();
  isOpen = true;
  const { status, stdout } = curl(what);
  return status === TOLD ? JSON.parse(stdout) : null;
}

// What Android has told TalkBack since this was last asked.
export const announced = () => ask('announced');

// The first part is the window. What was moved out of it, or has no area, is told like the rest, but nobody sees it and no tap
// reaches it. A space that no line may end at is read like any other. An empty field may give TalkBack its name as its text,
// so whether it is empty is what Android says of it.
function seen(told) {
  const [windowLeft, windowTop, windowRight, windowBottom] = told[0].place;
  const words = (text) => text.replaceAll('\u00A0', ' ');

  return told.flatMap(({ text, says, isField, isEmpty, isFocused, place: [left, top, right, bottom] }) => {
    const isOutside = right <= windowLeft || left >= windowRight || bottom <= windowTop || top >= windowBottom;
    if (left >= right || top >= bottom || isOutside) return [];

    return { text: words(text), says: words(says), isField, isEmpty, isFocused, x: (left + right) / 2, y: (top + bottom) / 2 };
  });
}

// What moved last where the screen did not come to rest.
let unrest = '';

// A screen is at rest that says the same in the same places twice, with a moment between. Both looks may fall before what was
// done shows on it, so a step that follows a tap waits for what it expects, and never for rest alone.
function partsAtRest(waitMs) {
  const MOMENT_MS = 300;
  const inLines = (told) => (told ?? []).map((part) => JSON.stringify(part));

  let last = ask('screen');
  for (const end = Date.now() + waitMs; Date.now() < end; ) {
    pause(MOMENT_MS);
    const now = ask('screen');
    const [before, after] = [inLines(last), inLines(now)];
    const moved = [...after.filter((part) => !before.includes(part)), ...before.filter((part) => !after.includes(part))];
    if (now !== null && last !== null && moved.length === 0) return seen(now);

    unrest = now === null ? 'no window has the focus' : moved.slice(0, 6).join('\n');
    last = now;
  }
  return null;
}

export function parts() {
  const atRest = timed('looks', () => partsAtRest(60_000));
  if (atRest === null) throw new Error(`the screen has not come to rest: ${unrest}`);
  return atRest;
}

// What stands on the screen, as TalkBack would find it: its words, where each is, and whether it is a field to write in.
const inWords = (atRest) =>
  atRest.flatMap(({ text, says, isField, x, y }) => (text || says ? [{ said: text || says, isField, x, y }] : []));
export const screen = () => inWords(parts());

// The same, or nothing where it moves for longer than one waits here.
export function screenAtRest() {
  const atRest = timed('looks', () => partsAtRest(10_000));
  return atRest && inWords(atRest);
}
