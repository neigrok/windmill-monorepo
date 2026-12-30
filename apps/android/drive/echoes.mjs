// Follows an echo on an emulator as a person does, and says where that goes otherwise than it should: the journal asks
// about echoes and is answered yes; a page written tonight has an echo soon after, in the words of a page written a month
// before; a tap on it leads to that page, where the person stands again once Android has ended the app; and one press
// leads back to tonight, as it was left.
//
//   node drive/echoes.mjs --abi x86_64 [--built]
//
// This machine plays the account's service and the journal's at the other end of the cable. A page is written on its own
// day alone, so the drive sets the phone's clock, which an emulator allows and a phone does not, and sets it right at the
// end. It clears what the app has kept. Pictures of the whole way lie in build/drive afterwards.

import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';

import { adb, allHolds, APP, installProbe, isEmulator, keyboardIsUp, OPTIONS, phone, say, within } from './phone.mjs';
import { Services, SERVICES_PORT } from './services.mjs';
import { ECHOES_ASKED, openApp, Walk } from './walk.mjs';

const HOME = 3;
const BACK = 4;
const ENTER = 66;

const EARLIER = '2026-09-01';
const TONIGHT = '2026-10-01';
const EARLIER_WORDS = 'Big task for tomorrow';
const TONIGHT_WORDS = 'Big task again';
const COUNT = '1 passage you wrote before';

const { values: asked } = parseArgs({ options: OPTIONS });

const unasked = { answer: 'unasked', answeredAt: null };
const answers = { coach: unasked, talk: unasked, echoes: unasked };
const found = [];
const followed = [];

// The products' records are with nobody, so what is written stays on the phone. A sign-in to a phone that holds nothing is
// whole without them.
function answer(method, address, body) {
  const [path] = address.split('?');
  const request = `${method} ${path}`;
  if (request === 'POST /v1/auth/magic-link') return { status: 200, told: { ok: true } };
  if (request === 'POST /v1/auth/verify-code') {
    const user = { id: 'john-doe', email: 'john@example.com', name: 'John Doe' };
    return { status: 200, told: { session: 'session-of-john', user } };
  }

  if (request === 'GET /v1/me/ai-services') return { status: 200, told: answers };
  if (request === 'PUT /v1/me/ai-services/echoes') {
    answers.echoes = JSON.parse(body);
    return { status: 200, told: answers };
  }

  if (request === 'GET /journal/v1/echoes') return { status: 200, told: { floorWaived: true, pagesWritten: 2, pages: found } };
  if (/^POST \/journal\/v1\/echoes\/.*\/opened$/.test(request)) {
    followed.push(path);
    return { status: 204 };
  }

  return path.includes('/v1/sync/') ? { status: 503, told: { error: 'unavailable' } } : null;
}

const services = new Services(null, answer);
const walk = new Walk('echoes');

const setClock = (moment) => phone(`su 0 date @${Math.floor(moment / 1000)}`);

// Noon in Greenwich is the same day almost everywhere.
function liveOn(day) {
  setClock(Date.parse(`${day}T12:00:00Z`));
  const today = phone('date +%F');
  if (today !== day) throw new Error(`the phone's clock was set to ${day} and says ${today}`);
}

// A field has the caret as its page opens, and says so before it takes letters.
async function type(words) {
  await within(10_000, keyboardIsUp);
  await sleep(2_000);
  phone(`input text '${words.replaceAll(' ', '%s')}'`);
}

async function endWriting() {
  phone(`input keyevent ${BACK}`);
  await within(10_000, () => !keyboardIsUp());
}

async function signIn() {
  console.log('\nThe way in');
  await openApp();
  await walk.tap('Skip');
  await walk.shows('Where to start?');
  await walk.tap('Sign in');
  await walk.tap('Continue with email');

  await type('john@example.com');
  await walk.makesRoomForKeyboard(['Back', 'john@example.com', 'Send code']);
  await walk.keepPicture('address');
  await walk.tap('Send code');

  await walk.shows('6-digit code');
  await walk.makesRoomForKeyboard(['Back', '6-digit code']);
  await walk.keepPicture('code');
  await type('123456');
  say(await walk.shows('Where to start?'), 'a person signs in to a phone that has kept nothing, and chooses a room');
}

