// Waits for a phone on the cable, runs the probe on it and says what only a phone can show: that the products' shared
// cases hold on its processor, how fast the app starts, what a call into the library costs, that the look's parts draw,
// that a crash in Kotlin, a panic in Rust and a crash of the library each reach us with names, and with nothing of the
// person or the phone, and that a report whose answer was lost comes again.
//
//   node drive/probe.mjs [--starts 20] [--abi arm64-v8a] [--built]
//
// --built takes the app as it was last built. A figure over its aim is marked and fails nothing; anything else does.

import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { gunzipSync } from 'node:zlib';

import {
  adb, allHolds, APP, giveMoment, installProbe, isEmulator, OPTIONS, outputs, phone, say, sdk, within,
} from './phone.mjs';

const REPORT_PATH = '/report';
const PERSONS_WORDS = /J(ohn|ane) Doe/;
// Where every build but the release tells what fails, as src/cable says.
const COLLECTOR_PORT = 8971;
const WORDS_OF_THE_PANIC = 'John Doe';
const CALL_AIM_US = 20;
const KEPT_REPORTS = `/data/data/${APP}/cache/sentry`;

const { values: asked } = parseArgs({
  options: {
    ...OPTIONS,
    starts: { type: 'string', default: '20' },
  },
});

const clock = (at) => at.toISOString().slice(11, 23);
const frames = (event) => event.exception.values.flatMap((exception) => exception.stacktrace?.frames ?? []);

// What a phone tells: its failures, as Sentry's own door would take them, and the probe's report. It remembers every
// request and how it ended, also one that broke off or that nobody can read: those alone say why a report did not come.
class Collector {
  #asked = [];
  #manner = 'answers';
  #report = null;
  #server = createServer((request, response) => this.#hear(request, response));

  constructor() {
    this.#server.on('clientError', (error, socket) => {
      this.#asked.push({ at: new Date(), end: `no request that can be read, ${error.code}`, items: [] });
      socket.destroy();
    });
    this.#server.on('connection', (socket) => {
      const at = new Date();
      socket.on('close', () => {
        if (socket.bytesRead === 0) this.#asked.push({ at, end: 'a connection that closed without a word', items: [] });
      });
    });
  }

  listen() {
    return new Promise((resolve, reject) => {
      this.#server.once('error', reject).listen(COLLECTOR_PORT, '127.0.0.1', resolve);
    });
  }

  close() {
    this.#server.closeAllConnections();
    this.#server.close();
  }

  // How reports are met from now on: it 'answers', 'breaks off' or 'stays silent'. The last two read to the end first.
  meet(manner) {
    this.#manner = manner;
  }

  // A report as it came: what stands around it, and the event in it.
  told(matches, waitMs) {
    return within(waitMs, () => this.#reports('answered').find(({ event }) => matches(event)));
  }

  // The reports that were read since a moment and got no answer.
  unanswered(since) {
    return [...this.#reports('broken off by us'), ...this.#reports('left without an answer')].filter(({ at }) => at >= since);
  }

  // Every request, by when it came, what it held and how it ended.
  all() {
    return this.#asked.map(({ at, end, items }) => {
      const held = items.map(({ type, event }) => event?.exception?.values.map((exception) => exception.type).join(', ') ?? type);
      return `${clock(at)} ${held.join('; ') || 'nothing'}: ${end}`;
    });
  }

  report(waitMs) {
    return within(waitMs, () => this.#report);
  }

  #reports(end) {
    return this.#asked
      .filter((request) => request.end === end)
      .flatMap(({ at, items }) => items.map((item) => ({ at, ...item })))
      .filter(({ event }) => event !== null);
  }

  #hear(request, response) {
    const asked = { at: new Date(), end: 'cut off by the phone', items: [] };
    this.#asked.push(asked);

    const chunks = [];
    request.on('data', (chunk) => chunks.push(chunk));
    request.on('error', () => {});
    request.on('end', () => {
      try {
        const body = Buffer.concat(chunks);
        const text = request.headers['content-encoding'] === 'gzip' ? gunzipSync(body) : body;
        if (request.url === REPORT_PATH) this.#report = JSON.parse(text);
        else asked.items = Collector.items(text);
      } catch (error) {
        // An answer would let the phone delete what nobody has read.
        asked.end = `${Buffer.concat(chunks).length} bytes that nobody can read, ${error.message}`;
        request.socket.destroy();
        return;
      }

      const manner = request.url === REPORT_PATH ? 'answers' : this.#manner;
      if (manner === 'stays silent') {
        asked.end = 'left without an answer';
        return;
      }
      if (manner === 'breaks off') {
        asked.end = 'broken off by us';
        request.socket.destroy();
        return;
      }
      asked.end = 'answered';
      response.writeHead(200, { 'content-type': 'application/json' }).end('{}');
    });
  }

  // An envelope is a line of its own, then a line for each item and the item's bytes, as many as the line says.
  static items(body) {
    const items = [];
    const headEnd = body.indexOf('\n');
    const envelope = JSON.parse(body.subarray(0, headEnd));
    let at = headEnd + 1;
    while (at < body.length) {
      const lineEnd = body.indexOf('\n', at);
      const head = JSON.parse(body.subarray(at, lineEnd));
      const nextLine = body.indexOf('\n', lineEnd + 1);
      const end = head.length === undefined ? (nextLine < 0 ? body.length : nextLine) : lineEnd + 1 + head.length;
      const event = head.type === 'event' ? JSON.parse(body.subarray(lineEnd + 1, end)) : null;
      items.push({ envelope, type: head.type, event });
      at = end + 1;
    }
    if (items.length === 0) throw new Error('an envelope with nothing in it');
    return items;
  }
}

