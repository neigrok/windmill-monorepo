import { strict as assert } from 'node:assert';
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, test } from 'node:test';

const LANGUAGES = ['bn', 'de', 'es', 'fr', 'id', 'pt-BR', 'ru'];
const folders = [];
after(() => folders.forEach((folder) => rmSync(folder, { recursive: true })));

const said = (word) => ({
  localizations: Object.fromEntries(LANGUAGES.map((language) => [language, { stringUnit: { value: word(language) } }])),
});
const named = (english, word) => {
  const sentence = said(word);
  sentence.localizations.en = { stringUnit: { value: english } };
  return sentence;
};

// An app of two modules, whose English is given, beside an iPhone that says what is given.
function app({ gym = {}, shell = {}, wide = {}, iphone, differing = [] }) {
  const folder = mkdtempSync(join(tmpdir(), 'windmill-words-'));
  folders.push(folder);

  const written = [['gym', 'values', gym], ['shell', 'values', shell], ['shell', 'values-sw600dp', wide]];
  for (const [module, values, sentences] of written) {
    const english = join(folder, module, 'src/main/res', values);
    const lines = Object.entries(sentences).map(([name, words]) => {
      if (typeof words === 'string') return `    <string name="${name}">${words}</string>\n`;
      const forms = Object.entries(words).map(([form, text]) => `        <item quantity="${form}">${text}</item>\n`);
      return `    <plurals name="${name}">\n${forms.join('')}    </plurals>\n`;
    });
    mkdirSync(english, { recursive: true });
    writeFileSync(join(english, 'strings.xml'), `<resources>\n${lines.join('')}</resources>\n`);
  }
  writeFileSync(join(folder, 'words.json'), JSON.stringify(differing));
  writeFileSync(join(folder, 'catalog.json'), JSON.stringify({ strings: iphone }));

  return {
    run(...options) {
      const script = join(import.meta.dirname, 'words.mjs');
      const here = ['--app', folder, '--catalog', join(folder, 'catalog.json')];
      const { stderr } = spawnSync(process.execPath, [script, ...here, ...options], { encoding: 'utf8' });
      return stderr.trim().split('\n').filter(Boolean);
    },
    file: (module, language) => join(folder, module, `src/main/res/values-${language}/strings.xml`),
    spoken(module, language) {
      const file = readFileSync(this.file(module, language), 'utf8');
      const sentences = file.matchAll(/(?:name|quantity)="(\w+)">(.*)<\/(?:string|item)>/g);
      return Object.fromEntries([...sentences].map(([, name, text]) => [name, text]));
    },
  };
}

test('every sentence is the iPhone\'s, written as Android reads it', () => {
  const it = app({
    shell: { rest: 'Rest', undone: 'You can’t undo this' },
    iphone: {
      Rest: said((language) => `"Pause" & <${language}>\n?`),
      "You can't undo this": said(() => "@ l'instant"),
    },
  });

  assert.deepEqual(it.run(), []);
  assert.deepEqual(it.spoken('shell', 'pt-rBR'), {
    rest: '\\"Pause\\" &amp; &lt;pt-BR>\\n?',
    undone: '\\@ l’instant',
  });
  assert.deepEqual(it.run('--check'), []);
});

const counted = (forms) => ({
  variations: { plural: Object.fromEntries(Object.entries(forms).map(([form, value]) => [form, { stringUnit: { value } }])) },
});

test('two sentences that are one in English are told apart by the name', () => {
  const it = app({
    gym: { delete_routine: 'Delete %1$s?' },
    shell: { delete_page: 'Delete %1$s?' },
    iphone: { 'Delete %@?': said(() => 'Weg mit %@?'), 'page.question': named('Delete %@?', () => 'Weg mit der Seite vom %@?') },
    differing: [{ android: 'Delete %@?', name: 'delete_page', iphone: 'page.question', why: 'It has a name there.' }],
  });

  assert.deepEqual(it.run(), []);
  assert.deepEqual(it.spoken('gym', 'de'), { delete_routine: 'Weg mit %1$s?' });
  assert.deepEqual(it.spoken('shell', 'de'), { delete_page: 'Weg mit der Seite vom %1$s?' });
});

