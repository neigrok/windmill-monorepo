// The phone on the cable, for every drive: the build that goes onto it, the way to it, and what is found on it.

import { execFileSync, spawnSync } from 'node:child_process';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

export const APP = 'works.windmill.app';
export const COLLECTOR_PORT = 8971;

const project = join(import.meta.dirname, '..');
export const sdk = process.env.ANDROID_HOME ?? join(homedir(), 'Library/Android/sdk');
export const outputs = join(project, 'app/build/outputs');

// What every drive may be asked: --built takes the app as it was last built, and --abi names the phone's processor.
export const OPTIONS = {
  abi: { type: 'string', default: 'arm64-v8a' },
  built: { type: 'boolean', default: false },
};

// A phone's log is longer than the megabyte Node keeps of an answer by itself.
const wire = (command, encoding) =>
  execFileSync(join(sdk, 'platform-tools/adb'), command, { encoding, maxBuffer: 256 * 1024 * 1024 });
export const adb = (...command) => wire(command, 'utf8');
export const phone = (command) => adb('shell', command).trim();
export const picture = () => wire(['exec-out', 'screencap', '-p'], 'buffer');

export async function within(waitMs, look) {
  for (const end = Date.now() + waitMs; Date.now() < end; await sleep(500)) {
    const found = look();
    if (found) return found;
  }
  return null;
}

const isInFront = (page) =>
  phone('dumpsys activity activities')
    .split('\n')
    .some((line) => line.includes('ResumedActivity') && line.includes(` ${page} `));

// Starts a page of the app and waits until it is in front. Android may still be ending the app that was there before a
// clearing, and then takes the new one with it, or puts the old page back: so this one is started once more, and that is said.
export async function open(page, extras = '') {
  const start = () => phone(`am start -W -n ${page} ${extras}`);

  start();
  if (await within(5_000, () => isInFront(page))) return;

  console.log('         the app was not in front once it had started, so it is started again');
  start();
  await within(5_000, () => isInFront(page));
}

// What stands on the screen, as TalkBack would find it: its words, and where each is.
export function screen() {
  for (let tries = 0; tries < 5; tries += 1) {
    const parts = screenAtRest();
    if (parts !== null) return parts;
  }
  throw new Error('the screen has not come to rest');
}

// Holds the system's own screen still for moments, from which Android may read it although a clock beats there. Only an
// emulator lets the shell do so; elsewhere it changes nothing.
const HOLDING_THE_SHADE =
  'ui=$(pidof com.android.systemui); (for i in 1 2 3 4 5; do su 0 kill -STOP $ui; sleep 1.6; su 0 kill -CONT $ui; sleep 0.4; done) >/dev/null 2>&1 &';

// The same by one look, or nothing where the screen moved for as long as Android waits.
export function screenAtRest({ isShadeHeld = false } = {}) {
  const file = '/sdcard/windmill.xml';
  const attribute = (node, name) => new RegExp(`${name}="([^"]*)"`).exec(node)[1];

  // While something on the screen still moves Android writes nothing, and what it wrote before is of another screen.
  const beside = isShadeHeld ? HOLDING_THE_SHADE : '';
  const written = phone(`rm -f ${file}; ${beside} uiautomator dump ${file} >/dev/null 2>&1; wait; cat ${file} 2>/dev/null || true`);
  if (!written) return null;

  return [...written.matchAll(/<node [^>]*>/g)].flatMap(([node]) => {
    const [left, top, right, bottom] = attribute(node, 'bounds').match(/\d+/g).map(Number);
    const said = attribute(node, 'text') || attribute(node, 'content-desc');
    return said ? [{ said, x: (left + right) / 2, y: (top + bottom) / 2 }] : [];
  });
}

// Waits for a phone and puts the probe on it, which is the release with the probe's own page beside it.
export function installProbe({ abi, built }) {
  if (!built) {
    const dsn = `http://probe@127.0.0.1:${COLLECTOR_PORT}/1`;
    const build = [':app:assembleProbe', `-Pwindmill.sentryDsn=${dsn}`, `-Pwindmill.abis=${abi}`];
    const ended = spawnSync(join(project, 'gradlew'), build, { cwd: project, stdio: 'inherit' });
    if (ended.status !== 0) process.exit(1);
  }

  console.log('Waiting for a phone on the cable, with debugging allowed on it.');
  adb('wait-for-device');
  console.log(
    `${phone('getprop ro.product.manufacturer')} ${phone('getprop ro.product.model')}, ` +
      `Android ${phone('getprop ro.build.version.release')}, pages of ${phone('getconf PAGE_SIZE')} bytes`,
  );

  const processors = phone('getprop ro.product.cpu.abilist');
  if (!processors.split(',').includes(abi)) {
    console.error(`This phone does not run ${abi}. Name one of its own with --abi: ${processors}`);
    process.exit(1);
  }
  adb('install', '-r', join(outputs, 'apk/probe/app-probe.apk'));
}

const found = [];
export const say = (holds, text) => {
  found.push(holds);
  console.log(`${holds ? '  ok   ' : '  FAIL '} ${text}`);
};
export const allHolds = () => found.every(Boolean);
