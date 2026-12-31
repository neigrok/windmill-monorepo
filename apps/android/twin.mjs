// What the release drive's twin may differ in from the release it stands for: whom it speaks to, whom it tells what fails, and what
// plain HTTP needs (android.md §11.3). Every rule takes what check-twin.mjs has read of both, and answers with whatever else differs.

import { inflateSync } from 'node:zlib';

const NETWORK_RULES = 'xml/network_security_config';
const NAMES_NETWORK_RULES = `A: http://schemas.android.com/apk/res/android:networkSecurityConfig(0x01010527)=@${NETWORK_RULES}`;

// Encryption is asked for of everybody but the machine itself.
const RULES = [
  'E: network-security-config',
  'E: domain-config',
  'A: cleartextTrafficPermitted=true',
  'E: domain',
  'A: includeSubdomains=false',
  "T: '127.0.0.1'",
];

// The two addresses. Where the release tells what fails is given to its build, and is none of ours to know here.
const SERVICES = '"whom the app speaks to"';
const REPORTS = '"whom it tells what fails"';
const REPORTS_OF_A_RELEASE = /"https:\/\/[^@"]+@[^"]+"/;

// Both constructors take whom the app speaks to, so the shrinker writes them otherwise in each build. These are the only words
// that come with it.
const NETWORK = 'works.windmill.system.OkHttpNetwork';
const APP = 'works.windmill.app.WindmillApplication';
const WORDS_OF_PLAIN_HTTP = ['"127.0.0.1"', '"only this machine is spoken to without TLS"'];

// The lines that one of the two holds more often than the other.
function unlike(release, twin) {
  const more = (lines, others) => {
    const left = new Map();
    for (const line of others) left.set(line, (left.get(line) ?? 0) + 1);
    return lines.filter((line) => {
      const count = left.get(line) ?? 0;
      left.set(line, count - 1);
      return count <= 0;
    });
  };
  return [...more(release, twin).map((line) => `- ${line}`), ...more(twin, release).map((line) => `+ ${line}`)];
}

function strange(release, twin) {
  if (release.length === twin.length && release.every((line, at) => line === twin[at])) return [];

  const lines = unlike(release, twin);
  return lines.length > 0 ? lines : ['the same lines in another order'];
}

const without = (lines, taken) => lines.filter((line) => !taken.includes(line));

// The twin has these lines and is the release otherwise.
const strangeBeside = (needed, release, twin) => [
  ...without(needed, twin).map((line) => `- ${line}, which plain HTTP needs`),
  ...strange(release, without(twin, needed)),
];

// A resource goes by its name, since one more moves the numbers of those behind it.
export function table(dump) {
  const names = new Map();
  const lines = dump.split('\n').map((line) => {
    const [, id, name] = /^ *resource (0x[0-9a-f]+) (\S+)/.exec(line) ?? [];
    if (id) names.set(id, name);
    return line.trim().replace(/^resource 0x[0-9a-f]+ /, 'resource ').replace(/ entryCount=\d+$/, '');
  });

  const at = lines.findIndex((line) => line === `resource ${NETWORK_RULES}`);
  const [, rules] = /^\(\) \(file\) (\S+) type=XML$/.exec(lines[at + 1] ?? '') ?? [];
  return { lines, names, rules: at < 0 ? undefined : rules };
}

export const tree = (dump, names) =>
  dump
    .split('\n')
    .map((line) => line.trim().replace(/ \(line=\d+\)$/, '').replace(/@(0x[0-9a-f]+)/g, (whole, id) => (names.has(id) ? `@${names.get(id)}` : whole)))
    .filter(Boolean);

// The code by its methods and fields, each under its class's name. Whatever is a number of the whole file is left out, since one
// text more moves it. A table within a method is told in short, so it is read from the file itself.
export function code(dump, dex) {
  const members = new Map();
  let annotations = [];
  let owner = '';
  let name = '';
  let lines = [];

  for (const line of dump.split('\n')) {
    if (/^Class #\d+ annotations:$/.test(line)) {
      annotations = lines = [];
      continue;
    }
    if (/^Class #|^ {4}#\d+ +: \(in |^ {2}source_file_idx |^ {6}(registers|ins|outs|insns size) /.test(line)) continue;

    const [, field, said] = /^ {2}(Class descriptor| {4}name| {4}type) +: '(.*)'$/.exec(line) ?? [];
    if (field === 'Class descriptor') {
      owner = said;
      lines = annotations;
      annotations = [];
      members.set(owner, lines);
      continue;
    }
    if (field === '    name') {
      name = said;
      continue;
    }
    if (field === '    type') {
      lines = [];
      members.set(`${owner}.${name}${said}`, lines);
      continue;
    }

    const [, place, step, act] = /^([0-9a-f]+): [0-9a-f. ]+\|(\[?[0-9a-f]+\]?):? ?(.*)$/.exec(line) ?? [];
    if (step === undefined) {
      lines.push(line.trim().replace(/^Annotations on (\w+) #\d+/, 'Annotations on $1'));
      continue;
    }
    if (step.startsWith('[')) continue;

    const [, units] = /-data \((\d+) units\)$/.exec(act) ?? [];
    const start = parseInt(place, 16);
    lines.push(units ? `${act} ${dex.subarray(start, start + 2 * units).toString('hex')}` : act.replace(/ \/\/ \w+@[0-9a-f]+$/, ''));
  }
  return members;
}

// What Android compiles ahead, by the numbers of the methods. It names the code it was made of by a sum over the whole of it.
export function profile(bytes) {
  const [HEAD, SUM, SUM_END, FIXED] = [17, 8, 12, 16];
  const body = inflateSync(bytes.subarray(HEAD));

  let at = 0;
  for (let files = bytes[8]; files > 0; files -= 1) {
    body.fill(0, at + SUM, at + SUM_END);
    at += FIXED + body.readUInt16LE(at);
  }
  return body;
}

export function strangeInFiles(release, twin, mayDiffer) {
  const found = [];
  for (const name of new Set([...release.keys(), ...twin.keys()])) {
    if (mayDiffer.includes(name)) continue;
    if (!twin.has(name)) found.push(`- ${name}`);
    else if (!release.has(name)) found.push(`+ ${name}`);
    else if (release.get(name).listed !== twin.get(name).listed || !release.get(name).bytes.equals(twin.get(name).bytes)) found.push(`other bytes in ${name}`);
  }
  return found;
}

export const strangeInManifest = (release, twin) => strangeBeside([NAMES_NETWORK_RULES], release, twin);

export const strangeInTable = (release, twin) =>
  strangeBeside([`resource ${NETWORK_RULES}`, `() (file) ${twin.rules} type=XML`], release.lines, twin.lines);

export const strangeInRules = (rules) => strange(RULES, rules);

// What each build has made of its two addresses, as src/release and src/cable name them. `shrunk` finds the name the shrinker gave a
// class.
export class Addressed {
  #release;
  #cable;
  #constructors;

  constructor({ release, cable }, shrunk) {
    this.#release = release;
    this.#cable = cable;
    this.#constructors = [`L${APP.replaceAll('.', '/')};.<init>()V`, `L${shrunk(NETWORK)};.<init>(`];
  }

  // Each build's own address goes by what it is for. One that stands in the wrong build stays as it is, and differs.
  #ofRelease = (line) => line.replace(`"${this.#release.services}"`, SERVICES).replace(REPORTS_OF_A_RELEASE, REPORTS);
  #ofTwin = (line) => line.replace(`"${this.#cable.services}"`, SERVICES).replace(`"${this.#cable.reports}"`, REPORTS);

  #takesOne(member) {
    return this.#constructors.some((each) => member.startsWith(each));
  }

  #linesThatTakeOne(code, named) {
    return [...code].filter(([member]) => this.#takesOne(member)).flatMap(([, lines]) => lines.map(named));
  }

  // What the constructors do in one build alone, whatever places they do it in.
  differs(release, twin) {
    const acts = (lines) =>
      lines
        .filter((line) => !line.startsWith('catches'))
        .map((line) => line.replace(/\bv\d+\b/g, 'v').replace(/, [0-9a-f]{4} \/\/ [+-][0-9a-f]+$/, ''));
    return unlike(acts(this.#linesThatTakeOne(release, this.#ofRelease)), acts(this.#linesThatTakeOne(twin, this.#ofTwin)));
  }

  strangeInCode(release, twin) {
    const reports = [...release.values()].some((lines) => lines.some((line) => REPORTS_OF_A_RELEASE.test(line)));
    if (!reports) return ['the release was built without windmill.sentryDsn, so it holds no reporter and is not the app that goes out'];

    const found = [];
    for (const member of new Set([...release.keys(), ...twin.keys()])) {
      if (this.#takesOne(member)) continue;
      if (!twin.has(member)) found.push(`- ${member}`);
      else if (!release.has(member)) found.push(`+ ${member}`);
      else found.push(...strange(release.get(member).map(this.#ofRelease), twin.get(member).map(this.#ofTwin)).map((line) => `${member}: ${line}`));
    }

    const words = (lines) => lines.flatMap((line) => /^const-string(?:\/jumbo)? \w+, (".*")$/.exec(line)?.[1] ?? []);
    const mayDiffer = [`- ${SERVICES}`, ...[SERVICES, ...WORDS_OF_PLAIN_HTTP].map((word) => `+ ${word}`)];
    const others = unlike(words(this.#linesThatTakeOne(release, this.#ofRelease)), words(this.#linesThatTakeOne(twin, this.#ofTwin)));
    return [...found, ...without(others, mayDiffer).map((line) => `the words of what takes the address: ${line}`)];
  }
}