test('a sentence that counts has the forms of each language, and English those of the iPhone', () => {
  const sets = {
    localizations: {
      en: counted({ one: '%lld set', other: '%lld sets' }),
      ...Object.fromEntries(LANGUAGES.map((language) => [language, counted({ other: `%lld ${language}` })])),
      ru: counted({ many: '%lld подходов', one: '%lld подход', other: '%lld подхода' }),
    },
  };

  const it = app({ gym: { sets: { one: '%1$s set', other: '%1$s sets' } }, iphone: { '%lld sets': sets } });
  assert.deepEqual(it.run(), []);
  assert.deepEqual(it.spoken('gym', 'ru'), { one: '%1$s подход', many: '%1$s подходов', other: '%1$s подхода' });
  assert.deepEqual(it.spoken('gym', 'in'), { other: '%1$s id' });

  const menu = app({
    gym: { sets: { one: '%1$s set', other: '%1$s sets' } },
    iphone: { '%lld Sets': { localizations: { ...sets.localizations, en: counted({ one: '%lld Set', other: '%lld Sets' }) } } },
    differing: [{ android: '%lld sets', iphone: '%lld Sets', why: 'A menu is written like a sentence' }],
  });
  assert.deepEqual(menu.run(), []);
  assert.deepEqual(menu.spoken('gym', 'in'), { other: '%1$s id' });

  const own = app({
    gym: { sets: { one: '%1$s set', other: '%1$s sets' } },
    iphone: { '%lld sets': sets },
    differing: [{ android: '%lld sets', iphone: '%lld sets', why: 'It names an iPhone', words: { de: { one: '%lld Satz', other: '%lld Sätze' } } }],
  });
  assert.deepEqual(own.run(), []);
  assert.deepEqual(own.spoken('gym', 'de'), { one: '%1$s Satz', other: '%1$s Sätze' });
  assert.deepEqual(own.spoken('gym', 'in'), { other: '%1$s id' });

  const named = { localizations: { ...sets.localizations, de: counted({ other: '%lld auf dem iPhone' }) } };
  const iphones = app({ gym: { sets: { one: '%1$s set', other: '%1$s sets' } }, iphone: { '%lld sets': named } });
  assert.deepEqual(iphones.run(), ['words.mjs: "%1$s sets" names an iPhone in de: %1$s auf dem iPhone']);

  const other = app({ gym: { sets: { one: 'A set', other: '%1$s sets' } }, iphone: { '%lld sets': sets } });
  assert.deepEqual(new Set(other.run()), new Set(['words.mjs: "%1$s sets" does not count as the iPhone does']));
});

test('a sentence that counts two things has a place for each, and is known by what it counts', () => {
  const two = (whole, steps, maps) => ({
    stringUnit: { value: whole },
    substitutions: {
      steps: { argNum: 1, ...counted({ one: `%arg ${steps}`, other: `%arg ${steps}s` }) },
      maps: { argNum: 2, ...counted({ one: `one ${maps}`, other: `%arg ${maps}s` }) },
    },
  });
  const inAll = (steps) => ({
    localizations: {
      en: two('%1$#@steps@ in %2$#@maps@', steps, 'map'),
      ...Object.fromEntries(LANGUAGES.map((language) => [language, two('%2$#@maps@: %1$#@steps@', `${language} ${steps}`, 'm')])),
    },
  });

  const it = app({
    gym: {
      left: '%1$s in %2$s',
      left_steps: { one: '%1$s deep step', other: '%1$s deep steps' },
      left_maps: { one: 'one map', other: '%1$s maps' },
    },
    iphone: { '%lld steps in %lld maps': inAll('step'), '%lld deep steps in %lld maps': inAll('deep step') },
  });

  assert.deepEqual(it.run(), []);
  assert.deepEqual(
    readFileSync(it.file('gym', 'de'), 'utf8').split('\n').slice(2, -2),
    [
      '    <string name="left">%2$s: %1$s</string>',
      '    <plurals name="left_steps">',
      '        <item quantity="one">%1$s de deep step</item>',
      '        <item quantity="other">%1$s de deep steps</item>',
      '    </plurals>',
      '    <plurals name="left_maps">',
      '        <item quantity="one">one m</item>',
      '        <item quantity="other">%1$s ms</item>',
      '    </plurals>',
    ],
  );
});