async function turnOn() {
  console.log('\nThe question');
  await walk.tap('Journal');
  say(await walk.shows(ECHOES_ASKED), 'the journal asks about echoes first');
  await walk.keepPicture('asked');
  await walk.tap('Turn on');
  say(await walk.isGone(ECHOES_ASKED), 'the question goes once it is answered');
  say((await within(10_000, () => answers.echoes.answer === 'on')) !== null, 'and the account has the yes');
}

// It is longer than the screen, so that whoever stands at its beginning does not see tonight.
async function writeEarlier() {
  console.log(`\nA page on ${EARLIER}`);
  await walk.tap('Write');
  await type(EARLIER_WORDS);
  phone(`input keyevent ${Array(40).fill(ENTER).join(' ')}`);
  await type('Small task');
  await endWriting();
  say(await walk.holds('Small task'), 'a long page is written');
  await walk.keepPicture('earlier');
}

async function writeTonight() {
  console.log(`\nA page on ${TONIGHT}`);
  phone(`am force-stop ${APP}`);
  liveOn(TONIGHT);
  await openApp();
  await walk.tap('Write');
  await type(TONIGHT_WORDS);
  await endWriting();
  say(await walk.shows(TONIGHT_WORDS), 'and a short one a month later');

  const echo = { day: EARLIER, isSelf: true, occurrenceHint: 0, source: 'typed', text: 'Big task', useful: false };
  found.push({ day: TONIGHT, matches: [echo] });
  say(await walk.shows(COUNT), 'whose echo stands at its date once the service has found it');
  await walk.keepPicture('count');
}

async function standsOnEarlier() {
  return (await walk.shows('Back to tonight')) && (await walk.holds(EARLIER_WORDS)) && !walk.find(TONIGHT_WORDS);
}

async function followAndReturn() {
  console.log('\nTo the page of the echo, and back');
  const left = await walk.place(TONIGHT_WORDS);
  await walk.tap(COUNT);
  say(await walk.shows('Older lines that echo what you wrote today.'), 'the first echo is read on a sheet that says what echoes are');
  await walk.keepPicture('sheet');

  await walk.tap('Big task');
  await walk.keepPicture('lit');
  say(await standsOnEarlier(), 'a tap on it leads to the beginning of the page it comes from');
  const way = `/journal/v1/echoes/${TONIGHT}/${EARLIER}/opened`;
  say(followed.length === 1 && followed[0] === way, `and the service hears of it once: ${followed.join(', ')}`);

  phone(`input keyevent ${HOME}`);
  const ended = await within(20_000, () => {
    phone(`am kill ${APP}`);
    return !phone(`pidof ${APP} || true`);
  });
  await openApp();
  say(ended !== null && (await standsOnEarlier()), 'where the person stands again after Android has ended the app');
  await walk.keepPicture('opened-again');

  await walk.tap('Back to tonight');
  say((await walk.isGone('Back to tonight')) && (await walk.shows(COUNT)), 'one press leads back to tonight, whose echo is still there');
  const back = await walk.place(TONIGHT_WORDS);
  say(back.y === left.y, `and which stands where it was left: at ${left.y}, then at ${back.y}`);
  await walk.keepPicture('back');
}

await installProbe(asked);
if (!isEmulator()) {
  console.error('This drive sets the clock, and the one of a phone that somebody carries is not touched. Start an emulator.');
  process.exit(1);
}
await services.listen();
adb('reverse', `tcp:${SERVICES_PORT}`, `tcp:${SERVICES_PORT}`);
phone(`pm clear ${APP}; settings put global auto_time 0`);

try {
  await walk.run(async () => {
    liveOn(EARLIER);
    await signIn();
    await turnOn();
    await writeEarlier();
    await writeTonight();
    await followAndReturn();
  });
} finally {
  phone(`am force-stop ${APP}`);
  setClock(Date.now());
  phone('settings put global auto_time 1');
  adb('reverse', '--remove', `tcp:${SERVICES_PORT}`);
  services.close();
}

process.exit(allHolds() ? 0 : 1);
