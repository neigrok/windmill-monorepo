// Asks Gym's Coach on a phone as a person does, through the field of its room, and says where that goes otherwise than it
// should: the first question waits for the word about the AI service; Android has a job for the turn from the moment of
// asking; the process is killed while the answer is still coming; Android starts it again by itself, and it reads the
// answer to its end without a word sent twice. That answer is reported. Then a change to a routine is asked for, reviewed
// and applied; what one reads stands still while an answer comes; TalkBack is given an answer once; and the room is read
// in German and in the largest text.
//
//   node drive/coach.mjs [--abi arm64-v8a] [--built]
//
// This machine plays the backend and the AI service at the other end of the cable. The process is killed as the system's
// own user, which an emulator allows and a phone does not. It clears what the app has kept. Pictures of the whole way lie
// in build/drive afterwards.

import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';

import { adb, allHolds, APP, installProbe, OPTIONS, phone, say, screen, sdk, within } from './phone.mjs';
import { openApp, Walk } from './walk.mjs';

const SERVICES_PORT = 8972;
const HOME = 3;
const BACK = 4;
const JOB = 1;
// Android waits half a minute before it starts a job again whose process has died.
const RESTART = 120_000;
// So many seconds Android is asked for what it tells TalkBack.
const LISTENS = 15;

const ROUTINE = 'Big day';
const FIELD = 'Ask about your training';
const SEND = 'Ask Coach';

const { values: asked } = parseArgs({ options: OPTIONS });

const event = (id, name, data) => `id: ${id}\nevent: ${name}\ndata: ${JSON.stringify(data)}\n\n`;
const words = (id, delta) => event(id, 'text', { delta });
const ended = (id, stop, parts) =>
  event(id, 'ended', { stop, message: { role: 'assistant', parts, carry: 'wm-carry.v1.one' }, charged: '0.01', allowance: null });

