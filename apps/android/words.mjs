#!/usr/bin/env node
// Fills the app's words from the iPhone's, which stand in its catalog in eight languages (android.md D-23).
//
//   node words.mjs            writes each module's values-…/strings.xml from its values/strings.xml
//   node words.mjs --check    writes nothing, and fails where a file is not what it would write
//
// English is written by hand, and is the iPhone's sentence to the letter. words.json holds every one that differs on
// purpose: what Android says, which sentence of the iPhone's catalog it stands for, why, and its words in the languages
// where the iPhone's do not serve. Whatever would leave a language empty, wrong or naming an iPhone stops it.
// A sentence may have parts to fill in, which each language puts where its grammar wants them.

import { existsSync, mkdirSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, relative } from 'node:path';
import { parseArgs } from 'node:util';

// The iPhone's name of each language, and the folder where Android looks for it.
const LANGUAGES = {
  bn: 'values-bn',
  de: 'values-de',
  es: 'values-es',
  fr: 'values-fr',
  id: 'values-in',
  'pt-BR': 'values-pt-rBR',
  ru: 'values-ru',
};
const RESOURCES = 'src/main/res';
const ENGLISH = 'values/strings.xml';

const { values: asked } = parseArgs({
  options: {
    check: { type: 'boolean', default: false },
    app: { type: 'string', default: import.meta.dirname },
    catalog: { type: 'string', default: join(import.meta.dirname, '../ios/App/Resources/Localizable.xcstrings') },
  },
});
const catalog = JSON.parse(readFileSync(asked.catalog, 'utf8')).strings;
const differing = JSON.parse(readFileSync(join(asked.app, 'words.json'), 'utf8'));

const broken = new Set();
const fail = (reason) => broken.add(reason);

// A text as a file of Android's holds it: a mark stands before what XML or Android's own reader would take otherwise,
// and a part to fill in has its place, which the iPhone names only where a language changes the order. Every part is a
// text, a number too: Android would write a number in the digits of the language, and Bengali has its own, while ours
// are Latin everywhere.
function written(text) {
  let place = 0;

  return text
    .replace(/%(?:(\d+)\$)?(?:lld|d|@)/g, (_, named) => `%${named ?? ++place}$s`)
    .replace(/[\\'"]|^[?@]/g, '\\$&')
    .replaceAll('\n', '\\n')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;');
}

const file = (sentences) => `<?xml version="1.0" encoding="utf-8"?>
<resources>
${sentences.map(([name, text]) => `    <string name="${name}">${text}</string>\n`).join('')}</resources>
`;

// A module's English, one sentence to a line. What is not to be translated is no sentence.
function englishSentences(module) {
  const path = join(module, RESOURCES, ENGLISH);
  const lines = readFileSync(join(asked.app, path), 'utf8')
    .split('\n')
    .filter((line) => line.startsWith('    ') && !line.includes('translatable="false"'));

  return lines.flatMap((line) => {
    const read = /^ {4}<string name="(\w+)">(.+)<\/string>$/.exec(line);
    if (!read) fail(`${path} has a line that words.mjs cannot read: ${line.trim()}`);
    return read ? [read.slice(1)] : [];
  });
}

// The iPhone's words serve wherever it says the same in English, and those of words.json come before them.
const sources = new Map(Object.keys(catalog).map((key) => [written(key), { key, words: {} }]));
for (const { android, iphone, why, words } of differing) {
  const said = catalog[iphone];
  if (!said) fail(`words.json: the iPhone's catalog no longer has "${iphone}"`);
  if (!why) fail(`words.json: "${android}" gives no reason`);

  // A capital is English's own: the other languages write a menu like a sentence on the iPhone too.
  const english = said?.localizations?.en?.stringUnit?.value ?? iphone;
  const alike = said && english.toLowerCase() === android.toLowerCase();
  sources.set(written(android), { key: alike ? iphone : null, words: words ?? {} });
}

// What a sentence leaves to be filled in, whatever the order.
const parts = (words) => (words.match(/%(\d+\$\w|.?)/g) ?? []).sort().join(' ');

function translated(english, language) {
  const source = sources.get(english);
  if (!source) {
    fail(`"${english}" is not what the iPhone says, and words.json does not say why`);
    return '';
  }

  const text = source.words[language] ?? catalog[source.key]?.localizations?.[language]?.stringUnit?.value ?? '';
  if (text === '') fail(`"${english}" is not said in ${language}`);
  if (/iPhone|iPad|iOS/.test(text)) fail(`"${english}" names an iPhone in ${language}: ${text}`);

  const words = written(text);
  if (parts(words) !== parts(english)) fail(`"${english}" has other parts to fill in in ${language}: ${text}`);
  return words;
}

const files = new Map();
const owners = new Map();
const spoken = new Set();
for (const module of readdirSync(asked.app).filter((name) => existsSync(join(asked.app, name, RESOURCES, ENGLISH)))) {
  const sentences = englishSentences(module);

  // Android puts the names of all modules into one list, where the second of two alike would win without a word.
  for (const [name, english] of sentences) {
    if (owners.has(name)) fail(`${owners.get(name)} and ${module} both have a sentence named ${name}`);
    owners.set(name, module);
    spoken.add(english);
  }

  for (const [language, folder] of Object.entries(sentences.length > 0 ? LANGUAGES : {})) {
    const words = sentences.map(([name, english]) => [name, translated(english, language)]);
    files.set(join(module, RESOURCES, folder, 'strings.xml'), file(words));
  }
}

for (const { android } of differing) {
  if (!spoken.has(written(android))) fail(`words.json: nothing in the app says "${android}"`);
}

for (const [path, words] of files) {
  const whole = join(asked.app, path);
  if (existsSync(whole) && readFileSync(whole, 'utf8') === words) files.delete(path);
  else if (asked.check) fail(`${path} is not what words.mjs writes`);
}

if (broken.size > 0) {
  for (const reason of broken) console.error(`words.mjs: ${reason}`);
  process.exit(1);
}

for (const [path, words] of files) {
  mkdirSync(join(asked.app, dirname(path)), { recursive: true });
  writeFileSync(join(asked.app, path), words);
}
console.log(`words.mjs: ${owners.size} sentences, each in ${Object.keys(LANGUAGES).length + 1} languages`);
