import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { AVAILABLE_LOCALES, SOURCE_LOCALE } from '../../../src/platform/i18n/index.js';
import { parseMessage } from '../../../src/platform/i18n/message.js';
import { bareCounts, catalogViolations, translationViolations, translatorViolations } from './copyAudit.mjs';

const OWNERS = [
  { namespace: 'shell', root: 'src/shell' },
  { namespace: 'ds', root: 'src/design-system' },
  { namespace: 'roadmap', root: 'src/products/roadmap' },
  { namespace: 'journal', root: 'src/products/journal' },
  { namespace: 'gym', root: 'src/products/gym' },
];

for (const owner of OWNERS) {
  test(`${owner.root}: every t() call asks for a literal ${owner.namespace}.* key its catalog holds, with the arguments its message shows, in every locale, every translation keeps what its English promises, and every message is asked for where it loads and parses`, () => {
    assert.deepEqual(catalogViolations(owner), []);
  });
  test(`${owner.root}: each tier's translator shows every English key of the tiers it reads and loads all of them in every other locale`, async () => {
    assert.deepEqual(await translatorViolations(owner), []);
  });
}

test('the catalog audit sees every rule fire on its fixture, read in its two locales and four tiers', () => {
  assert.deepEqual(catalogViolations({ namespace: 'fixture', root: 'test/fixtures/i18n', locales: ['en', 'de'] }), [
    'test/fixtures/i18n/i18n/entry holds en.json, index.js, not de.json, en.json, index.js',
    'Fixture.badShape is not fixture.dotted.camelCase',
    'en fixture.broken: message "{count, plural, one {a step}}" expects an other option in the plural at 29',
    'de fixture.greeting shows {nom} where en shows {name}',
    'fixture.headline is in both test/fixtures/i18n/i18n/entry/en.json and test/fixtures/i18n/i18n/en.json',
    "test/fixtures/i18n/Dynamic.js reads its owner's catalog other than as one static, relative import { t } from '…/i18n/index.js'",
    "test/fixtures/i18n/Relay.js reads its owner's catalog other than as one static, relative import { t } from '…/i18n/index.js'",
    "test/fixtures/i18n/RootAbsolute.jsx reads its owner's catalog other than as one static, relative import { t } from '…/i18n/index.js'",
    "test/fixtures/i18n/SecondBinding.jsx reads its owner's catalog other than as one static, relative import { t } from '…/i18n/index.js'",
    "test/fixtures/i18n/TwoImports.jsx reads its owner's catalog other than as one static, relative import { t } from '…/i18n/index.js'",
    "test/fixtures/i18n/TwoImports.jsx reads its owner's catalog more than once; import t once, from one index",
    "test/fixtures/i18n/Uses.jsx passes t around or binds another t; call it only as t('a.literal.key', { args })",
    'test/fixtures/i18n/Uses.jsx calls t with a key that is not one string literal, so the catalog test cannot see it',
    'test/fixtures/i18n/Uses.jsx:6 passes fixture.greeting extra, which its message never shows',
    'test/fixtures/i18n/Uses.jsx:7 leaves fixture.steps without count',
    'test/fixtures/i18n/Uses.jsx:8 asks for fixture.absent, which test/fixtures/i18n/i18n/en.json does not hold',
    'fixture.headline is in test/fixtures/i18n/i18n/entry/en.json but nothing asks for it',
    'fixture.roomOnly is in test/fixtures/i18n/i18n/entry/en.json, but the latest catalog every file that asks for it reads is test/fixtures/i18n/i18n/en.json',
    'fixture.bothFronts is in test/fixtures/i18n/i18n/app/en.json, but the latest catalog every file that asks for it reads is test/fixtures/i18n/i18n/entry/en.json',
    'fixture.landingRoomOnly is in test/fixtures/i18n/i18n/landing/en.json, but the latest catalog every file that asks for it reads is test/fixtures/i18n/i18n/en.json',
    'fixture.greeting is in test/fixtures/i18n/i18n/en.json, but the latest catalog every file that asks for it reads is test/fixtures/i18n/i18n/entry/en.json',
    'fixture.steps is in test/fixtures/i18n/i18n/en.json, but the latest catalog every file that asks for it reads is test/fixtures/i18n/i18n/entry/en.json',
    'fixture.unused is in test/fixtures/i18n/i18n/en.json but nothing asks for it',
  ]);
});

