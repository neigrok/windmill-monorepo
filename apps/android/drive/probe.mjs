// Waits for a phone on the cable, runs the probe on it and says what only a phone can show: that the products' shared
// cases hold on its processor, how fast the app starts, what a call into the library costs, that the look's parts draw,
// and that a crash in Kotlin, a panic in Rust and a crash of the library each reach us with names, and with nothing of
// the person or the phone.
//
//   node drive/probe.mjs [--starts 20] [--abi arm64-v8a] [--built]
//
// --built takes the app as it was last built. A figure over its aim is marked and fails nothing; anything else does.

import { execFileSync, spawnSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { createServer } from 'node:http';
import { homedir, tmpdir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';
import { gunzipSync } from 'node:zlib';

const APP = 'works.windmill.app';
const COLLECTOR_PORT = 8971;
const REPORT_PATH = '/report';
const PERSONS_WORDS = /J(ohn|ane) Doe/;
const WORDS_OF_THE_PANIC = 'John Doe';
const CALL_AIM_US = 20;

const { values: asked } = parseArgs({
  options: {
    starts: { type: 'string', default: '20' },
    abi: { type: 'string', default: 'arm64-v8a' },
    built: { type: 'boolean', default: false },
  },
});

const project = join(import.meta.dirname, '..');
const sdk = process.env.ANDROID_HOME ?? join(homedir(), 'Library/Android/sdk');
const outputs = join(project, 'app/build/outputs');

// A phone's log is longer than the megabyte Node keeps of an answer by itself.
const adb = (...command) =>
  execFileSync(join(sdk, 'platform-tools/adb'), command, { encoding: 'utf8', maxBuffer: 256 * 1024 * 1024 });
const phone = (command) => adb('shell', command).trim();
const frames = (event) => event.exception.values.flatMap((exception) => exception.stacktrace?.frames ?? []);

// What a phone tells: its failures, as Sentry's own door would take them, and the probe's report.
class Collector {
  #events = [];
  #report = null;
  #server = createServer((request, response) => {
    const chunks = [];
    request.on('data', (chunk) => chunks.push(chunk));
    request.on('end', () => {
      const body = Buffer.concat(chunks);
      const text = request.headers['content-encoding'] === 'gzip' ? gunzipSync(body) : body;
      if (request.url === REPORT_PATH) this.#report = JSON.parse(text);
      else this.#events.push(...Collector.events(text));
      response.writeHead(200, { 'content-type': 'application/json' }).end('{}');
    });
  });

  listen() {
    return new Promise((resolve, reject) => {
      this.#server.once('error', reject).listen(COLLECTOR_PORT, '127.0.0.1', resolve);
    });
  }

  close() {
    this.#server.close();
  }

  event(matches, waitMs) {
    return Collector.within(waitMs, () => this.#events.find(matches));
  }

  report(waitMs) {
    return Collector.within(waitMs, () => this.#report);
  }

  static async within(waitMs, look) {
    for (const end = Date.now() + waitMs; Date.now() < end; await sleep(500)) {
      const found = look();
      if (found) return found;
    }
    return null;
  }

  // An envelope is a line of its own, then a line for each item and the item's bytes, as many as the line says.
  static events(envelope) {
    const events = [];
    let at = envelope.indexOf('\n') + 1;
    while (at > 0 && at < envelope.length) {
      const lineEnd = envelope.indexOf('\n', at);
      const head = JSON.parse(envelope.subarray(at, lineEnd));
      const nextLine = envelope.indexOf('\n', lineEnd + 1);
      const end = head.length === undefined ? (nextLine < 0 ? envelope.length : nextLine) : lineEnd + 1 + head.length;
      if (head.type === 'event') events.push(JSON.parse(envelope.subarray(lineEnd + 1, end)));
      at = end + 1;
    }
    return events;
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

  // Where in Rust the frames stand. A function that is inlined has a frame of its own here, by its short name.
  rustPlaces(event) {
    const buildId = /Build ID: (\w+)/.exec(this.#run('llvm-readelf', ['--notes', this.#library]))[1];
    const library = event.debug_meta.images.find((image) => image.code_id === buildId);
    if (!library) return [];

    const first = BigInt(library.image_addr);
    const last = first + BigInt(library.image_size);
    const addresses = frames(event)
      .map((frame) => BigInt(frame.instruction_addr))
      .filter((address) => address >= first && address < last)
      .map((address) => `0x${(address - first).toString(16)}`);
    const named = this.#run('llvm-symbolizer', [`--obj=${this.#library}`, '--output-style=JSON', ...addresses]);
    const places = named.trim().split('\n').flatMap((line) => JSON.parse(line)).flatMap((address) => address.Symbol);
    return places.map((place) => `${place.FunctionName} in ${place.FileName}:${place.Line}`);
  }

  forget() {
    rmSync(this.#folder, { recursive: true });
  }
}

const found = [];
const say = (holds, text) => {
  found.push(holds);
  console.log(`${holds ? '  ok   ' : '  FAIL '} ${text}`);
};
const share = (sorted, part) => sorted[Math.min(sorted.length - 1, Math.floor(sorted.length * part))];

if (!asked.built) {
  const dsn = `http://probe@127.0.0.1:${COLLECTOR_PORT}/1`;
  const built = spawnSync(
    join(project, 'gradlew'),
    [':app:assembleProbe', `-Pwindmill.sentryDsn=${dsn}`, `-Pwindmill.abis=${asked.abi}`],
    { cwd: project, stdio: 'inherit' },
  );
  if (built.status !== 0) process.exit(1);
}

console.log('Waiting for a phone on the cable, with debugging allowed on it.');
adb('wait-for-device');
console.log(
  `${phone('getprop ro.product.manufacturer')} ${phone('getprop ro.product.model')}, ` +
    `Android ${phone('getprop ro.build.version.release')}, pages of ${phone('getconf PAGE_SIZE')} bytes`,
);
if (!phone('getprop ro.product.cpu.abilist').split(',').includes(asked.abi)) {
  console.error(`This phone does not run ${asked.abi}. Name one of its own with --abi: ${phone('getprop ro.product.cpu.abilist')}`);
  process.exit(1);
}

const collector = new Collector();
await collector.listen();
adb('reverse', `tcp:${COLLECTOR_PORT}`, `tcp:${COLLECTOR_PORT}`);
adb('install', '-r', join(outputs, 'apk/probe/app-probe.apk'));

console.log('\nThe start, cold, from the tap to the first frame');
const starts = [];
for (let start = 0; start < Number(asked.starts); start += 1) {
  const answer = phone(`am start -S -W -n ${APP}/.MainActivity`);
  starts.push(Number(/TotalTime: (\d+)/.exec(answer)[1]));
  await sleep(500);
}
starts.sort((one, other) => one - other);
console.log(`         ${starts.length} starts: ${share(starts, 0.5)} ms, one in twenty over ${share(starts, 0.95)} ms`);

console.log('\nThe library on this processor');
phone(`am start -S -n ${APP}/.probe.ProbeActivity --es report http://127.0.0.1:${COLLECTOR_PORT}${REPORT_PATH}`);
const report = await collector.report(120_000);
if (report === null) {
  say(false, 'the probe handed over no report within two minutes');
} else {
  console.log(`         ${report.libraryBytes} bytes, loaded in ${report.loadingMs} ms, first answer after ${report.firstAnswerMs} ms`);
  for (const [name, cost] of Object.entries(report.callsUs)) {
    const over = name === 'nothing' && cost.median > CALL_AIM_US ? `, over the aim of ${CALL_AIM_US} µs` : '';
    console.log(`         ${name}: first ${cost.first} µs, then ${cost.median} µs, one in twenty over ${cost.oneInTwenty} µs${over}`);
  }
  for (const file of report.files) {
    say(file.claimed > 0 && file.failures.length === 0, `${file.path}: ${file.claimed} cases`);
    for (const failure of file.failures) console.log(`         ${failure}`);
  }
}

console.log('\nThe look, shrunk as a release is');
phone(`am start -S -W -n ${APP}/works.windmill.gallery.GalleryActivity`);
await sleep(3_000);
say(/ResumedActivity.*GalleryActivity/.test(phone('dumpsys activity activities')), 'the gallery stands open');

console.log('\nThe ways to fail, each told at the next start');
const names = new KeptNames();
const MAY_LEAVE = {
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
  Object.keys(held).filter((field) => !MAY_LEAVE[part]?.includes(field)).map((field) => `${part}.${field}`);
const unwanted = (event) => [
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
    places: (event) => names.rustPlaces(event),
    where: (place) => /(?:^|::)crash in .*crates\/android\/src\/probe\.rs:\d+$/.test(place),
  },
];
adb('logcat', '-c');
for (const { way, told, places, where } of failures) {
  phone(`am start -S -n ${APP}/.probe.ProbeActivity --es fail ${way}`);
  await sleep(3_000);
  phone(`am start -S -W -n ${APP}/.MainActivity`);

  const event = await collector.event(told, 30_000);
  say(event !== null, `${way}: it is told`);
  if (event === null) continue;

  const named = places(event);
  say(named.some(where), `${way}: it names where${named.some(where) ? '' : `, and here only ${named.join(', ') || 'nothing'}`}`);

  const extra = unwanted(event);
  say(!PERSONS_WORDS.test(JSON.stringify(event)), `${way}: it repeats no words of the failure`);
  say(extra.length === 0, `${way}: it holds only what may leave${extra.length ? `, and here also ${extra.join(', ')}` : ''}`);
}

// Android itself writes a Kotlin crash into the phone's log, words and all. A panic's words are ours to keep out of it.
say(!adb('logcat', '-d').includes(WORDS_OF_THE_PANIC), 'panic: its words are not in the phone\'s log');

names.forget();
adb('reverse', '--remove', `tcp:${COLLECTOR_PORT}`);
collector.close();
process.exit(found.every(Boolean) ? 0 : 1);
