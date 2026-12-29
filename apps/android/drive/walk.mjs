// The way of a finger and an eye through the app, for the drives that train: what stands on the screen is found by its
// words, waited for, tapped and kept as a picture.

import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

import { APP, open, phone, picture, say as tell, screen, within } from './phone.mjs';

// The clocks of a workout beat each second, and a screen that moves is read only once it rests between two beats.
const WAIT = 40_000;

const folder = join(import.meta.dirname, '../build/drive');

export const openApp = () => open(`${APP}/.MainActivity`);

export class Walk {
  #name;
  #taken = 0;

  // Its pictures lie in build/drive under this name.
  constructor(name) {
    this.#name = name;
    mkdirSync(folder, { recursive: true });
  }

  async keepPicture(name) {
    await sleep(1_000);
    this.#taken += 1;
    writeFileSync(join(folder, `${this.#name}-${this.#taken}-${name}.png`), picture());
  }

  // What went wrong is seen best at once.
  async say(isSo, text) {
    tell(isSo, text);
    if (!isSo) await this.keepPicture('wrong');
  }

  // What is said of a set goes on with what was lifted.
  find(words) {
    return screen().find(({ said }) => said === words || said.startsWith(`${words}, `));
  }

  async shows(words) {
    return (await within(WAIT, () => this.find(words))) !== null;
  }

  async holds(words) {
    return (await within(WAIT, () => screen().some(({ said }) => said.includes(words)))) !== null;
  }

  async isGone(words) {
    return (await within(WAIT, () => !this.find(words))) !== null;
  }

  async place(words) {
    const part = await within(WAIT, () => this.find(words));
    if (part === null) throw new Error(`no ${words} on the screen, only: ${screen().map(({ said }) => said).join(', ')}`);

    return part;
  }

  async tap(words) {
    const part = await this.place(words);
    phone(`input tap ${part.x} ${part.y}`);
  }

  // From the first page of an app that has kept nothing, to a routine of one movement in the gym's list.
  async makeRoutine(name) {
    await openApp();
    await this.tap('Skip');
    await this.shows('Where to start?');
    await this.tap('Gym');

    // Coach speaks first in a gym without a routine.
    await this.holds('I can help you with');
    await this.tap('Routines');
    await this.tap('New routine');
    await this.tap('Add movement');
    await this.tap('Back Squat');
    await this.tap('Add');
    await this.tap('Routine name');
    await sleep(2_000);
    phone(`input text ${name.replaceAll(' ', '%s')}`);
    await this.tap('Save');
    await this.say(await this.shows(name), 'a routine stands in the list once it is saved');
  }

  // Walks to the end or to the first thing that cannot be found, and answers whether all of it held and the app stood.
  async run(steps) {
    phone('logcat -b crash -c');
    try {
      await steps();
    } catch (error) {
      await this.keepPicture('where-it-ended');
      await this.say(false, error.message);
    }

    const crashes = phone('logcat -b crash -d -v raw');
    const whole = !crashes.includes(APP);
    await this.say(whole, `the app has not crashed on the way${whole ? '' : `:\n${crashes}`}`);
  }
}
