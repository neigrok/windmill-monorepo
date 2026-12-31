// Talks to the journal on an emulator as a person does, and says where that goes otherwise than it should: nothing asks for the
// microphone before Talk is turned on; what is said stands on the page after Stop; and whatever ends a take, Home, the lock, an
// answered call or the end of the app, closes the microphone, and no sound comes to the service after that moment.
//
//   node drive/talk.mjs --abi x86_64 [--built]
//
// This machine plays the account's service, the journal's and the AI service at the other end of the cable. An emulator hears
// silence, which is sound enough to be counted, and the service says what was said. The drive calls the phone, locks it,
// and as the system's own user silences its ring and kills the app, so it goes on no phone that somebody carries. It clears what
// the app has kept.
// Pictures of the whole way lie in build/drive afterwards.

import { once } from 'node:events';
import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { Worker } from 'node:worker_threads';

import { CODE, USER } from './account.mjs';
import { adb, allHolds, APP, giveMoment, installProbe, isEmulator, isLocked, keyboardIsUp, OPTIONS, phone, say, screen, windowInFront, within } from './phone.mjs';
import { SERVICES_PORT } from './services.mjs';
import { openApp, Walk } from './walk.mjs';

const HOME = 3;
const BACK = 4;
const CALLER = '5550100';

const TALK = 'Talk. Writes what you say on today’s page.';
const LEFT = 'Talk stopped when you left Windmill.';
// The system's own words for the least it offers, which an older Android writes otherwise.
const ONLY_THIS_TIME = /^(Only this time|Ask every time)$/;

const { values: asked } = parseArgs({ options: OPTIONS });

// What the services have heard so far, as they last told it.
let heard;
const services = new Worker(new URL('./talk-services.mjs', import.meta.url));
services.on('message', (now) => { heard = now; });
const bid = (line, does, words) => services.postMessage({ line, does, words });

const walk = new Walk('talk');

const running = () => phone(`pidof ${APP} || true`).split(' ')[0];
// Android keeps who uses the microphone now, by the permission.
const microphoneIsOpen = () => /running/.test(phone(`cmd appops get ${APP} RECORD_AUDIO`));

async function writePage() {
  console.log('\nA page');
  await walk.tap('Journal');
  await walk.leaveEchoesOff();

  await walk.tap('Write');
  await walk.type('Big task');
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
  say(heard.lines.length === 0 && !microphoneIsOpen(), 'and nobody is recorded by the answer to it');

  await walk.tap(TALK);
  const allowed = await within(20_000, () => screen().find(({ said }) => ONLY_THIS_TIME.test(said)));
  say(allowed !== null, 'the next press asks for the microphone, in the system’s own words');
  await walk.keepPicture('microphone');
  phone(`input tap ${allowed.x} ${allowed.y}`);
}

// The microphone may be open before the service listens. Its answer lets the sounds go.
async function takeBegins(count) {
  const line = count - 1;
  const isAsked = await within(30_000, () => heard.lines.length >= count);
  if (!isAsked) throw new Error(`the service was not asked for take ${count}`);

  bid(line, 'start');
  const isHeard = (await within(20_000, () => heard.lines[line].sounds >= 10)) !== null;
  say(isHeard, `take ${count} is heard: ${heard.lines[line].sounds} sounds`);
  say(microphoneIsOpen(), 'Android says that the app uses the microphone');
  return line;
}

async function stop() {
  console.log('\nA take, and Stop');
  const line = await takeBegins(1);
  say((await walk.shows('Listening')) && (await walk.shows('Stop')), 'the foot says that Talk listens, and Stop stands beside it');
  bid(line, 'write', 'Small task');
  say(await walk.holds('Small task'), 'what is said stands on the page while it is said');
  await walk.keepPicture('listens');

  await walk.tap('Stop');
  await isOver(line, 'Stop');
  bid(line, 'end', 'Small task');
  say(await walk.shows(TALK), 'Talk stands at the foot again once the last words are here');
  const isWhole = () => screen().some(({ said }) => said.startsWith('Big task') && said.endsWith('Small task'));
  say((await within(20_000, isWhole)) !== null, 'with them on the page, under what was typed');
  await walk.keepPicture('added');
}

// Whatever ends a take, nothing that is heard afterwards comes here, and the microphone is closed.
async function isOver(line, what) {
  const hasEnded = await within(10_000, () => heard.lines[line].isEnded || heard.lines[line].isClosed);
  const atEnd = heard.lines[line].sounds;
  await sleep(3_000);

  const { sounds } = heard.lines[line];
  say(hasEnded !== null && sounds === atEnd, `after ${what} the service hears nothing more: ${atEnd} sounds, then ${sounds}`);
  say(!microphoneIsOpen(), 'and the microphone is closed');
}

