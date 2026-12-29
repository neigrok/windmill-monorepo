// Asks the probe's Coach a question on a phone and leaves, and says where that goes otherwise than it should: Android has
// a job for the turn from the moment of asking; the process is killed while the answer is still coming; Android starts it
// again by itself, and it reads the answer to its end without a word sent twice; the job is over with the turn, and the
// app shows the answer once it is opened again.
//
//   node drive/coach.mjs [--abi arm64-v8a] [--built]
//
// This machine plays the backend and the AI service at the other end of the cable. The process is killed as the system's
// own user, which an emulator allows and a phone does not. It clears what the app has kept.

import { createServer } from 'node:http';
import { parseArgs } from 'node:util';

import { adb, allHolds, APP, installProbe, open, OPTIONS, phone, say, screen, within } from './phone.mjs';
import { Walk } from './walk.mjs';

const SERVICES_PORT = 8972;
const PAGE = `${APP}/.probe.TurnActivity`;
const HOME = 3;
const JOB = 1;
// Android waits half a minute before it starts a job again whose process has died.
const RESTART = 120_000;

const { values: asked } = parseArgs({ options: OPTIONS });

const event = (id, name, data) => `id: ${id}\nevent: ${name}\ndata: ${JSON.stringify(data)}\n\n`;

// The first request for an answer gets its beginning and no end, and each later one gets all of it.
class Services {
  sent = [];
  results = [];
  #server = createServer((request, response) => {
    request.resume();
    request.on('end', () => this.#answer(request, response));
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

  #answer(request, response) {
    const json = (status, body) => response.writeHead(status, { 'content-type': 'application/json' }).end(JSON.stringify(body));
    const path = request.url.split('?')[0];
    if (path === '/v1/ai/installations') return json(201, { allowance: null, bound: false, credential: 'i'.repeat(43) });
    if (path === '/v1/ai/passes') return json(200, { expiresIn: 600_000, pass: 'pass' });

    const [, call, kind] = /^\/v1\/calls\/([^/]+)\/(\w+)$/.exec(path) ?? [];
    if (!call) return json(404, { error: 'not-found' });

    response.writeHead(200, { 'content-type': 'text/event-stream' });
    const began = event(1, 'started', { callId: call, served: 'small', maxTokens: 100 }) + event(2, 'text', { delta: 'Big ' });
    if (kind === 'text') {
      this.sent.push(call);
      response.write(began);
      return;
    }

    this.results.push(call);
    const message = { role: 'assistant', parts: [{ text: 'Big answer' }], carry: 'wm-carry.v1.one' };
    const ended = event(4, 'ended', { stop: 'completed', message, charged: '0.01', allowance: null });
    response.end(began + event(3, 'text', { delta: 'answer' }) + ended);
  }
}

const running = () => phone(`pidof ${APP} || true`).split(' ')[0];
const hasJob = () => new RegExp(`JOB #\\S+/${JOB}:.*${APP}`).test(phone(`dumpsys jobscheduler ${APP}`));

installProbe(asked);
const walk = new Walk('coach');
const services = new Services();
await services.listen();
adb('reverse', `tcp:${SERVICES_PORT}`, `tcp:${SERVICES_PORT}`);
phone(`pm clear ${APP}`);

try {
  await open(PAGE, "--es asks 'Big question'");
  await walk.say(await walk.holds('Coach on: true, typed: true, taken: true'), `the question is taken: ${screen().map(({ said }) => said).filter(Boolean).join(', ')}`);
  await walk.say(await walk.holds('Answer: Big '), 'the first words of the answer are shown as they come');
  await walk.say(hasJob(), 'Android has a job for the turn while the app is still in front');

  phone(`input keyevent ${HOME}`);
  const killed = running();
  phone(`su 0 kill -9 ${killed}`);
  await walk.say((await within(20_000, () => running() !== killed)) !== null, `the process ${killed} is dead while its answer comes`);
  await walk.say(services.results.length === 0, `until its death nothing but the question was asked: ${services.sent.length} sent, ${services.results.length} read again`);

  const isRead = await within(RESTART, () => services.results.length > 0);
  await walk.say(isRead !== null, `Android starts the app again by itself, as process ${running()}, and it asks for the rest of the answer`);
  const starts = phone('logcat -d -b system,main -s ActivityManager:I').split('\n').filter((line) => line.includes('Start proc') && line.includes(`:${APP}/`));
  const reason = starts.at(-1)?.split(' for ').at(-1) ?? 'nothing it tells of';
  await walk.say(reason.includes('BehindService'), `Android started it for the job, and for no page: ${reason}`);
  if (isRead === null) console.log(phone(`dumpsys jobscheduler ${APP}`));

  const isLetGo = await within(20_000, () => !hasJob());
  await walk.say(isLetGo !== null, 'the job is over with the turn');

  await open(PAGE);
  await walk.say(await walk.holds('Answer: Big answer'), 'the whole answer is there when the app is opened');
  await walk.say(await walk.holds('It is completed'), 'the turn is completed');
  say(services.sent.length === 1, `the service counts one question: ${services.sent.length}`);
  const isSame = services.results.length === 1 && services.results[0] === services.sent[0];
  say(isSame, `and one reading of the same answer: ${services.results.length}`);
  await walk.keepPicture('answered');
} finally {
  adb('reverse', '--remove', `tcp:${SERVICES_PORT}`);
  services.close();
}

process.exit(allHolds() ? 0 : 1);
