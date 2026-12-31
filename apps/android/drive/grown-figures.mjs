// What the app costs a phone that holds a year of work, told beside the same of an empty account and judged by nobody yet: an
// emulator tells how two figures stand to each other, and never how fast a phone is.

import { setTimeout as sleep } from 'node:timers/promises';

import { coldStart } from './cold-start.mjs';
import { APP, phone } from './phone.mjs';
import { ICON } from './walk.mjs';

const STARTS = 5;
// The passes through the rooms after which the memory is told.
const PASSES = [2, 10];

// From the icon to each room with what is kept there, for the app opens in the one that was open last.
export async function startsIn(rooms, enter) {
  const figures = {};
  for (const room of rooms) {
    await enter(room);
    await sleep(2_000);

    const starts = [];
    for (let start = 0; start < STARTS; start += 1) starts.push((await coldStart(ICON)).room);
    figures[room] = starts.sort((one, other) => one - other);
  }
  return figures;
}

// The seconds from when an account was opened to its first room, and to when every room had all of it, as the app told them.
// None before it did. Once a room is open the app looks for the rest every five seconds.
export function timesOfSignIn(events, which) {
  const start = events.filter(({ name, props }) => name === 'auth_signed_in' && props.outcome === 'ok')[which];
  const reached = (stage) =>
    events.find(({ name, props, at }) => name === 'sign_in_restore' && props.stage === stage && at >= start?.at);

  const stages = [reached('room_opened'), reached('complete')];
  return stages.every(Boolean) ? stages.map(({ at }) => ((at - start.at) / 1000).toFixed(1)) : null;
}

const memoryMb = () => {
  const told = /TOTAL(?: PSS:)?\s+(\d+)/.exec(phone(`dumpsys meminfo ${APP}`));
  if (told === null) throw new Error('Android does not tell the memory of the app');

  return Math.round(Number(told[1]) / 1024);
};

export async function memoryAfterPasses(rooms, enter) {
  const figures = {};
  for (let pass = 1; pass <= Math.max(...PASSES); pass += 1) {
    for (const room of rooms) await enter(room);
    if (PASSES.includes(pass)) figures[pass] = memoryMb();
  }
  return figures;
}

export function tell(year, empty) {
  const tellBoth = (what, ofYear, ofEmpty) => console.log(`         ${what}: ${ofYear}; with an empty account ${ofEmpty}`);

  const inWords = (starts) => `${starts[Math.floor(starts.length / 2)]} ms (${starts[0]} to ${starts.at(-1)})`;
  for (const room of Object.keys(year.starts)) {
    tellBoth(`from the icon to the ${room}`, inWords(year.starts[room]), inWords(empty.starts[room]));
  }
  for (const pass of PASSES) {
    tellBoth(`memory after pass ${pass} through the rooms`, `${year.memory[pass]} MB`, `${empty.memory[pass]} MB`);
  }
}