// The kept symbols of the library and the shrinker's map, by which a report is read.
class KeptNames {
  #folder = mkdtempSync(join(tmpdir(), 'windmill-symbols-'));
  #library = join(this.#folder, asked.abi, 'libdevice_android.so.dbg');
  #classes = new Map();

  constructor() {
    execFileSync('unzip', ['-q', join(outputs, 'native-debug-symbols/probe/native-debug-symbols.zip'), '-d', this.#folder]);
    for (const line of readFileSync(join(outputs, 'mapping/probe/mapping.txt'), 'utf8').split('\n')) {
      const renamed = /^(\S+) -> (\S+):$/.exec(line);
      if (renamed) this.#classes.set(renamed[2], renamed[1]);
    }
  }

  #run(tool, words) {
    const host = process.platform === 'darwin' ? 'darwin-x86_64' : 'linux-x86_64';
    const tools = join(sdk, 'ndk/30.0.16248370/toolchains/llvm/prebuilt', host, 'bin');
    return execFileSync(join(tools, tool), words, { encoding: 'utf8', stdio: 'pipe' });
  }

  kotlinClasses(event) {
    return frames(event).map((frame) => this.#classes.get(frame.module) ?? frame.module);
  }

  // The way to where a crash stands, outermost first: by its places in our library, and by the file of any other.
  // A function that is inlined has a place of its own here, by its short name.
  nativeWay(event) {
    const buildId = /Build ID: (\w+)/.exec(this.#run('llvm-readelf', ['--notes', this.#library]))[1];
    const library = event.debug_meta.images.find((image) => image.code_id === buildId);
    if (!library) return '';

    const first = BigInt(library.image_addr);
    const last = first + BigInt(library.image_size);
    const places = frames(event).flatMap((frame) => {
      const address = BigInt(frame.instruction_addr);
      if (address < first || address >= last) return [(frame.package ?? 'no file').split(/[/!]/).at(-1)];

      const words = [`--obj=${this.#library}`, '--output-style=JSON', `0x${(address - first).toString(16)}`];
      const [named] = JSON.parse(this.#run('llvm-symbolizer', words));
      return named.Symbol.map((place) => `${place.FunctionName} in ${place.FileName}:${place.Line}`).reverse();
    });
    return places.join(' > ');
  }

  forget() {
    rmSync(this.#folder, { recursive: true });
  }
}

const running = () => phone(`pidof ${APP} || true`).split(' ')[0];

// What the phone knows of a process that did not do what it was started for.
function tellOf(process) {
  console.log(process ? `         its process ${process} still ran, and said:` : '         its process was gone. Of crashes the phone says:');
  console.log(phone(process ? `logcat -d -t 80 --pid=${process}` : 'logcat -b crash -d -t 80'));
}

function tellWhatCame() {
  for (const request of collector.all()) console.log(`         ${request}`);
  if (collector.all().length === 0) console.log('         nothing');
}

// What came, what there is still to send, and whether Android lets Sentry try: it does once the net is called VALIDATED.
function tellOfKeptReports(start) {
  console.log(`         ${clock(new Date())}, after ${start}, what came:`);
  tellWhatCame();
  if (!isEmulator()) return;

  const files = phone(`su 0 find ${KEPT_REPORTS} -type f -exec ls -ln {} + 2>&1 || true`);
  console.log(`         what Sentry keeps on the phone:\n${files || '         nothing'}`);
  console.log(phone('dumpsys connectivity | grep -E "^Active default network|NetworkAgentInfo" | cut -c1-500'));
}

// A report that still lies on the phone goes out with the next start, and then it is late. One that does not is lost.
async function lookOnceMore(told) {
  tellOfKeptReports('the start that did not send it');
  phone(`am start -S -W -n ${APP}/.MainActivity`);

  const came = await collector.told(told, 30_000);
  tellOfKeptReports('one more');
  console.log(`         the report is ${came === null ? 'lost' : 'late'}`);
}

const share = (sorted, part) => sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * part))];

// A busy emulator now and then waits for the first frame in vain, and answers with no time.
async function coldStart() {
  let answer = '';
  for (let attempt = 0; attempt < 3; attempt += 1) {
    answer = phone(`am start -S -W -n ${APP}/.MainActivity`);
    const time = /TotalTime: (\d+)/.exec(answer);
    if (time !== null) return Number(time[1]);
    console.log('         a start was not timed, so it is made again');
    await sleep(3_000);
  }
  throw new Error(`Android timed none of three starts:\n${answer}`);
}

await installProbe(asked);

const collector = new Collector();
await collector.listen();
adb('reverse', `tcp:${COLLECTOR_PORT}`, `tcp:${COLLECTOR_PORT}`);

console.log('\nThe start, cold, from the tap to the first frame');
const starts = [];
for (let start = 0; start < Number(asked.starts); start += 1) {
  starts.push(await coldStart());
  await sleep(500);
}
starts.sort((one, other) => one - other);
console.log(`         ${starts.length} starts: ${share(starts, 0.5)} ms, one in twenty over ${share(starts, 0.95)} ms`);

console.log('\nThe library on this processor');
phone(`am start -S -n ${APP}/.probe.ProbeActivity --es report http://127.0.0.1:${COLLECTOR_PORT}${REPORT_PATH}`);
const report = await collector.report(120_000);
if (report === null) {
  say(false, 'the probe handed over no report within two minutes');
  tellOf(running());
} else {
  console.log(`         ${report.libraryBytes} bytes, first answer after ${report.firstAnswerMs} ms`);
  for (const [name, cost] of Object.entries(report.callsUs)) {
    const over = name === 'nothing' && cost.median > CALL_AIM_US ? `, over the aim of ${CALL_AIM_US} µs` : '';
    console.log(`         ${name}: first ${cost.first} µs, then ${cost.median} µs, one in twenty over ${cost.oneInTwenty} µs${over}`);
  }
  for (const file of report.files) {
    say(file.claimed > 0 && file.failures.length === 0, `${file.path}: ${file.claimed} cases`);
    for (const failure of file.failures) console.log(`         ${failure}`);
  }
  const kept = '[John Doe by trial token], readable false, then 0, [vault.lost]';
  say(report.sessions === kept, `the phone's own key closes the sessions, and nothing opens them without it: ${report.sessions}`);
}

console.log('\nThe look, shrunk as a release is');
phone(`am start -S -W -n ${APP}/works.windmill.gallery.GalleryActivity`);
await sleep(3_000);
say(/ResumedActivity.*GalleryActivity/.test(phone('dumpsys activity activities')), 'the gallery stands open');

console.log('\nThe ways to fail, each told at the next start');
const names = new KeptNames();
const MAY_LEAVE = {
  envelope: ['event_id', 'sdk', 'trace', 'sent_at'],
  sdk: ['name', 'version', 'packages', 'integrations'],
  package: ['name', 'version'],
  trace: ['trace_id', 'public_key', 'release', 'environment', 'sample_rand'],
  event: [
    'event_id', 'timestamp', 'level', 'release', 'environment', 'platform', 'sdk', 'threads', 'exception', 'debug_meta',
    'contexts',
  ],
  exception: ['type', 'module', 'thread_id', 'stacktrace', 'mechanism'],
  frame: [
    'filename', 'function', 'raw_function', 'symbol', 'module', 'package', 'lineno', 'colno', 'platform', 'in_app', 'native',
    'instruction_addr', 'symbol_addr', 'image_addr', 'addr_mode',
  ],
  app: ['app_identifier', 'app_name', 'app_version', 'app_build'],
  device: ['manufacturer', 'model', 'archs'],
  os: ['name', 'version', 'build', 'kernel_version'],
};
const beyond = (part, held) =>
  Object.keys(held ?? {}).filter((field) => !MAY_LEAVE[part]?.includes(field)).map((field) => `${part}.${field}`);
// A field may be on the list and hold what it should not: a part of Sentry's library is a word of its own, and the fraction a number.
const strange = ({ sdk, trace }) => [
  ...(sdk?.integrations ?? []).filter((part) => !/^[A-Z][A-Za-z]+(V2)?$/.test(part)).map((part) => `the part ${part}`),
  ...[trace?.sample_rand].filter((drawn) => drawn !== undefined && !(/^[01](\.\d+)?$/.test(drawn) && Number(drawn) <= 1))
    .map((drawn) => `the fraction ${drawn}`),
];
const unwanted = ({ envelope, event }) => [
  ...strange(envelope),
  ...beyond('envelope', envelope),
  ...beyond('sdk', envelope.sdk),
  ...(envelope.sdk?.packages ?? []).flatMap((held) => beyond('package', held)),
  ...beyond('trace', envelope.trace),
  ...beyond('event', event),
  ...event.exception.values.flatMap((exception) => beyond('exception', exception)),
  ...frames(event).flatMap((frame) => beyond('frame', frame)),
  ...Object.entries(event.contexts ?? {}).flatMap(([context, held]) => beyond(context, held)),
];
const failures = [
  {
    way: 'kotlin',
    told: (event) => event.exception?.values.some((exception) => exception.type === 'IllegalStateException'),
    places: (event) => names.kotlinClasses(event),
    where: (place) => place === `${APP}.probe.ProbeActivity`,
  },
  {
    way: 'panic',
    told: (event) => event.exception?.values.some((exception) => exception.type === 'RustPanic'),
    places: (event) => [frames(event).map((frame) => frame.function ?? `${frame.filename}:${frame.lineno}`).join(' in ')],
    where: (place) => /^probe\.fail in crates\/android\/src\/probe\.rs:\d+$/.test(place),
  },
  {
    way: 'native',
    told: (event) => event.exception?.values.some((exception) => exception.type === 'SIGABRT'),
    places: (event) => [names.nativeWay(event)],
    // From Kotlin's bridge through our exported function to the line: each frame is found by the tables of the one above it.
    where: (place) =>
      /libjnidispatch\.so > uniffi_device_android_fn_method_probe_crash in .*\bcrash in \S*crates\/android\/src\/probe\.rs:\d+ > /.test(place),
  },
];
adb('logcat', '-c');
const traces = [];
const fractions = [];
for (const { way, told, places, where } of failures) {
  phone(`am start -S -n ${APP}/.probe.ProbeActivity --es fail ${way}`);
  await sleep(3_000);
  const failed = running();
  phone(`am start -S -W -n ${APP}/.MainActivity`);

  const came = await collector.told(told, 30_000);
  say(came !== null, `${way}: it is told`);
  if (came === null) {
    tellOf(failed);
    await lookOnceMore(told);
    continue;
  }
  const { envelope, event } = came;
  if (envelope.trace) traces.push(envelope.trace.trace_id);
  if (envelope.trace?.sample_rand) fractions.push(envelope.trace.sample_rand);

  const named = places(event);
  say(named.some(where), `${way}: it names where${named.some(where) ? '' : `, and here only ${named.join(', ') || 'nothing'}`}`);

  const extra = unwanted(came);
  say(!PERSONS_WORDS.test(JSON.stringify(came)), `${way}: it repeats no words of the failure`);
  say(extra.length === 0, `${way}: it holds only what may leave${extra.length ? `, and here also ${extra.join(', ')}` : ''}`);
}

// Each came from a start of its own, so what they share of a trace would tell the installation.
say(new Set(traces).size === traces.length, 'no two starts share a trace');
say(new Set(fractions).size === fractions.length, `no two starts share a fraction: ${fractions.join(', ')}`);

// Android itself writes a Kotlin crash into the phone's log, words and all. A panic's words are ours to keep out of it.
say(!adb('logcat', '-d').includes(WORDS_OF_THE_PANIC), 'panic: its words are not in the phone\'s log');

names.forget();
const slowest = starts.at(-1);

// The report of a start that crashed goes out again with every start, once in each, until an answer comes.
async function startUnanswered(manner) {
  collector.meet(manner);
  const since = new Date();
  const took = await coldStart();
  const sent = await within(10_000, () => collector.unanswered(since)[0]);
  say(sent !== null, `the report goes out with a start, and the other end ${manner}`);

  const answerable = new Date();
  await giveMoment();
  say(collector.unanswered(answerable).length === 0, 'it does not go out again in that start');
  return { took, sent };
}

// After a crash at its start the app sends the report before it goes on, and Sentry gives that up to five seconds.
console.log('\nA report whose answer is lost');
collector.meet('stays silent');
phone(`am start -S -n ${APP}/.probe.ProbeActivity --es fail kotlin`);
await sleep(3_000);
const first = await startUnanswered('stays silent');
say(first.took < slowest + 6_000, `it holds up the start after the crash for five seconds at most: ${first.took} ms`);
const second = await startUnanswered('stays silent');
say(second.took < slowest + 1_000, `it does not hold up the start after that: ${second.took} ms, where the slowest before took ${slowest} ms`);
const third = await startUnanswered('breaks off');
say(third.took < slowest + 1_000, `it does not hold up a start by breaking off: ${third.took} ms`);

collector.meet('answers');
phone(`am start -S -W -n ${APP}/.MainActivity`);
const arrived = await collector.told((event) => event.event_id === first.sent?.event.event_id, 10_000);
say(arrived !== null, 'the same report comes again and is answered');
if (arrived === null) tellOfKeptReports('the start that should have brought it');

console.log('\nEvery request of these starts');
tellWhatCame();
adb('reverse', '--remove', `tcp:${COLLECTOR_PORT}`);
collector.close();

console.log('\nA report that reaches nobody');
phone(`am start -S -n ${APP}/.probe.ProbeActivity --es fail kotlin`);
await sleep(3_000);
const alone = await coldStart();
say(alone < slowest + 1_000, `it does not hold up the next start: ${alone} ms, where the slowest before took ${slowest} ms`);
process.exit(allHolds() ? 0 : 1);
