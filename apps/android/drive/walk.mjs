// The way of a finger and an eye through the app's rooms, for the drives that go there: what stands on the screen is
// found by its words, waited for, tapped and kept as a picture.

import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

import { allHolds, APP, keyboardIsUp, open, phone, pictureAtRest, pictures, say, screen, within } from './phone.mjs';

// The clocks of a workout beat each second, and a screen that moves is read only once it rests between two beats.
const WAIT = 40_000;

export const ECHOES_ASKED = 'Turn on echoes?';

// What the app's icon opens.
export const ICON = `${APP}/.MainActivity`;
export const openApp = () => open(ICON);

export class Walk {
  #name;
  #taken = 0;

  // Its pictures lie in build/drive under this name.
  constructor(name) {
    this.#name = name;
    mkdirSync(pictures, { recursive: true });
  }

  async keepPicture(name) {
    this.#taken += 1;
    writeFileSync(join(pictures, `${this.#name}-${this.#taken}-${name}.png`), pictureAtRest());
  }

  // What is said of a set goes on with what was lifted.
  find(words) {
    return screen().find(({ said }) => said === words || said.startsWith(`${words}, `));
  }

  async shows(words) {
    return (await within(WAIT, () => this.find(words))) !== null;
  }

  // As `shows`, of a list that may go on below the edge.
  async reaches(words) {
    const [, width, height] = phone('wm size').match(/(\d+)x(\d+)/).map(Number);
    const ends = [width / 2, height * 0.7, width / 2, height * 0.4].map(Math.round).join(' ');

    const isThere = await within(WAIT, () => {
      if (this.find(words)) return true;

      phone(`input swipe ${ends} 400`);
      return false;
    });
    return isThere !== null;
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

  // A page makes room for the keyboard once: its field goes up with it and its bar stays. Where the window is moved as well, the
  // bar goes out at the top. The keyboard takes a moment to rise, and Android tells of it from the first.
  async makesRoomForKeyboard(words) {
    const isUp = (await within(WAIT, keyboardIsUp)) !== null;
    await sleep(1_000);
    const shown = screen().map(({ said }) => said);
    const missing = words.filter((each) => !shown.includes(each));

    const why = missing.length === 0 ? '' : `, but ${missing.join(' and ')} went`;
    say(isUp && missing.length === 0, `${words.join(', ')} stand while the keyboard is up${isUp ? why : ', which it is not'}`);
  }

  // A field has the caret as its page opens, and says so before it takes letters.
  async type(words) {
    await within(10_000, keyboardIsUp);
    await sleep(2_000);
    phone(`input text '${words.replaceAll(' ', '%s')}'`);
  }

  // From the first page of an app that has kept nothing to the one that asks where to start.
  async skipIntroduction() {
    await openApp();
    await this.tap('Skip');
    await this.shows('Where to start?');
  }

  // From the first page of an app that has kept nothing to its rooms, with the account of this address, which holds nothing.
  async signIn(email, code) {
    await this.skipIntroduction();
    await this.enterAccount(email, code);
    say(await this.shows('Where to start?'), 'a person signs in to a phone that has kept nothing, and chooses a room');
  }

  // From the page that asks where to start as far as the code. An account that holds something leads into a room by itself once
  // it is here.
  async enterAccount(email, code) {
    await this.tap('Sign in');
    await this.tap('Continue with email');

    await this.type(email);
    await this.makesRoomForKeyboard(['Back', email, 'Send code']);
    await this.keepPicture('address');
    await this.tap('Send code');

    await this.shows('6-digit code');
    await this.makesRoomForKeyboard(['Back', '6-digit code']);
    await this.keepPicture('code');
    await this.type(code);
  }

  // The journal opens with a question that waits for its answer, and nobody writes under it. It is asked once, so a drive
  // says where it expects it, and anywhere else it stands in the way.
  async leaveEchoesOff() {
    const { x, y } = await this.place(ECHOES_ASKED);
    phone(`input tap ${x} ${Math.round(y / 2)}`);
    await sleep(2_000);
    say(this.find(ECHOES_ASKED) && !keyboardIsUp(), 'the journal asks about echoes first, and a tap on the page under it writes nothing');

    await this.tap('Leave off');
    say(await this.isGone(ECHOES_ASKED), 'the question goes once it is answered');
  }

  // From the first page of an app that has kept nothing, to a routine of one movement in the gym's list.
  async makeRoutine(name) {
    await this.skipIntroduction();
    await this.tap('Gym');

    // Coach speaks first in a gym without a routine.
    await this.holds('I can help you with');
    await this.tap('Routines');
    await this.addRoutine(name);
  }

  // From the gym's list of routines to one more in it, which stands below those that somebody has trained.
  async addRoutine(name) {
    await this.saveRoutine(name);
    say(await this.shows('Start'), 'a saved routine opens on its own page');

    await this.tap('Back');
    say((await this.shows('New routine')) && (await this.reaches(name)), 'and Back leads to the list, where it stands');
  }

  // From the gym's list of routines to wherever the app stands once one more is saved.
  async saveRoutine(name) {
    await this.tap('New routine');
    await this.tap('Add movement');
    await this.tap('Back Squat');
    await this.tap('Add');
    await this.tap('Routine name');
    await sleep(2_000);
    phone(`input text ${name.replaceAll(' ', '%s')}`);
    await this.keepPicture('new-routine');
    await this.tap('Save');
    say(await this.isGone('Save'), 'a routine is saved');
  }

  // Walks to the end or to the first thing that cannot be found, and says whether all of it held and the app stood. `told` has
  // what the app told of itself, which says of a walk that failed what no picture shows.
  async run(steps, told = () => []) {
    phone('logcat -b crash -c');
    try {
      await steps();
    } catch (error) {
      say(false, error.message);
    }

    const crashes = phone('logcat -b crash -d -v raw');
    const whole = !crashes.includes(APP);
    say(whole, `the app has not crashed on the way${whole ? '' : `:\n${crashes}`}`);
    if (allHolds()) return;

    // It posts the last of it as it leaves the front.
    phone('input keyevent KEYCODE_HOME');
    await sleep(5_000);
    for (const each of told()) console.log(`         the app told: ${each}`);
  }
}
