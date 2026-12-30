// Talks to the journal on an emulator as a person does, and says where that goes otherwise than it should: nothing asks for the
// microphone before Talk is turned on; what is said stands on the page after Stop; and whatever ends a take, Home, the lock, a
// call or the end of the app, closes the microphone, and no sound comes to the service after that moment.
//
//   node drive/talk.mjs --abi x86_64 [--built]
//
// This machine plays the account's service and the AI service at the other end of the cable. An emulator hears silence, which
// is sound enough to be counted, and the service says what was said. The drive calls the phone, locks it and kills the app as
// the system's own user, so it goes on no phone that somebody carries. It clears what the app has kept. Pictures of the whole
// way lie in build/drive afterwards.

import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';

import { adb, allHolds, APP, installProbe, isEmulator, isLocked, keyboardIsUp, OPTIONS, phone, say, screen, within } from './phone.mjs';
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

const unasked = { answer: 'unasked', answeredAt: null };
const answers = { coach: unasked, talk: unasked, echoes: unasked };
const allowance = {
  tier: 'one', period: 'calendar_month_utc', limit: '7', used: '0', reserved: '0', remaining: '7', resetsAt: 1_801_440_000_000,
  budgetResetsAt: null, code: 'ok', capabilities: { text: { large: 'large', medium: 'medium', small: 'small' }, transcription: true },
};

// The products' records are with nobody, so what is written stays on the phone.
function answer(method, address, body) {
  const [path] = address.split('?');
  const request = `${method} ${path}`;
  if (request === 'POST /v1/auth/magic-link') return { status: 200, told: { ok: true } };
  if (request === 'POST /v1/auth/verify-code') {
    const user = { id: 'john-doe', email: 'john@example.com', name: 'John Doe' };
    return { status: 200, told: { session: 'session-of-john', user } };
  }

  if (request === 'GET /v1/subscription') {
    return { status: 200, told: { windmillOne: true, environment: 'production', governing: null, others: [] } };
  }
  if (request === 'GET /v1/allowance') return { status: 200, told: allowance };
  if (request === 'GET /v1/me/ai-services') return { status: 200, told: answers };
  if (request === 'PUT /v1/me/ai-services/talk') {
    answers.talk = JSON.parse(body);
    return { status: 200, told: answers };
  }

  return path.includes('/v1/sync/') ? { status: 503, told: { error: 'unavailable' } } : null;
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
  await type('john@example.com');
  await walk.tap('Send code');
  await walk.shows('6-digit code');
  await type('123456');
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
  session.write(0, 'Small task');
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
  session.write(0, words);
  await walk.holds(words);

  await cut();
  await isOver(session, what);
  session.end(words);

  await sleep(2_000);
  await back();
  say(await walk.holds(words), 'what was said until then is on the page');
  await walk.keepPicture(`after-${what.replaceAll(' ', '-')}`);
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
    await cutShort('the end of the app', kill, 'Fifth task', openApp);
  });
} finally {
  phone(`am force-stop ${APP}`);
  adb('reverse', '--remove', `tcp:${SERVICES_PORT}`);
  services.close();
}

process.exit(allHolds() ? 0 : 1);
