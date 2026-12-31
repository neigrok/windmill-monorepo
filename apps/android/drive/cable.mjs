// The cable to the phone: what is asked over it, and how long a drive waits for the answers.

import { execFileSync } from 'node:child_process';
import { homedir } from 'node:os';
import { basename, join } from 'node:path';

export const project = join(import.meta.dirname, '..');
export const sdk = process.env.ANDROID_HOME ?? join(homedir(), 'Library/Android/sdk');

// No answer takes a phone this long, the putting on of an app included. One that never comes would hold a drive for good.
const ANSWER_MS = 120_000;

// What a drive did most of the time, told in one line as it ends, so that a log is measured by one search for "took:".
const began = Date.now();
const spent = new Map();
const inSeconds = (ms) => `${Math.round(ms / 1000)} s`;
process.once('exit', () => {
  const kinds = [...spent].map(([kind, { times, ms }]) => `${times} ${kind} ${inSeconds(ms)}`);
  console.log(`took: ${[`${basename(process.argv[1])} ${inSeconds(Date.now() - began)}`, ...kinds].join(', ')}`);
});

export function timed(kind, act) {
  const start = Date.now();
  const answer = act();

  const { times, ms } = spent.get(kind) ?? { times: 0, ms: 0 };
  spent.set(kind, { times: times + 1, ms: ms + Date.now() - start });
  return answer;
}

// A phone's log is longer than the megabyte Node keeps of an answer by itself.
export function wire(command, encoding, timeout = ANSWER_MS) {
  try {
    return execFileSync(join(sdk, 'platform-tools/adb'), command, { encoding, timeout, maxBuffer: 256 * 1024 * 1024 });
  } catch (error) {
    if (error.code !== 'ETIMEDOUT') throw error;
    throw new Error(`the phone has not answered in ${timeout / 1000} seconds: ${command.join(' ')}`, { cause: error });
  }
}
export const adb = (...command) => wire(command, 'utf8');
export const phone = (command) => adb('shell', command).trim();
export const isEmulator = () => phone('getprop ro.boot.qemu; getprop ro.kernel.qemu').split('\n').includes('1');