async function cutShort(what, cut, words, back) {
  console.log(`\nA take, and ${what}`);
  const count = heard.lines.length + 1;
  await walk.tap(TALK);
  const line = await takeBegins(count);
  bid(line, 'write', words);
  await walk.holds(words);

  await cut(line);
  await isOver(line, what);
  bid(line, 'end', words);

  await sleep(2_000);
  await back();
  say(await walk.holds(words), 'what was said until then is on the page');
  await walk.keepPicture(`after-${what.replaceAll(' ', '-')}`);
}

// What was typed and all that was said is one page for the account too, and nobody else hears a word of it.
async function reachesItsAccountAlone() {
  console.log('\nWhat the services have');
  const whole = ['Big task', 'Small task', 'Second task', 'Third task', 'Fourth task', 'Fifth task'];
  const isWhole = () => Object.values(heard.pages).some((page) => whole.every((words) => page.includes(words)));
  say((await within(20_000, isWhole)) !== null, 'the journal’s service holds the page with all of it');

  // It goes there every half a minute.
  const isNamed = (await within(60_000, () => heard.told.some((each) => each.includes('journal_talk_ended')))) !== null;
  say(isNamed && !whole.some((words) => heard.told.join().includes(words)), 'what the app tells of itself names the takes, and holds no word of them');
}

const call = (does) => adb('emu', 'gsm', does, CALLER);
// What Telecom says of the one call there is. The modem rings before it does: until then a call is NEW, for Android still asks
// whether to let it through, and the key that answers opens the phone's own app instead.
const callIs = () => /\[Call id=\S+ (?:tId=\S+ )?state=(\w+)/.exec(phone('dumpsys telecom'))?.[1] ?? 'none';

async function callComesTo(state) {
  const hasCome = await within(20_000, () => callIs() === state);
  if (!hasCome) throw new Error(`Android calls the call ${callIs()}, and not ${state}, with ${windowInFront()}`);
}

// Android 11 drops a volume that the shell sets, and says nothing of it. The system's own user may set one.
const ringVolume = () => Number(/^- STREAM_RING\b[^]*?streamVolume:(\d+)/m.exec(phone('dumpsys audio'))?.[1]);
const setRingVolume = (level) => phone(`su 0 cmd media_session volume --stream 2 --set ${level}`);

// A ring that is heard takes the sound from the app and ends the take by itself, so the phone is set to silent first. It breaks
// nothing then: nobody has spoken to anybody else yet, and the app is not told of it. The answer has to end the take.
async function answerCall(line) {
  setRingVolume(0);
  if (ringVolume() !== 0) throw new Error(`the phone is to ring without a sound, and its ring stays at ${ringVolume()}`);

  call('call');
  await callComesTo('RINGING');
  const { sounds: before } = heard.lines[line];
  await sleep(3_000);
  const { sounds, isEnded, isClosed } = heard.lines[line];
  const isListening = !isEnded && !isClosed && sounds > before && windowInFront().includes(APP);
  say(isListening, `Talk still listens while a silent phone rings: ${before} sounds, then ${sounds}`);

  phone('input keyevent KEYCODE_CALL');
  await callComesTo('ACTIVE');
  say(true, 'the call is answered');
}

// The page of the call may stand over ours until then.
async function hangUp() {
  call('cancel');
  await callComesTo('none');
  await openApp();
}

// By the lost sound, or by the page of the call that came over ours. The app says which, every half a minute.
async function saysThatCallEndedIt() {
  const ends = () => heard.told.map((each) => JSON.parse(each)).filter(({ name }) => name === 'journal_talk_ended');
  const end = await within(60_000, () => ends()[heard.lines.length - 1]);
  const { cause, microphone } = end?.props ?? {};
  const why = microphone ? `${cause}, ${microphone}` : cause;
  say(['microphone', 'background'].includes(cause), `the app says what ended the take: ${why}`);
}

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
await once(services, 'message');
adb('reverse', `tcp:${SERVICES_PORT}`, `tcp:${SERVICES_PORT}`);
phone(`pm clear ${APP}`);
const loudness = ringVolume();

try {
  await walk.run(async () => {
    console.log('\nThe way in');
    await walk.signIn(USER.email, CODE);
    await writePage();
    await allow();
    await stop();
    await cutShort('Home', () => phone(`input keyevent ${HOME}`), 'Second task', openApp);
    say(await walk.shows(LEFT), 'and the foot says why it ended');
    await cutShort('the lock', () => phone('input keyevent KEYCODE_SLEEP'), 'Third task', unlock);
    await cutShort('an answered call', answerCall, 'Fourth task', hangUp);
    await saysThatCallEndedIt();
    await cutShort('the end of the app', kill, 'Fifth task', openAgain);
    await reachesItsAccountAlone();
  }, () => heard.told);
} finally {
  if (callIs() !== 'none') call('cancel');
  setRingVolume(loudness);
  phone(`am force-stop ${APP}`);
  adb('reverse', '--remove', `tcp:${SERVICES_PORT}`);
  await services.terminate();
}

process.exit(allHolds() ? 0 : 1);
