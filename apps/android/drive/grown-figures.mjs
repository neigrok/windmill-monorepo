// What the app costs a phone that holds a year of work, told beside the same of an empty account and of the version before, and
// judged by nobody yet: an emulator tells how two figures of its own stand to each other, and never how fast a phone is.

import { setTimeout as sleep } from 'node:timers/promises';

import { coldStart, inOrder, middle } from './cold-start.mjs';
import { APP, phone } from './phone.mjs';
import { ICON } from './walk.mjs';

const STARTS = 5;
// The passes through the rooms after which the memory is told.
const PASSES = [2, 10];

// From the icon to each room, for the app opens in the one that was open last.
export async function startsIn(rooms, enter, until) {
  const figures = {};
  for (const room of rooms) {
    await enter(room);
    await sleep(2_000);

    figures[room] = [];
    for (let start = 0; start < STARTS; start += 1) figures[room].push(await coldStart(ICON, until));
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

const inWords = (times) => `${middle(times)} ms (${inOrder(times)[0]} to ${inOrder(times).at(-1)})`;
const percent = (part, whole) => Math.round((part / whole) * 100);

// Of the version before only the first picture is told, which every version has.
export function tell({ year, empty, before }) {
  for (const room of Object.keys(year.starts)) {
    const times = ({ starts }, event) => starts[room].map((start) => start[event]);
    const [full, bare] = [times(year, 'room'), times(empty, 'room')];
    const more = percent(middle(full), middle(bare)) - 100;
    console.log(`         from the icon to the ${room}: ${inWords(full)}; with an empty account ${inWords(bare)}, so a year adds ${more} %`);

    const [now, then] = [times(empty, 'picture'), times(before, 'picture')];
    const share = percent(middle(now), middle(then));
    console.log(`         and to its first picture, empty: ${inWords(now)}, which is ${share} % of the version before: ${inWords(then)}`);
  }
  for (const pass of PASSES) {
    const [full, bare, then] = [year, empty, before].map(({ memory }) => `${memory[pass]} MB`);
    console.log(`         memory after pass ${pass} through the rooms: ${full}; with an empty account ${bare}, and ${then} in the version before`);
  }
}
