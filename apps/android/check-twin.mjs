#!/usr/bin/env node
// Holds the release drive's twin to the release it stands for, once both have been built in one call (android.md §11.3):
//
//   ./gradlew :app:assembleRelease :app:assembleTwin -Pwindmill.sentryDsn=… && node check-twin.mjs
//
// The library is the same to the byte, and so is every file but the code, its profile, the manifest, the resource table and the
// network's rules. In those only two addresses may differ, of the services and of the reports of what fails, and what plain HTTP
// needs. It fails where anything else does, naming each thing. Of two constructors, which take the address of the services, it holds
// the words alone: whatever else they do otherwise it prints and does not judge.

import { execFileSync } from 'node:child_process';
import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { join } from 'node:path';

import { Addressed, code, profile, strangeInFiles, strangeInManifest, strangeInRules, strangeInTable, table, tree } from './twin.mjs';

const app = join(import.meta.dirname, 'app');
const buildTools = join(process.env.ANDROID_HOME ?? join(homedir(), 'Library/Android/sdk'), 'build-tools/37.0.0');
const MANIFEST = 'AndroidManifest.xml';
const TABLE = 'resources.arsc';
const PROFILE = 'assets/dexopt/baseline.prof';

// The most of one kind that is worth reading.
const TOLD = 20;

const run = (program, ...asked) => execFileSync(program, asked, { maxBuffer: 1024 * 1024 * 1024 });
const text = (program, ...asked) => run(program, ...asked).toString('latin1');
const aapt2 = (...asked) => text(join(buildTools, 'aapt2'), 'dump', ...asked);

const folder = mkdtempSync(join(tmpdir(), 'windmill-twin-'));
process.once('exit', () => rmSync(folder, { recursive: true }));

function read(build) {
  const built = join(app, 'build/outputs/apk', build);
  const apks = readdirSync(built).filter((name) => name.endsWith('.apk'));
  if (apks.length !== 1) throw new Error(`the build named ${build} has left ${apks.length} apps, and one is wanted`);
  const apk = join(built, apks[0]);

  const files = new Map();
  for (const line of text('zipinfo', apk).split('\n')) {
    const [, listed, name] = /^(-\S+ +\S+ \S+ +\d+ \S+ \S+ \S+ \S+) (.+)$/.exec(line) ?? [];
    if (name) files.set(name, { listed, bytes: run('unzip', '-p', apk, name) });
  }

  const members = new Map();
  const dexes = [...files.keys()].filter((name) => /^classes\d*\.dex$/.test(name));
  for (const dex of dexes) {
    const { bytes } = files.get(dex);
    writeFileSync(join(folder, dex), bytes);
    const dump = text(join(buildTools, 'dexdump'), '-d', '-n', '-a', join(folder, dex));
    for (const [member, lines] of code(dump, bytes)) members.set(member, lines);
  }

  const resources = table(aapt2('resources', apk));
  return {
    files,
    dexes,
    code: members,
    table: resources,
    manifest: tree(aapt2('xmltree', '--file', MANIFEST, apk), resources.names),
    rules: resources.rules ? tree(aapt2('xmltree', '--file', resources.rules, apk), resources.names) : [],
    profile: profile(files.get(PROFILE).bytes),
  };
}

// Whom a build speaks to is written in one file, which each of the two has for itself.
const addressIn = (source, name) => {
  const [, address] = new RegExp(`${name} = "(.+)"`).exec(readFileSync(join(app, 'src', source, 'kotlin/works/windmill/app/Services.kt'), 'utf8')) ?? [];
  if (!address) throw new Error(`src/${source} names no ${name}`);
  return address;
};

// The map is long, and only one line of it is wanted.
const shrunk = (name) => {
  const [, short] = new RegExp(`^${name.replaceAll('.', '\\.')} -> (\\S+):$`, 'm').exec(readFileSync(join(app, 'build/outputs/mapping/release/mapping.txt'), 'latin1')) ?? [];
  if (!short) throw new Error(`the shrinker's map does not know ${name}`);
  return short.replaceAll('.', '/');
};

const release = read('release');
const twin = read('twin');
const cable = { services: addressIn('cable', 'ORIGIN'), reports: addressIn('cable', 'REPORTS') };
const addressed = new Addressed({ release: { services: addressIn('release', 'ORIGIN') }, cable }, shrunk);

const faults = [
  ['the files', strangeInFiles(release.files, twin.files, [...twin.dexes, PROFILE, MANIFEST, TABLE, twin.table.rules])],
  ['the manifest', strangeInManifest(release.manifest, twin.manifest)],
  ['the resource table', strangeInTable(release.table, twin.table)],
  ["the network's rules", strangeInRules(twin.rules)],
  ['the code', addressed.strangeInCode(release.code, twin.code)],
  ["the code's profile", release.profile.equals(twin.profile) ? [] : ['it names other methods']],
].filter(([, found]) => found.length > 0);

for (const [where, found] of faults) {
  console.error(`check-twin.mjs: the twin differs from the release in ${where}, in ${found.length} things that it may not:`);
  for (const each of found.slice(0, TOLD)) console.error(`  ${each}`);
}
if (faults.length > 0) process.exit(1);

const libraries = [...twin.files.keys()].filter((name) => name.endsWith('/libdevice_android.so'));
console.log(`check-twin.mjs: the twin is the release, ${libraries.join(' and ')} and all but five files to the byte`);
console.log(`check-twin.mjs: it speaks to ${cable.services} and tells ${cable.reports} what fails, where the release has its own two`);
console.log('check-twin.mjs: what takes the address does this in one of the two alone:');
for (const line of addressed.differs(release.code, twin.code)) console.log(`  ${line}`);