test('a sentence that counts one of its parts has a whole sentence for each form', () => {
  const partly = (value, forms) => ({ stringUnit: { value }, substitutions: { sets: { argNum: 2, ...counted(forms) } } });
  const it = app({
    gym: { sets_of_all: { one: '%1$s of %2$s set', other: '%1$s of %2$s sets' } },
    iphone: {
      '%lld of %lld sets': {
        localizations: {
          ...Object.fromEntries(LANGUAGES.map((language) => [language, partly('%2$#@sets@: %1$lld', { other: '%arg Satz' })])),
          en: partly('%1$lld of %2$#@sets@', { one: '%arg set', other: '%arg sets' }),
        },
      },
    },
  });

  assert.deepEqual(it.run(), []);
  assert.deepEqual(it.spoken('gym', 'de'), { other: '%2$s Satz: %1$s' });
});

test('a part to fill in is a text, a number too, and stands where each language puts it', () => {
  const it = app({
    shell: { page: 'Page %1$s of %2$s', saved: '%1$s is saved' },
    iphone: {
      'Page %lld of %lld': said((language) => (language === 'bn' ? '%2$lld/%1$lld' : `${language} %lld, %lld`)),
      '%@ is saved': said((language) => `${language} %@`),
    },
  });

  assert.deepEqual(it.run(), []);
  assert.deepEqual(it.spoken('shell', 'bn'), { page: '%2$s/%1$s', saved: 'bn %1$s' });
  assert.deepEqual(it.spoken('shell', 'de'), { page: 'de %1$s, %2$s', saved: 'de %1$s' });
});

test('a sentence that differs on purpose takes its own words, and the iPhone\'s where the English is the same', () => {
  const it = app({
    shell: { only_device: 'Only on this device', only_phone: 'Only on this phone', next: 'Next' },
    iphone: {
      'Only on this phone': said((language) => (language === 'de' ? 'Nur auf diesem iPhone' : `phone, ${language}`)),
      'graph.next': named('Next', (language) => `next, ${language}`),
    },
    differing: [
      {
        android: 'Only on this device',
        iphone: 'Only on this phone',
        why: 'A tablet is no phone',
        words: Object.fromEntries(LANGUAGES.map((language) => [language, `device, ${language}`])),
      },
      {
        android: 'Only on this phone',
        iphone: 'Only on this phone',
        why: 'German names the iPhone',
        words: { de: 'Nur auf diesem Telefon' },
      },
      { android: 'Next', iphone: 'graph.next', why: 'The mark of a step' },
    ],
  });

  assert.deepEqual(it.run(), []);
  assert.deepEqual(it.spoken('shell', 'de'), {
    only_device: 'device, de',
    only_phone: 'Nur auf diesem Telefon',
    next: 'next, de',
  });
  assert.deepEqual(it.spoken('shell', 'ru'), { only_device: 'device, ru', only_phone: 'phone, ru', next: 'next, ru' });
});

test('a sentence that means the iPhone of its person says so, and names it in every language', () => {
  const words = Object.fromEntries(LANGUAGES.map((language) => [language, `your iPhone, ${language}`]));
  const it = (entry) =>
    app({
      shell: { cancel: 'Cancel it on your iPhone' },
      iphone: { Cancel: said((language) => `cancel, ${language}`) },
      differing: [{ android: 'Cancel it on your iPhone', iphone: 'Cancel', why: 'Nothing here cancels it', words, ...entry }],
    });

  const meant = it({ meansIphone: true });
  assert.deepEqual(meant.run(), []);
  assert.deepEqual(meant.spoken('shell', 'de'), { cancel: 'your iPhone, de' });
  assert.equal(it({}).run().length, LANGUAGES.length);
});

