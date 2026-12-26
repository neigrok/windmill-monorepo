// Waits for a phone on the cable, runs the probe on it and says what only a phone can show: that the products' shared
// cases hold on its processor, how fast the app starts, what a call into the library costs, and that a crash in Kotlin,
// a panic in Rust and a crash of the library each reach us with names, and with nothing of the person or the phone.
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

const adb = (...command) => execFileSync(join(sdk, 'platform-tools/adb'), command, { encoding: 'utf8' });
const phone = (command) => adb('shell', command).trim();
const frames = (event) => event.exception.values.flatMap((exception) => exception.stacktrace?.frames ?? []);

// The events a phone reports, as Sentry's own door would take them.
class Collector {
  #events = [];
  #server = createServer((request, response) => {
    const chunks = [];
    request.on('data', (chunk) => chunks.push(chunk));
    request.on('end', () => {
      const body = Buffer.concat(chunks);
      const text = request.headers['content-encoding'] === 'gzip' ? gunzipSync(body) : body;
      this.#events.push(...Collector.events(text));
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

  async event(matches, waitMs) {
    for (const end = Date.now() + waitMs; Date.now() < end; await sleep(500)) {
      const found = this.#events.find(matches);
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
    return execFileSync(join(tools, tool), words, { encoding: 'utf8' });
  }

  kotlinClasses(event) {
    return frames(event).map((frame) => this.#classes.get(frame.module) ?? frame.module);
  }

  rustFunctions(event) {
    const buildId = /Build ID: (\w+)/.exec(this.#run('llvm-readelf', ['--notes', this.#library]))[1];
    const library = event.debug_meta.images.find((image) => image.code_id === buildId);
    if (!library) return [];

    const first = BigInt(library.image_addr);
    const last = first + BigInt(library.image_size);
    const addresses = frames(event)
      .map((frame) => BigInt(frame.instruction_addr))
      .filter((address) => address >= first && address < last)
      .map((address) => `0x${(address - first).toString(16)}`);
    const named = this.#run('llvm-symbolizer', [`--obj=${this.#library}`, '--demangle', ...addresses]);
    return named.split('\n').filter((line) => line.includes('::'));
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
const handed = `/sdcard/Android/data/${APP}/files/probe.json`;
phone(`rm -f ${handed}`);
phone(`am start -S -n ${APP}/.probe.ProbeActivity`);
let report = null;
for (const end = Date.now() + 120_000; report === null && Date.now() < end; await sleep(1_000)) {
  const text = phone(`cat ${handed} 2>/dev/null || true`);
  if (text) report = JSON.parse(text);
}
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
    named: (event) => names.kotlinClasses(event).includes(`${APP}.probe.ProbeActivity`),
  },
  {
    way: 'panic',
    told: (event) => event.exception?.values.some((exception) => exception.type === 'RustPanic'),
    named: (event) =>
      frames(event).some((frame) => frame.function === 'probe.fail') &&
      frames(event).some((frame) => frame.filename === 'crates/android/src/probe.rs' && frame.lineno > 0),
  },
  {
    way: 'native',
    told: (event) => event.exception?.values.some((exception) => exception.type === 'SIGABRT'),
    named: (event) => names.rustFunctions(event).some((name) => name.includes('Probe::crash')),
  },
];
adb('logcat', '-c');
for (const { way, told, named } of failures) {
  phone(`am start -S -n ${APP}/.probe.ProbeActivity --es fail ${way}`);
  await sleep(3_000);
  phone(`am start -S -W -n ${APP}/.MainActivity`);

  const event = await collector.event(told, 30_000);
  say(event !== null, `${way}: it is told`);
  if (event === null) continue;

  const extra = unwanted(event);
  say(named(event), `${way}: it names where`);
  say(!PERSONS_WORDS.test(JSON.stringify(event)), `${way}: it repeats no words of the failure`);
  say(extra.length === 0, `${way}: it holds only what may leave${extra.length ? `, and here also ${extra.join(', ')}` : ''}`);
}

// Android itself writes a Kotlin crash into the phone's log, words and all. A panic's words are ours to keep out of it.
say(!adb('logcat', '-d').includes(WORDS_OF_THE_PANIC), 'panic: its words are not in the phone\'s log');

names.forget();
adb('reverse', '--remove', `tcp:${COLLECTOR_PORT}`);
collector.close();
process.exit(found.every(Boolean) ? 0 : 1);
