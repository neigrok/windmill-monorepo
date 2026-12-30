// Talks to the journal on an emulator as a person does, and says where that goes otherwise than it should: nothing asks for the
// microphone before Talk is turned on; what is said stands on the page after Stop; and whatever ends a take, Home, the lock, a
// call or the end of the app, closes the microphone, and no sound comes to the service after that moment.
//
//   node drive/talk.mjs --abi x86_64 [--built]
//
// This machine plays the account's service, the journal's and the AI service at the other end of the cable. An emulator hears
// silence, which is sound enough to be counted, and the service says what was said. The drive calls the phone, locks it and
// kills the app as the system's own user, so it goes on no phone that somebody carries. It clears what the app has kept.
// Pictures of the whole way lie in build/drive afterwards.

import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';

import { Account, CODE, USER } from './account.mjs';
import { JournalRecords } from './journal-records.mjs';
import { adb, allHolds, APP, giveMoment, installProbe, isEmulator, isLocked, keyboardIsUp, OPTIONS, phone, say, screen, within } from './phone.mjs';
import { LiveDoor } from './live-door.mjs';
import { Services, SERVICES_PORT } from './services.mjs';
import { openApp, Walk } from './walk.mjs';

const HOME = 3;
const BACK = 4;
const CALLER = '5550100';

const TALK = 'Talk. Writes what you say on today’s page.';
const LEFT = 'Talk stopped when you left Windmill.';
// The system's own words for the least it offers, which an older Android writes otherwise.
const ONLY_THIS_TIME = /^(Only this time|Ask every time)$/;

const { values: asked } = parseArgs({ options: OPTIONS });

const account = new Account();
const records = new JournalRecords();
const allowance = {
  tier: 'one', period: 'calendar_month_utc', limit: '7', used: '0', reserved: '0', remaining: '7', resetsAt: 1_801_440_000_000,
  budgetResetsAt: null, code: 'ok', capabilities: { text: { large: 'large', medium: 'medium', small: 'small' }, transcription: true },
};

// Talk waits until the journal's pages are here. The other products' records are with nobody, and nothing waits for them.
function answer(method, address, body, headers) {
  const [path] = address.split('?');
  const played = account.answer(method, path, body) ?? records.answer(method, path, body, headers);
  if (played) return played;

  const request = `${method} ${path}`;
  if (request === 'GET /v1/subscription') {
    return { status: 200, told: { windmillOne: true, environment: 'production', governing: null, others: [] } };
  }
  if (request === 'GET /v1/allowance') return { status: 200, told: allowance };
  if (request === 'GET /journal/v1/echoes') return { status: 200, told: { floorWaived: true, pagesWritten: 1, pages: [] } };

  return /^\/(gym|roadmap)\/v1\/sync\//.test(path) ? { status: 503, told: { error: 'unavailable' } } : null;
}

const live = new LiveDoor();
const services = new Services(null, answer, live);
const walk = new Walk('talk');

const running = () => phone(`pidof ${APP} || true`).split(' ')[0];
// Android keeps who uses the microphone now, by the permission.
const microphoneIsOpen = () => /running/.test(phone(`cmd appops get ${APP} RECORD_AUDIO`));

async function type(words) {
  await within(10_000, keyboardIsUp);
  await sleep(2_000);
  phone(`input text '${words.replaceAll(' ', '%s')}'`);
}

async function signIn() {
  console.log('\nThe way in');
  await openApp();
  await walk.tap('Skip');
  await walk.shows('Where to start?');
  await walk.tap('Sign in');
  await walk.tap('Continue with email');
  await type(USER.email);
  await walk.tap('Send code');
  await walk.shows('6-digit code');
  await type(CODE);
  await walk.shows('Where to start?');
  await walk.tap('Journal');
  await walk.leaveEchoesOff();

  await walk.tap('Write');
  await type('Big task');
  phone(`input keyevent ${BACK}`);
  await within(10_000, () => !keyboardIsUp());
  say(await walk.shows('Big task'), 'a page is written');
}

async function allow() {
  console.log('\nThe first press');
  await walk.tap(TALK);
  say(await walk.shows('Turn on Talk?'), 'before anything is heard the person is asked about the AI service');
  await walk.keepPicture('turn-on');
  await walk.tap('Turn on');
  say(await walk.isGone('Turn on Talk?'), 'the question goes once it is answered');
  await giveMoment();
  say(live.sessions.length === 0 && !microphoneIsOpen(), 'and nobody is recorded by the answer to it');

  await walk.tap(TALK);
  const allowed = await within(20_000, () => screen().find(({ said }) => ONLY_THIS_TIME.test(said)));
  say(allowed !== null, 'the next press asks for the microphone, in the system’s own words');
  await walk.keepPicture('microphone');
  phone(`input tap ${allowed.x} ${allowed.y}`);
}