test('a sentence that names the phone has another for a wide window, in every language', () => {
  const device = { android: 'On this device', iphone: 'On this phone', why: 'A tablet is no phone' };
  const it = app({
    shell: { here: 'On this phone', you: 'You' },
    wide: { here: 'On this device' },
    iphone: { 'On this phone': said((language) => `phone, ${language}`), You: said((language) => language) },
    differing: [{ ...device, words: Object.fromEntries(LANGUAGES.map((language) => [language, `device, ${language}`])) }],
  });

  assert.deepEqual(it.run(), []);
  assert.deepEqual(it.spoken('shell', 'de'), { here: 'phone, de', you: 'de' });
  assert.deepEqual(it.spoken('shell', 'de-sw600dp'), { here: 'device, de' });

  const alone = app({ wide: { here: 'On this phone' }, iphone: { 'On this phone': said(() => 'phone') } });
  assert.deepEqual(alone.run(), ['words.mjs: shell says here in a wide window alone']);
});

test('whatever would leave a language empty, wrong or naming an iPhone is told, and nothing is written', () => {
  const it = app({
    gym: { coach: 'Coach' },
    shell: { coach: 'Coach', phone: 'On this phone', sets: 'Log %1$s sets', saved: 'Saved', way: 'Go' },
    iphone: {
      Coach: said(() => 'Coach'),
      'On this phone': said((language) => (language === 'de' ? 'Auf diesem iPhone' : 'phone')),
      'Log %lld sets': said((language) => (language === 'de' ? 'Sätze eintragen' : 'Log %lld sets')),
      Safe: said(() => 'safe'),
      Go: { localizations: {} },
    },
    differing: [
      { android: 'Saved', iphone: 'Safe', words: { de: 'gespeichert' } },
      { android: 'Gone', iphone: 'Lost', why: 'Nobody says it' },
    ],
  });

  const missing = (sentence, languages) =>
    languages.map((language) => `words.mjs: "${sentence}" is not said in ${language}`);
  assert.deepEqual(it.run().toSorted(), [
    'words.mjs: "Log %1$s sets" has other parts to fill in in de: Sätze eintragen',
    'words.mjs: "On this phone" names an iPhone in de: Auf diesem iPhone',
    ...missing('Go', LANGUAGES),
    ...missing('Saved', LANGUAGES.filter((language) => language !== 'de')),
    'words.mjs: gym and shell both have a sentence named coach',
    'words.mjs: words.json: "Saved" gives no reason',
    'words.mjs: words.json: nothing in the app says "Gone"',
    'words.mjs: words.json: the iPhone\'s catalog no longer has "Lost"',
  ].toSorted());
  assert.throws(() => it.spoken('gym', 'de'), { code: 'ENOENT' });
});

test('a file that somebody has written by hand is told, and so is a sentence the iPhone does not say or a straight apostrophe', () => {
  const it = app({ shell: { you: 'You' }, iphone: { You: said((language) => language) } });
  assert.deepEqual(it.run('--check').length, LANGUAGES.length);

  const strange = app({
    shell: { page: 'Page %1$d', you: 'Yourself' },
    iphone: { 'Page %lld': said(() => 'Page %lld'), You: said((language) => language) },
  });
  assert.deepEqual(strange.run(), [
    'words.mjs: "Page %1$d" is not what the iPhone says, and words.json does not say why',
    'words.mjs: "Yourself" is not what the iPhone says, and words.json does not say why',
  ]);

  const straight = app({ shell: { undone: "You can't" }, iphone: { "You can't": said((language) => language) } });
  assert.match(straight.run()[0], /has a straight apostrophe: <string name="undone">You can't<\/string>/);
});
