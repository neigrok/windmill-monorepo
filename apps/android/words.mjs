#!/usr/bin/env node
// Fills the app's words from the iPhone's, which stand in its catalog in eight languages (android.md D-23).
//
//   node words.mjs            writes each module's values-…/strings.xml from its values/strings.xml
//   node words.mjs --check    writes nothing, and fails where a file is not what it would write
//
// English is written by hand, and is the iPhone's sentence to the letter. words.json holds every one that differs on
// purpose: what Android says, which sentence of the iPhone's catalog it stands for, why, and its words in the languages
// where the iPhone's do not serve, by their forms for a sentence that counts. With a name it is about that one sentence, where English says two things alike.
// One that means the person's iPhone says so, and may name it. Whatever would leave a language empty, wrong or naming an iPhone stops it.
// A sentence may have parts to fill in, which each language puts where its grammar wants them. One that counts stands in
// <plurals>, and each language brings the forms that it has. One that counts two things stands in a <string> with a
// place for each, and what counts stands beside it in <plurals> of its own, under its name and the iPhone's for the part:
// for a sentence named "left" that counts steps, "left_steps".
// A sentence that names the phone has another for a wide window, under the same name in values-sw600dp/strings.xml.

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
// The words of every window, and those that a wide one says otherwise: a tablet is no phone.
const WINDOWS = ['', '-sw600dp'];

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
// an apostrophe is curly though the iPhone's catalog has straight ones too, and a part to fill in has its place, which
// the iPhone names only where a language changes the order. Every part is a text, a number too: Android would write a
// number in the digits of the language, and Bengali has its own, while ours are Latin everywhere. No line's end takes a
// load from its unit.
function written(text) {
  let place = 0;

  return text
    .replace(/%(?:(\d+)\$)?(?:lld|d|@)/g, (_, named) => `%${named ?? ++place}$s`)
    .replaceAll("'", '’')
    .replace(/[\\"]|^[?@]/g, '\\$&')
    .replaceAll('\n', '\\n')
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replace(/(%\d+\$s) (?=(?:kg|кг)(?!\p{L}))/gu, '$1\\u00A0');
}

// A sentence is a text, or its forms by the names Android has for them where it counts.
function element([name, words]) {
  if (typeof words === 'string') return `    <string name="${name}">${words}</string>\n`;

  const forms = Object.entries(words).map(([form, text]) => `        <item quantity="${form}">${text}</item>\n`);
  return `    <plurals name="${name}">\n${forms.join('')}    </plurals>\n`;
}

const file = (sentences) => `<?xml version="1.0" encoding="utf-8"?>
<resources>
${sentences.map(element).join('')}</resources>
`;

// A module's English, one sentence to a line, and one that counts on a line for each form. What is not to be translated
// is no sentence.
function englishSentences(module, window) {
  const path = join(module, RESOURCES, `values${window}`, 'strings.xml');
  if (!existsSync(join(asked.app, path))) return [];

  const lines = readFileSync(join(asked.app, path), 'utf8')
    .split('\n')
    .filter((line) => line.startsWith('    ') && !line.includes('translatable="false"'));

  const sentences = [];
  let forms = null;
  for (const line of lines) {
    if (line.includes("'")) fail(`${path} has a straight apostrophe: ${line.trim()}`);
    if (/%\d+\$s kg\b/.test(line)) fail(`${path} lets a line's end take a load from its unit, for want of \\u00A0: ${line.trim()}`);
    const sentence = /^ {4}<string name="(\w+)">(.+)<\/string>$/.exec(line);
    const counted = /^ {4}<plurals name="(\w+)">$/.exec(line);
    const form = /^ {8}<item quantity="(\w+)">(.+)<\/item>$/.exec(line);

    if (sentence) sentences.push(sentence.slice(1));
    else if (counted) sentences.push([counted[1], (forms = {})]);
    else if (form && forms) forms[form[1]] = form[2];
    else if (line !== '    </plurals>') fail(`${path} has a line that words.mjs cannot read: ${line.trim()}`);
  }

  return sentences;
}

// The iPhone's words serve wherever it says the same in English, and those of words.json come before them.
const sources = new Map(Object.keys(catalog).map((key) => [written(key), { key, words: {} }]));
const named = new Map();
for (const { android, name, iphone, why, meansIphone = false, words = {} } of differing) {
  const said = catalog[iphone];
  if (!said) fail(`words.json: the iPhone's catalog no longer has "${iphone}"`);
  if (!why) fail(`words.json: "${android}" gives no reason`);

  // A capital is English's own: the other languages write a menu like a sentence on the iPhone too.
  const english = said?.localizations?.en?.stringUnit?.value ?? iphone;
  const alike = said && written(english).toLowerCase() === written(android).toLowerCase();
  const source = { key: alike ? iphone : null, meansIphone, words };
  if (name) named.set(name, source);
  else sources.set(written(android), source);
}

// What a sentence leaves to be filled in, whatever the order.
const parts = (words) => (words.match(/%(\d+\$\w|.?)/g) ?? []).sort().join(' ');

function translated(name, english, language) {
  const source = named.get(name) ?? sources.get(english);
  if (!source) {
    fail(`"${english}" is not what the iPhone says, and words.json does not say why`);
    return '';
  }

  const text = source.words[language] ?? catalog[source.key]?.localizations?.[language]?.stringUnit?.value ?? '';
  if (text === '') fail(`"${english}" is not said in ${language}`);
  if (!source.meansIphone && /iPhone|iPad|iOS/.test(text)) fail(`"${english}" names an iPhone in ${language}: ${text}`);

  const words = written(text);
  if (parts(words) !== parts(english)) fail(`"${english}" has other parts to fill in in ${language}: ${text}`);
  return words;
}

// The forms of a sentence that counts, as the iPhone has them. Android asks for "other" where it knows no better. Where
// the count is one part among others, the iPhone keeps the forms of that part alone, and each makes a whole sentence here.
const FORMS = ['zero', 'one', 'two', 'few', 'many', 'other'];
function formsOf(key, language) {
  const said = catalog[key]?.localizations?.[language];
  const [name, counted] = Object.entries(said?.substitutions ?? {})[0] ?? [];
  const plural = (counted ?? said)?.variations?.plural ?? {};

  const whole = (form) => {
    const words = plural[form].stringUnit.value;
    if (!counted) return words;

    const part = words.replace('%arg', () => `%${counted.argNum}$lld`);
    return said.stringUnit.value.replace(new RegExp(`%(?:\\d+\\$)?#@${name}@`), () => part);
  };
  return Object.fromEntries(FORMS.filter((form) => plural[form]).map((form) => [form, written(whole(form))]));
}

function translatedForms(english, language) {
  const source = sources.get(english.other);
  const own = source?.words[language];
  if (!own && (!source?.key || JSON.stringify(english).toLowerCase() !== JSON.stringify(formsOf(source.key, 'en')).toLowerCase())) {
    fail(`"${english.other}" does not count as the iPhone does`);
    return {};
  }

  const forms = own ? Object.fromEntries(Object.entries(own).map(([form, text]) => [form, written(text)])) : formsOf(source.key, language);
  if (!forms.other) fail(`"${english.other}" is not counted in ${language}`);
  for (const text of Object.values(forms)) {
    if (/iPhone|iPad|iOS/.test(text)) fail(`"${english.other}" names an iPhone in ${language}: ${text}`);
    if (parts(text) !== parts(english.other)) fail(`"${english.other}" has other parts to fill in in ${language}: ${text}`);
  }
  return forms;
}

// Sentences that count two things. Two of them may be one in English around what they count, so each is known by its parts.
const withParts = (key, language) => {
  const said = catalog[key].localizations?.[language];
  const forms = Object.entries(said?.substitutions ?? {}).map(([part, { variations }]) => [
    part,
    Object.fromEntries(
      FORMS.filter((form) => variations.plural[form]).map((form) => [
        form,
        written(variations.plural[form].stringUnit.value.replace('%arg', '%lld')),
      ]),
    ),
  ]);
  return { whole: written((said?.stringUnit?.value ?? '').replace(/%(\d+)\$#@\w+@/g, '%$1$$@')), parts: new Map(forms) };
};
const joined = Object.keys(catalog)
  .filter((key) => Object.keys(catalog[key].localizations?.en?.substitutions ?? {}).length > 1)
  .map((key) => ({ key, ...withParts(key, 'en') }));

// Each sentence of a module that counts two things, and each of its parts, by its name.
function joinedSentences(sentences) {
  const english = new Map(sentences);
  const found = new Map();

  for (const [name, whole] of sentences) {
    const source = joined.find(
      (known) =>
        known.whole === whole &&
        [...known.parts].every(([part, forms]) => JSON.stringify(english.get(`${name}_${part}`)) === JSON.stringify(forms)),
    );
    if (!source) continue;

    found.set(name, (language) => withParts(source.key, language).whole);
    for (const part of source.parts.keys()) {
      found.set(`${name}_${part}`, (language) => withParts(source.key, language).parts.get(part) ?? {});
    }
  }
  return found;
}

// A form may leave its number out, as "one of your roadmaps" does, but not the one that stands for all numbers.
function checked(name, english, words, language) {
  const whole = words.other ?? words;
  if (whole === '' || typeof whole !== 'string') fail(`${name} is not said in ${language}`);
  else if (parts(whole) !== parts(english.other ?? english)) fail(`${name} has other parts to fill in in ${language}: ${whole}`);
  return words;
}

const files = new Map();
const owners = new Map();
const spoken = new Set();
for (const module of readdirSync(asked.app).filter((name) => existsSync(join(asked.app, name, RESOURCES, 'values/strings.xml')))) {
  const everywhere = new Map(englishSentences(module, ''));

  for (const window of WINDOWS) {
    const sentences = englishSentences(module, window);

    // Android puts the names of all modules into one list, where the second of two alike would win without a word.
    for (const [name, english] of sentences) {
      const inWindow = name + window;
      if (owners.has(inWindow)) fail(`${owners.get(inWindow)} and ${module} both have a sentence named ${name}`);
      if (!everywhere.has(name)) fail(`${module} says ${name} in a wide window alone`);
      owners.set(inWindow, module);
      spoken.add(name).add(english.other ?? english);
    }

    const joinedHere = joinedSentences(sentences);
    for (const [language, folder] of Object.entries(sentences.length > 0 ? LANGUAGES : {})) {
      const words = sentences.map(([name, english]) => [
        name,
        joinedHere.has(name)
          ? checked(name, english, joinedHere.get(name)(language), language)
          : typeof english === 'string' ? translated(name, english, language) : translatedForms(english, language),
      ]);
      files.set(join(module, RESOURCES, folder + window, 'strings.xml'), file(words));
    }
  }
}

for (const { android, name } of differing) {
  if (!spoken.has(name ?? written(android))) fail(`words.json: nothing in the app says "${android}"`);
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