// The microphone may be open before the service listens. Its answer lets the sounds go.
async function takeBegins(count) {
  const session = await within(30_000, () => live.sessions[count - 1]);
  if (!session) throw new Error(`the service was not asked for take ${count}`);

  session.start();
  say((await within(20_000, () => session.sounds >= 10)) !== null, `take ${count} is heard: ${session.sounds} sounds`);
  say(microphoneIsOpen(), 'Android says that the app uses the microphone');
  return session;
}

async function stop() {
  console.log('\nA take, and Stop');
  const session = await takeBegins(1);
  say((await walk.shows('Listening')) && (await walk.shows('Stop')), 'the foot says that Talk listens, and Stop stands beside it');
  session.write('Small task');
  say(await walk.holds('Small task'), 'what is said stands on the page while it is said');
  await walk.keepPicture('listens');

  await walk.tap('Stop');
  await isOver(session, 'Stop');
  session.end('Small task');
  say(await walk.shows(TALK), 'Talk stands at the foot again once the last words are here');
  const isWhole = () => screen().some(({ said }) => said.startsWith('Big task') && said.endsWith('Small task'));
  say((await within(20_000, isWhole)) !== null, 'with them on the page, under what was typed');
  await walk.keepPicture('added');
}

// Whatever ends a take, nothing that is heard afterwards comes here, and the microphone is closed.
async function isOver(session, what) {
  const hasEnded = await within(10_000, () => session.isEnded || session.isClosed);
  const atEnd = session.sounds;
  await sleep(3_000);

  say(hasEnded !== null && session.sounds === atEnd, `after ${what} the service hears nothing more: ${atEnd} sounds, then ${session.sounds}`);
  say(!microphoneIsOpen(), 'and the microphone is closed');
}

async function cutShort(what, cut, words, back) {
  console.log(`\nA take, and ${what}`);
  const count = live.sessions.length + 1;
  await walk.tap(TALK);
  const session = await takeBegins(count);
  session.write(words);
  await walk.holds(words);

  await cut();
  await isOver(session, what);
  session.end(words);

  await sleep(2_000);
  await back();
  say(await walk.holds(words), 'what was said until then is on the page');
  await walk.keepPicture(`after-${what.replaceAll(' ', '-')}`);
}

// What was typed and all that was said is one page for the account too, and nobody else hears a word of it.
async function reachesItsAccountAlone() {
  console.log('\nWhat the services have');
  const whole = ['Big task', 'Small task', 'Second task', 'Third task', 'Fourth task', 'Fifth task'];
  const isWhole = () => Object.values(records.pages).some((page) => whole.every((words) => page.includes(words)));
  say((await within(20_000, isWhole)) !== null, 'the journal’s service holds the page with all of it');

  // It goes there every half a minute.
  const told = () => JSON.stringify([services.events, services.reports]);
  const isNamed = (await within(60_000, () => told().includes('journal_talk_ended'))) !== null;
  say(isNamed && !whole.some((words) => told().includes(words)), 'what the app tells of itself names the takes, and holds no word of them');
}

const call = (does) => adb('emu', 'gsm', does, CALLER);

async function unlock() {
  phone('input keyevent KEYCODE_WAKEUP; wm dismiss-keyguard');
  await within(10_000, () => !isLocked());
}

async function kill() {
  const process = running();
  phone(`su 0 kill -9 ${process}`);
  await within(20_000, () => running() !== process);
}

// What was allowed for this time alone Android takes back five seconds after the app's end, and it ends whatever runs of the app
// by then. An app that Android has started again by itself keeps it.
async function openAgain() {
  await within(20_000, () => /RECORD_AUDIO: granted=false/.test(phone(`dumpsys package ${APP}`)));
  await sleep(2_000);
  await openApp();
}

await installProbe(asked);
if (!isEmulator()) {
  console.error('This drive calls the phone and kills an app on it, and one that somebody carries is not touched. Start an emulator.');
  process.exit(1);
}
await services.listen();
adb('reverse', `tcp:${SERVICES_PORT}`, `tcp:${SERVICES_PORT}`);
phone(`pm clear ${APP}`);

try {
  await walk.run(async () => {
    await signIn();
    await allow();
    await stop();
    await cutShort('Home', () => phone(`input keyevent ${HOME}`), 'Second task', openApp);
    say(await walk.shows(LEFT), 'and the foot says why it ended');
    await cutShort('the lock', () => phone('input keyevent KEYCODE_SLEEP'), 'Third task', unlock);
    await cutShort('a call', () => call('call'), 'Fourth task', () => call('cancel'));
    await cutShort('the end of the app', kill, 'Fifth task', openAgain);
    await reachesItsAccountAlone();
  });
} finally {
  phone(`am force-stop ${APP}`);
  adb('reverse', '--remove', `tcp:${SERVICES_PORT}`);
  services.close();
}

process.exit(allHolds() ? 0 : 1);
