// What the key costs a start: from the tap to the first frame, with the switch off and on, turn about.
//
//   node drive/key-start.mjs <app without the key> <app with it>
//
// This machine plays the services, which have no doors for a key yet. So with the switch on a phone whose person is signed in
// makes a key in each start and is turned away.

import { Account, CODE, USER } from './account.mjs';
import { adb, allHolds, APP, install, phone } from './phone.mjs';
import { Services, SERVICES_PORT } from './services.mjs';
import { Walk } from './walk.mjs';
import { setTimeout as sleep } from 'node:timers/promises';

const [off, on] = process.argv.slice(2);
const account = new Account();
const asked = [];
const services = new Services(null, (method, address, body) => {
  const [path] = address.split('?');
  if (path.includes('restore')) {
    asked.push(`${method} ${path}`);
    return { status: 404, told: { error: 'not-found' } };
  }

  return account.answer(method, path, body) ?? (path.includes('/v1/sync/') ? { status: 503, told: { error: 'unavailable' } } : null);
});

async function start() {
  for (let attempt = 0; attempt < 3; attempt += 1) {
    const time = /TotalTime: (\d+)/.exec(phone(`am start -S -W -n ${APP}/.MainActivity`));
    if (time !== null) return Number(time[1]);
    await sleep(3_000);
  }
  throw new Error('Android timed none of three starts');
}

async function starts(times, before) {
  const took = [];
  for (let each = 0; each < times; each += 1) {
    if (before) phone(before);
    took.push(await start());
    await sleep(1_500);
  }
  return took;
}

function told(name, took) {
  const sorted = [...took].sort((one, other) => one - other);
  const share = (part) => sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * part))];
  console.log(`${name}: ${took.length} starts, median ${share(0.5)} ms, a quarter under ${share(0.25)}, a quarter over ${share(0.75)}, longest ${sorted.at(-1)}`);
}

await services.listen();
adb('reverse', `tcp:${SERVICES_PORT}`, `tcp:${SERVICES_PORT}`);

const first = { off: [], on: [] };
const signedIn = { off: [], on: [] };
for (let round = 0; round < 4; round += 1) {
  // The one that goes first in a round goes last in the next, so whatever drifts drifts for both.
  const turns = round % 2 === 0 ? [['off', off], ['on', on]] : [['on', on], ['off', off]];
  for (const [name, app] of turns) {
    await install(app);
    phone(`cmd package compile -m speed-profile -f ${APP}`);
    phone(`pm clear ${APP}`);
    await start();
    first[name].push(...await starts(10, `pm clear ${APP}`));

    phone(`pm clear ${APP}`);
    await new Walk(`key-${name}-${round}`).signIn(USER.email, CODE);
    await sleep(5_000);
    asked.length = 0;
    signedIn[name].push(...await starts(10));
    await sleep(5_000);
    console.log(`round ${round}, ${name}: asked for a key ${asked.length} times in 10 starts: ${[...new Set(asked)].join(', ') || 'nothing'}`);
  }
}

console.log(`\n${phone('getprop ro.build.version.release')}, Google's services ${/versionName=(\S+)/.exec(phone('dumpsys package com.google.android.gms'))?.[1]}`);
told('the first start, off', first.off);
told('the first start, on', first.on);
told('a start of whoever is signed in, off', signedIn.off);
told('a start of whoever is signed in, on', signedIn.on);
console.log(phone('logcat -d').split('\n').filter((line) => /RestoreCred|CredentialManager|restore_key/i.test(line)).slice(-20).map((line) => line.slice(0, 220)).join('\n'));

services.close();
process.exit(allHolds() ? 0 : 1);