// Each question begins an answer that comes as far as its test needs, and `end` says the rest.
class Services {
  sent = [];
  results = [];
  reports = [];
  #open = null;
  #server = createServer((request, response) => {
    const chunks = [];
    request.on('data', (chunk) => chunks.push(chunk));
    request.on('end', () => this.#answer(request, Buffer.concat(chunks).toString(), response));
  });

  listen() {
    return new Promise((resolve, reject) => {
      this.#server.once('error', reject).listen(SERVICES_PORT, '127.0.0.1', resolve);
    });
  }

  close() {
    this.#server.closeAllConnections();
    this.#server.close();
  }

  end(text, whole) {
    const { response, last } = this.#open;
    this.#open = null;
    response.end(words(last + 1, text) + ended(last + 2, 'completed', [{ text: whole }]));
  }

  #answer(request, body, response) {
    const json = (status, told) => response.writeHead(status, { 'content-type': 'application/json' }).end(JSON.stringify(told));
    const path = request.url.split('?')[0];
    if (path === '/v1/ai/installations') return json(201, { allowance: null, bound: false, credential: 'i'.repeat(43) });
    if (path === '/v1/ai/passes') return json(200, { expiresIn: 600_000, pass: 'pass' });

    if (path === '/v1/feedback') {
      this.reports.push(JSON.parse(body));
      return json(202, { ok: true });
    }

    const [, call, kind] = /^\/v1\/calls\/([^/]+)\/(\w+)$/.exec(path) ?? [];
    if (!call) return json(404, { error: 'not-found' });

    response.writeHead(200, { 'content-type': 'text/event-stream' });
    const began = event(1, 'started', { callId: call, served: 'small', maxTokens: 100 });
    if (kind !== 'text') {
      this.results.push(call);
      response.end(began + words(2, 'Big ') + words(3, 'answer') + ended(4, 'completed', [{ text: 'Big answer' }]));
      return;
    }

    this.sent.push(call);
    const said = body.replaceAll(/\\+"/g, '"');
    if (said.includes('Heavier squat') && !said.includes('Long question')) return response.end(began + this.#proposal(said));

    const beginning = said.includes('Long question') ? LONG : 'Big ';
    response.write(began + words(2, beginning));
    this.#open = { response, last: 2 };
  }

  // Coach reads the routines first, then proposes a change to the one it found, and then says so.
  #proposal(said) {
    if (said.includes('Heavier sets')) return words(2, 'Have a look.') + ended(3, 'completed', [{ text: 'Have a look.' }]);

    const routine = /"routines":\[\{.*?"id":"([\w-]{8,64})"/.exec(said)?.[1];
    const calls = (id, name, input) => ended(2, 'tool_calls', [{ toolCall: { id, name, input } }]);
    if (!routine) return calls('reads', 'list_routines', { routineId: null });

    const sets = Array.from({ length: 3 }, () => ({ reps: 5, weightKg: 102.5 }));
    return calls('proposes', 'propose_routine_change', {
      entries: [{ exerciseId: 'back-squat', sets }],
      id: 'proposal-one',
      name: null,
      removes: [],
      routineId: routine,
      summary: 'Heavier sets.',
    });
  }
}

const LONG = Array.from({ length: 40 }, (_, at) => `Part ${at + 1}\n\n`).join('');

const running = () => phone(`pidof ${APP} || true`).split(' ')[0];
const hasJob = () => new RegExp(`JOB #\\S+/${JOB}:.*${APP}`).test(phone(`dumpsys jobscheduler ${APP}`));

// Android looks through its jobs when something happens to one, and nothing may happen on an emulator for minutes. With -s it
// starts the job only where everything the job waits for is there, and says so where it is not.
const askForJob = () => phone(`cmd jobscheduler run -s ${APP} ${JOB} 2>&1 || true`);

const walk = new Walk('coach');
const services = new Services();

async function type(question) {
  await walk.tap(FIELD);
  await sleep(2_000);
  phone(`input text ${question.replaceAll(' ', '%s')}`);
}

async function hideKeyboard() {
  const isUp = () => /mInputShown=true/.test(phone('dumpsys input_method'));
  if (!isUp()) return;

  phone(`input keyevent ${BACK}`);
  await within(10_000, () => !isUp());
}

async function ask(question) {
  await type(question);
  await walk.tap(SEND);
}

async function consent() {
  console.log('\nThe first question');
  await walk.tap('Coach');
  say(await walk.holds('I can help you with'), 'Coach says what it can do');
  await walk.keepPicture('greeting');

  await type('Big question');
  await walk.keepPicture('typed');
  await walk.tap(SEND);
  say(await walk.shows('Turn on Coach?'), 'before the first word goes the person is asked about the AI service');
  await walk.keepPicture('turn-on');
  await walk.tap('Not now');
  say(await walk.shows('Big question'), 'after Not now the question stands in its field');
  say(services.sent.length === 0, 'and nothing was sent');

  await walk.tap(SEND);
  await walk.tap('Turn on');
  say(await walk.shows('Stop response'), 'after Turn on it goes by itself, and Stop stands where the arrow was');
  say(await walk.holds('Big question'), 'the question stands in its conversation');
  await walk.keepPicture('answering');
}

async function killed() {
  console.log('\nKilled while it is answered');
  say(hasJob(), 'Android has a job for the turn while the app is still in front');

  phone(`input keyevent ${HOME}`);
  const process = running();
  phone(`su 0 kill -9 ${process}`);
  say((await within(20_000, () => running() !== process)) !== null, `the process ${process} is dead while its answer comes`);
  say(services.results.length === 0, `until its death nothing but the question was asked: ${services.sent.length} sent, ${services.results.length} read again`);

  const isReadAgain = () => within(RESTART, () => services.results.length > 0);
  const isReadByItself = (await isReadAgain()) !== null;
  if (!isReadByItself) console.log(`         Android has put the job off for ${RESTART / 1000} seconds and is asked for it once: ${askForJob()}`);
  const isRead = isReadByItself || (await isReadAgain()) !== null;
  const starter = isReadByItself ? 'Android starts the app again by itself' : 'Asked once, Android starts the app again';
  say(isRead, `${starter}, as process ${running()}, and it asks for the rest of the answer`);
  const starts = phone('logcat -d -b system,main -s ActivityManager:I').split('\n').filter((line) => line.includes('Start proc') && line.includes(`:${APP}/`));
  const reason = starts.at(-1)?.split(' for ').at(-1) ?? 'nothing it tells of';
  say(reason.includes('BehindService'), `Android started it for the job, and for no page: ${reason}`);
  if (!isRead) console.log(phone(`dumpsys jobscheduler ${APP}`));
  say((await within(20_000, () => !hasJob())) !== null, 'the job is over with the turn');

  await openApp();
  await walk.tap('Coach');
  await walk.tap('History');
  await walk.tap('Big question');
  say(await walk.holds('Big answer'), 'the whole answer is there when the app is opened');
  say(await walk.isGone('Stop response'), 'and nothing is under way');
  say(services.sent.length === 1, `the service counts one question: ${services.sent.length}`);
  const isSame = services.results.length === 1 && services.results[0] === services.sent[0];
  say(isSame, `and one reading of the same answer: ${services.results.length}`);
  await walk.keepPicture('answered');
}

async function reported() {
  console.log('\nAn answer is reported');
  const { x, y } = await walk.place('Big answer');
  phone(`input swipe ${x} ${y} ${x} ${y} 1000`);
  await walk.tap('Report answer');
  say(await walk.shows('Windmill gets your question, this answer and what you write here.'), 'the dialog says what is sent');
  await walk.tap('What’s wrong? (optional)');
  await sleep(2_000);
  phone('input text Wrong%ssum');
  await walk.keepPicture('report');
  await walk.tap('Send');
  say(await walk.shows('Thanks. Windmill got your report.'), 'and a line says that it came through');

  const [report, ...more] = services.reports;
  const text = 'What is wrong:\nWrong sum\n\nQuestion:\nBig question\n\nAnswer:\nBig answer';
  const isWhole = more.length === 0 && report?.context === 'coach-answer' && report.message === text;
  say(isWhole, `the service got one, with what the dialog names: ${JSON.stringify(services.reports)}`);
}

async function proposal() {
  console.log('\nA change to a routine');
  await ask('Heavier squat');
  say(await walk.shows('Review'), 'Coach proposes a change, and its card stands in the conversation');
  await hideKeyboard();
  await walk.keepPicture('proposal');
  await walk.tap('Review');
  say(await walk.shows('Apply'), 'the change is applied from its review alone');
  await walk.keepPicture('review');
  await walk.tap('Apply');
  say(await walk.holds(`Applied · ${ROUTINE}`), 'and the card says that it is applied');
  await walk.keepPicture('applied');

  await walk.tap('Routines');
  await walk.tap(ROUTINE);
  say(await walk.holds('102.5'), 'the routine has its new load');
  await walk.keepPicture('routine');
  await walk.tap('Back');
}

// Whatever Android tells TalkBack while `during` goes on. Nothing else can read the screen meanwhile.
async function announced(during) {
  const adbPath = join(sdk, 'platform-tools/adb');
  const listener = spawn(adbPath, ['shell', `timeout ${LISTENS} uiautomator events`], { stdio: ['ignore', 'pipe', 'ignore'] });
  const isOver = new Promise((resolve) => listener.once('close', resolve));
  let heard = '';
  listener.stdout.on('data', (chunk) => (heard += chunk));
  await sleep(4_000);
  await during();

  await isOver;
  // An event begins with its moment. A line end is no end of one: the words that are told have their own.
  return heard.split(/^(?=\d\d-\d\d \d\d:\d\d:\d\d)/m).filter((event) => event.includes('TYPE_ANNOUNCEMENT'));
}

async function readingBack() {
  console.log('\nReading back while an answer comes');
  await walk.tap('Coach');
  await ask('Long question');
  say(await walk.holds('Part 40'), 'a long answer has come to its fortieth part');
  await hideKeyboard();
  await walk.shows('Part 40');

  const { x, y } = await walk.place('Part 34');
  phone(`input swipe ${x} ${y} ${x} ${y + 500} 800`);
  say(await walk.shows('Jump to latest'), 'after a drag back one reads there');
  const parts = () => screen().filter(({ said }) => /^Part \d+$/.test(said)).map(({ said, y: at }) => `${said} at ${at}`).join(', ');
  const stood = parts();

  const told = await announced(async () => services.end('Part 41\n\nPart 42', `${LONG}Part 41\n\nPart 42`));
  await walk.isGone('Stop response');
  const stands = parts();
  say(stood === stands, `what one reads has not moved as the answer ended: ${stood === stands ? stands : `${stood}, then ${stands}`}`);
  const isWhole = told.length === 1 && told[0].includes('Part 1\n') && told[0].includes('Part 42');
  say(isWhole, `TalkBack is given the answer once, and whole: ${isWhole ? 'from Part 1 to Part 42' : JSON.stringify(told)}`);
  await walk.keepPicture('reading-back');

  await walk.tap('Jump to latest');
  say(await walk.shows('Part 42'), 'and one tap leads to its end');
}

async function otherReaders() {
  // An app has a language of its own from Android 13 on.
  if (Number(phone('getprop ro.build.version.sdk')) < 33) return;

  console.log('\nIn German and in the largest text');
  phone(`cmd locale set-app-locales ${APP} --user 0 --locales de-DE`);
  await sleep(3_000);
  await openApp();
  say(await walk.shows('Verlauf'), 'the room speaks German');
  await walk.keepPicture('german');

  phone('settings put system font_scale 2.0');
  await sleep(3_000);
  await openApp();
  say(await walk.holds('Part 42'), 'and holds the end of the answer in the largest text');
  await walk.keepPicture('german-text-200');

  phone(`cmd locale set-app-locales ${APP} --user 0 --locales en-US`);
  await sleep(3_000);
  await openApp();
  await walk.shows('History');
  await walk.keepPicture('text-200');
}

await installProbe(asked);
await services.listen();
adb('reverse', `tcp:${SERVICES_PORT}`, `tcp:${SERVICES_PORT}`);
phone(`pm clear ${APP}`);

try {
  await walk.run(async () => {
    await walk.makeRoutine(ROUTINE);
    await consent();
    await killed();
    await reported();
    await proposal();
    await readingBack();
    await otherReaders();
  });
} finally {
  phone('settings put system font_scale 1.0');
  adb('reverse', '--remove', `tcp:${SERVICES_PORT}`);
  services.close();
}

process.exit(allHolds() ? 0 : 1);
