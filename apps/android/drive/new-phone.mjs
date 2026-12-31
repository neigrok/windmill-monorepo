// Sets up a new phone from an old one through Android's own copy, on an emulator, and says where it stands otherwise than
// it should. A workout is under way with a set in it. It goes straight from phone to phone, and through a cloud copy that
// is encrypted end to end: each time the stores arrive whole and alone, and the app opens on the workout, as another phone.
// Through a cloud copy that is not encrypted nothing goes. Every file the app keeps has to be on the list below.
//
//   node drive/new-phone.mjs [--abi arm64-v8a] [--built] [--release]
//
// With --release it looks at the files of the release alone, which speaks to the real services: the emulator is cut off
// from every network before that app is put on it, until it is gone again.
//
// The new phone is the same emulator after the app was taken off it, for Android gives an app its copy as it is installed.
// Pictures of what it saw lie in build/drive afterwards.

import { execFileSync } from 'node:child_process';
import { rmSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';

import {
  adb, allHolds, APP, build, install, isEmulator, meetPhone, OPTIONS, outputs, phone, PROBE, say, sdk, within,
} from './phone.mjs';
import { openApp, Walk } from './walk.mjs';

// Whoever adds a file to the app says here whether a new phone gets it, and what Android copies stands in
// res/xml/copied_to_a_new_phone.xml. Android itself never copies the caches and no_backup.
const STORES = /^files\/stores\/(phone|gym|journal|roadmap)\/\1\.db(-wal|-shm)?$/;
const STAYS = [
  // By these words a store knows whether it is still on the phone that wrote it.
  /^no_backup\/(phone|gym|journal|roadmap)\.guard$/,
  // A photo on its way to Coach, and the reports that have not left.
  /^cache\//,
  /^code_cache\//,
  // The id that Sentry gives an installation. No report of ours holds it.
  /^files\/INSTALLATION$/,
  // That this install handed the profile of its build to Android, and what came of it. Every install does so anew.
  /^files\/profileinstaller_profileWrittenFor_lastUpdateTime\.dat$/,
  /^files\/profileInstalled$/,
];

const ROUTINE = 'Big day';
const LOCAL = 'com.android.localtransport/.LocalTransport';

const { values: asked } = parseArgs({ options: { ...OPTIONS, release: { type: 'boolean', default: false } } });
const walk = new Walk(asked.release ? 'new-phone-release' : 'new-phone');
const android = () => Number(phone('getprop ro.build.version.sdk'));

// Every file of the app but its own code, by where it lies, with what it holds.
function filesKept() {
  const find = `find /data/data/${APP} /data/user_de/0/${APP} -type f -exec sha256sum {} +`;
  const told = phone(`su 0 ${find} 2>/dev/null || true`).split('\n').filter(Boolean);

  return new Map(told.map((line) => {
    const [, holds, file] = /^(\w+)\s+(?:\/data\/data|\/data\/user_de\/0)\/[^/]+\/(.*)$/.exec(line);
    return [file, holds];
  }));
}

function sayWhatIsKept(kept) {
  const strange = [...kept.keys()].filter((file) => ![STORES, ...STAYS].some((known) => known.test(file)));
  say(strange.length === 0, `every file the app keeps is known here${strange.map((file) => `\n         not ${file}`).join('')}`);

  const products = new Set([...kept.keys()].flatMap((file) => STORES.exec(file)?.[1] ?? []));
  say(products.size === 4, `and the four stores are among them: ${[...products].join(', ')}`);
}

const storesIn = (kept) => [...kept].filter(([file]) => STORES.test(file)).map((entry) => entry.join(' ')).sort();
const guardsIn = (kept) => [...kept].filter(([file]) => file.endsWith('.guard')).map(([, holds]) => holds);

async function startWorkout() {
  console.log('\nThe old phone');
  await walk.makeRoutine(ROUTINE);
  await walk.tap(ROUTINE);
  await walk.tap('Start');
  await walk.shows('Set 1, current');
  if (android() >= 33) await walk.tap('Close');
  await logSet(1);
}

async function logSet(number) {
  await walk.tap('Log set');
  say(await walk.shows(`Set ${number}, logged`), `set ${number} is logged`);
}

// Android's transport may not stand yet when it is asked for the first time. Then nothing is copied, and the answer says so
// without a word of the app: whatever the app itself did wrong is told beside its name.
async function backUp() {
  for (let asked = 1; asked <= 3; asked += 1) {
    if (asked > 1) await sleep(5_000);

    const answer = phone(`bmgr backupnow ${APP}`);
    console.log(answer.replace(/^/gm, '         '));
    if (answer.includes(`${APP} with result: `)) return answer;
  }

  throw new Error('Android has not come to copy the app, three times over, so nothing is known of its copies');
}

// Android copies an app that nobody looks at, and ends it for that. One that was stopped from its settings it leaves out.
async function copy(parameters) {
  phone('input keyevent KEYCODE_HOME');
  await sleep(2_000);
  phone(`settings put secure backup_local_transport_parameters '${parameters}'`);
  phone(`bmgr wipe ${LOCAL} ${APP}`);
  const answer = await backUp();

  const kept = filesKept();
  sayWhatIsKept(kept);
  return { kept, answer };
}

async function setUpNewPhone() {
  adb('uninstall', APP);
  await install(PROBE);
  return filesKept();
}

async function takeAlong(way, parameters, sets) {
  console.log(`\n${way}`);
  const { kept: old } = await copy(parameters);
  const arrived = await setUpNewPhone();
  const others = [...arrived.keys()].filter((file) => !STORES.test(file));
  say(storesIn(old).join() === storesIn(arrived).join(), `${storesIn(old).length} files of the stores arrive as they were, and ${storesIn(arrived).length} are there`);
  say(others.length === 0, `and nothing beside them${others.map((file) => `\n         not ${file}`).join('')}`);

  await openApp();
  say(await walk.shows(`Set ${sets + 1}, current`), 'the app opens on the workout, which is still under way');
  say(await walk.shows(`Set ${sets}, logged`), 'with what was lifted');
  if (android() >= 33) {
    say(await walk.shows('Show this workout on the lock screen?'), 'and asks anew to show it on the lock screen, for this is another phone');
    await walk.keepPicture('opened');
    await walk.tap('Close');
  }

  const words = guardsIn(filesKept());
  say(words.length === 4 && !words.some((word) => guardsIn(old).includes(word)), 'its four stores know that they are on another phone');
  await logSet(sets + 1);
}

async function leaveBehind() {
  console.log('\nThrough a cloud copy that is not encrypted');
  const { answer } = await copy('is_encrypted=false');
  // Android asks the app first how much there is, and the transport for trials says this of nothing at all alone. One that
  // fails answers with an error.
  say(answer.includes(`${APP} with result: Transport rejected package`), 'Android found nothing of the app to copy');
  const arrived = [...(await setUpNewPhone()).keys()];
  say(arrived.length === 0, `nothing arrives${arrived.map((file) => `\n         not ${file}`).join('')}`);

  await openApp();
  say(await walk.shows('Skip'), 'and the app opens as on a phone that never had it');
}

// Android's own transport for trials keeps the copy on the phone, and plays each of the ways by its parameters. That of
// Android 11 plays neither an encrypted copy nor one between phones.
async function lookAtCopies() {
  await install(PROBE);
  await startWorkout();

  const before = phone('bmgr list transports').split('\n').find((line) => line.trim().startsWith('*'))?.replace('*', '').trim();
  phone('bmgr enable true');
  phone(`bmgr transport ${LOCAL}`);

  try {
    if (android() >= 34) {
      await takeAlong('Straight from phone to phone', 'is_device_transfer=true', 1);
      await takeAlong('Through a cloud copy that is encrypted end to end, from the phone that was set up last', 'is_encrypted=true', 2);
    }
    await leaveBehind();
  } finally {
    phone(`bmgr wipe ${LOCAL} ${APP}; settings delete secure backup_local_transport_parameters`);
    if (before) phone(`bmgr transport ${before}`);
    phone('bmgr enable false');
  }
}

// The release is built without a signature, and Android takes no app without one. The key is made for this once.
function signedRelease() {
  const [key, signed] = [join(outputs, 'key'), join(outputs, 'release.apk')];
  rmSync(key, { force: true });
  const names = ['-alias', 'drive', '-dname', 'CN=drive', '-keyalg', 'RSA', '-validity', '1'];
  execFileSync('keytool', ['-genkeypair', '-keystore', key, '-storepass', 'windmill', ...names]);

  const unsigned = join(outputs, 'apk/release/app-release-unsigned.apk');
  const signer = join(sdk, 'build-tools/37.0.0/apksigner');
  execFileSync(signer, ['sign', '--ks', key, '--ks-pass', 'pass:windmill', '--out', signed, unsigned]);
  return signed;
}

async function lookAtRelease() {
  const release = signedRelease();
  phone('cmd connectivity airplane-mode enable');

  try {
    const isCutOff = () => phone('dumpsys connectivity').includes('Active default network: none');
    if ((await within(30_000, isCutOff)) === null) throw new Error('the emulator still has a network, and the release speaks to the real services');

    await install(release);
    await startWorkout();
    sayWhatIsKept(filesKept());
  } finally {
    phone(`pm uninstall ${APP} || true`);
    phone('cmd connectivity airplane-mode disable');
  }
}

build(asked.release ? 'release' : 'probe', asked);
meetPhone(asked);
if (!isEmulator()) throw new Error('this drive takes the app off the phone and reads its folders, so it goes on an emulator alone');
phone(`pm uninstall ${APP} || true`);

await walk.run(asked.release ? lookAtRelease : lookAtCopies);
process.exit(allHolds() ? 0 : 1);