test('the translator check sees a tier index that forgets a tier it reads, and a locale with no catalog', async () => {
  assert.deepEqual(await translatorViolations({ root: 'test/fixtures/i18n-tiers', locales: ['en', 'de', 'fr'] }), [
    'test/fixtures/i18n-tiers/i18n/entry/index.js cannot load fr: ERR_MODULE_NOT_FOUND',
    'test/fixtures/i18n-tiers/i18n/landing/index.js gives de no tiers.front',
    'test/fixtures/i18n-tiers/i18n/landing/index.js cannot load fr: ERR_MODULE_NOT_FOUND',
    'test/fixtures/i18n-tiers/i18n/landing/index.js cannot show tiers.front: i18n: "tiers.front" cannot be shown: the en catalog has no "tiers.front"',
    'test/fixtures/i18n-tiers/i18n/index.js cannot load fr: ERR_MODULE_NOT_FOUND',
  ]);
});

test('a translation keeps its English arguments, select options and numbers, and counts in every category its language picks', () => {
  const english = {
    steps: '{count, plural, one {# step} other {# steps}}',
    day: '{kind, select, rest {Rest day} other {Day}}',
    hello: 'Hello, {name}',
    sets: '{count, plural, =0 {No sets} one {One set} other {# sets}}',
  };
  const cases = [
    ['ru', english.steps, '{count, plural, one {# шаг} other {# шагов}}'],
    ['ru', english.steps, '{count, plural, one {# шаг} few {# шага} many {# шагов} other {# шага}}'],
    ['id', english.steps, '{count, plural, one {# langkah} other {# langkah}}'],
    ['fr', english.sets, '{count, plural, =0 {Aucune série} one {Une série} many {# de séries} other {# séries}}'],
    ['de', english.sets, '{count, plural, =0 {Keine Sätze} one {Ein Satz} other {# Sätze}}'],
    ['de', english.steps, '{count, plural, =1 {ein Schritt} other {# Schritte}}'],
    ['bn', english.day, '{kind, select, other {দিন}}'],
    ['pt-BR', english.hello, 'Olá, {nome}'],
    ['es', english.day, '{kind, select, rest {Día de descanso} other {Día}}'],
    ['ru', english.steps, '{count} шагов'],
    ['id', english.steps, '{count} langkah'],
  ];
  assert.deepEqual(cases.map(([locale, source, translated]) => [locale, translationViolations(source, translated, locale)]), [
    ['ru', ['counts {count} with no few option, which ru picks', 'counts {count} with no many option, which ru picks']],
    ['ru', []],
    ['id', ['counts {count} with a one option, which id never picks']],
    ['fr', ['drops the number from its one option, which fr picks for more than one count']],
    ['de', []],
    ['de', []],
    ['bn', ['selects {kind} on other where en selects on other, rest']],
    ['pt-BR', ['shows {nome} where en shows {name}']],
    ['es', []],
    ['ru', ['shows {count} with no plural, where en counts it']],
    ['id', []],
  ]);
});

// What an English message shows beside a word outside a plural without counting that word: a place, a unit symbol, a
// fraction whose word agrees with its total or has none, a list of names, another owner's counted words, or a figure.
const FIGURES = {
  'shell.syncDecisions.addLead': 'another owner\'s counted words',
  'shell.allowance.leftOf': 'sums of money',
  'roadmap.coach.change.deletedSteps': 'a list of step names',
  'roadmap.coach.change.merged': 'a list of step names',
  'roadmap.coach.change.mergedSubtitle': 'a list of step names',
  'roadmap.coach.change.followerFollows': 'a list of step names',
  'roadmap.coach.change.wouldRead': 'a fraction with no word',
  'roadmap.progress.label': 'a fraction whose word agrees with its total',
  'roadmap.switcher.progress': 'a fraction with no word',
  'roadmap.tree.line.count': 'a fraction with no word',
  'roadmap.tree.line.countHome': 'a fraction with no word',
  'roadmap.tree.line.countLed': 'a fraction with no word',
  'roadmap.tree.state.done': 'a fraction with no word',
  'roadmap.tree.state.doneHome': 'a fraction with no word',
  'roadmap.tree.state.loop': 'a fraction with no word',
  'roadmap.resume.summaryTended': 'a relative time',
  'roadmap.scene.progress': 'a fraction with no word',
  'roadmap.step.requiresDone': 'a fraction with no word',
  'roadmap.step.subtaskTally': 'a fraction with no word',
  'roadmap.export.partial': 'a fraction whose word agrees with its total',
  'journal.canvas.recoveredDraft': 'a draft\'s number',
  'journal.canvas.recoveredDraftLabel': 'a draft\'s number',
  'journal.zoom.weekCount': 'a fraction whose word agrees with its total',
  'gym.record.forReps': 'a figure after a unit',
  'gym.progress.mostReps': 'a figure after its label',
  'gym.routines.panePlaceTrained': 'a place',
  'gym.routines.panePlaceNeverLogged': 'a place',
  'gym.backfill.minutesChip': 'a unit symbol',
  'gym.backfill.hoursChip': 'a unit symbol',
  'gym.backfill.hoursMinutesChip': 'a unit symbol',
  'gym.correction.setOf': 'a place',
  'gym.notes.place': 'a place',
  'gym.workout.position': 'a place',
  'gym.workout.setOf': 'a place',
  'gym.logbook.found': 'a fraction with no word',
  'gym.log.durationHours': 'unit symbols',
  'gym.fix.noteBytes': 'a fraction whose word agrees with its total',
  'gym.fix.loadFloor': 'weights',
  'gym.routines.entryPlace': 'a place',
  'gym.routines.entryPlaceNamed': 'a place',
  'gym.routines.conflictRest': 'a unit symbol',
  'gym.notes.titleCount': 'a fraction whose word agrees with its total',
  'gym.notes.byteCount': 'a fraction whose word agrees with its total',
};

test('every English count beside a word is a plural, so each language can agree the word with it, but the figures listed', () => {
  const english = Object.assign({}, ...OWNERS.flatMap(({ root }) => fs.readdirSync(root, { recursive: true })
    .filter((file) => /(^|\/)i18n(\/[a-z]+)?\/en\.json$/.test(file))
    .map((file) => JSON.parse(fs.readFileSync(path.join(root, file), 'utf8')))));
  assert.deepEqual(Object.keys(english).filter((key) => bareCounts(english[key]).length > 0).sort(), Object.keys(FIGURES).sort());
  assert.deepEqual([bareCounts('{count} sets'), bareCounts('Show {shown} more'), bareCounts('{count, plural, one {# set} other {# sets}}'), bareCounts('Set {position} of 5')],
    [['count'], ['shown'], [], []]);
});

test('no settings message sets a period straight after a short date in a language whose short dates end in one in any region, which would read as two', () => {
  // The arguments the settings page fills with a short day and month (`shortDayMonth`, shell/settings/format.js).
  const shortDates = ['date', 'since', 'created'];
  const periodsAfterDate = (nodes) => nodes.flatMap((node, index) => {
    if (typeof node === 'string') return [];
    if (node.options) return Object.values(node.options).flatMap(periodsAfterDate);
    const next = nodes[index + 1];
    return shortDates.includes(node.name) && typeof next === 'string' && next.startsWith('.') ? [node.name] : [];
  });
  // The page spells a date in the browser's region of the app language (`FORMAT_LOCALE`), so every region `Intl` knows is read.
  const letters = [...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'];
  const regions = letters.flatMap((first) => letters.map((second) => `${first}${second}`));
  const endsInPeriod = AVAILABLE_LOCALES.filter((locale) => regions.some((region) => {
    const tag = `${locale.split('-')[0]}-${region}`;
    const format = new Intl.DateTimeFormat(tag, { day: 'numeric', month: 'short' });
    return format.resolvedOptions().locale === tag
      && Array.from({ length: 12 }, (_, month) => format.format(Date.UTC(2026, month, 14, 12))).some((date) => date.endsWith('.'));
  }));
  const doubled = endsInPeriod.flatMap((locale) => Object.entries(JSON.parse(fs.readFileSync(`src/shell/i18n/settings/${locale}.json`, 'utf8')))
    .filter(([, message]) => periodsAfterDate(parseMessage(message)).length > 0)
    .map(([key]) => `${locale} ${key}`));
  assert.deepEqual({ endsInPeriod, doubled }, { endsInPeriod: ['de', 'es', 'fr', 'pt-BR', 'ru'], doubled: [] });
  assert.deepEqual(['Bis {date}. Danach neu.', 'Bis {date} · Danach neu.', 'Seit {since}, bis {date}', '{count, plural, one {# Tag bis {date}.} other {# Tage bis {date}}}', 'Am {date}.{store}']
    .map((message) => periodsAfterDate(parseMessage(message))), [['date'], [], [], ['date'], ['date']]);
});

// A message written back in the ICU subset, so a translation can be made from the English it parses into.
function written(nodes, inPlural = false) {
  return nodes.map((node) => {
    if (typeof node === 'string') return node.replace(/'/g, "''").replace(/[{}]/g, "'$&'").replace(/#/g, inPlural ? "'#'" : '#');
    if (node.type === 'count') return '#';
    if (node.type === 'argument') return `{${node.name}}`;
    const options = Object.entries(node.options).map(([key, option]) => `${key} {${written(option, node.type === 'plural')}}`);
    return `{${node.name}, ${node.type}, ${options.join(' ')}}`;
  }).join('');
}

// The shape a complete translation into `locale` takes: every plural carries English's exact options and each category
// the language picks, each spelled as English's other.
function translatedShape(nodes, locale) {
  const categories = new Intl.PluralRules(locale).resolvedOptions().pluralCategories;
  return nodes.map((node) => {
    if (typeof node === 'string' || !node.options) return node;
    const spelled = (key) => (node.type === 'select' || key.startsWith('=') ? node.options[key] : node.options.other);
    const keys = node.type === 'plural' ? [...Object.keys(node.options).filter((key) => key.startsWith('=')), ...categories] : Object.keys(node.options);
    return { ...node, options: Object.fromEntries(keys.map((key) => [key, translatedShape(spelled(key), locale)])) };
  });
}

test('every English message can be translated into each locale\'s plural categories, and the audit takes that translation whole', () => {
  const english = Object.assign({}, ...OWNERS.flatMap(({ root }) => fs.readdirSync(root, { recursive: true })
    .filter((file) => /(^|\/)i18n(\/[a-z]+)?\/en\.json$/.test(file))
    .map((file) => JSON.parse(fs.readFileSync(path.join(root, file), 'utf8')))));
  const unfaithful = Object.entries(english).filter(([, message]) => JSON.stringify(parseMessage(written(parseMessage(message)))) !== JSON.stringify(parseMessage(message)));
  const violations = AVAILABLE_LOCALES.filter((locale) => locale !== SOURCE_LOCALE).flatMap((locale) => Object.entries(english)
    .flatMap(([key, message]) => translationViolations(message, written(translatedShape(parseMessage(message), locale)), locale)
      .map((violation) => `${locale} ${key} ${violation}`)));
  assert.ok(Object.keys(english).length > 1500, `read ${Object.keys(english).length} English messages`);
  assert.deepEqual([unfaithful.map(([key]) => key), violations], [[], []]);
});
