import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import { inDisplayUnit, KG, LB, spellWeightsIn, UNITS, weightUnit } from '../../../src/products/gym/units.js';

const GYM = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../../src/products/gym');
const read = (file) => fs.readFileSync(path.join(GYM, file), 'utf8');

function sourceFiles(dir) {
  const files = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) files.push(...sourceFiles(full));
    else if (['.js', '.jsx'].includes(path.extname(entry.name))) files.push(full);
  }
  return files;
}

// The spelling is module-level state: every test must leave it reading kilograms.
function reading(t, units) {
  spellWeightsIn(units);
  t.after(() => spellWeightsIn(KG));
}

test('the two units are the two the wire spells, and kilograms is where an unread account stands', () => {
  assert.deepEqual(UNITS, ['kg', 'lb']);
  assert.equal(KG, 'kg');
  assert.equal(LB, 'lb');
  assert.equal(weightUnit(), KG);
  assert.equal(inDisplayUnit(102.5), 102.5);
});

test('kilograms are handed back untouched — the display transform is the identity on the stored unit', (t) => {
  reading(t, KG);
  assert.equal(inDisplayUnit(102.5), 102.5);
  assert.equal(inDisplayUnit(0), 0);
  assert.equal(inDisplayUnit(-20), -20);
  assert.equal(inDisplayUnit(1.25), 1.25);
  assert.equal(inDisplayUnit(0.01), 0.01);
});

test('pounds are a reading of the kilogram, landing on a tenth', (t) => {
  reading(t, LB);
  assert.equal(weightUnit(), LB);
  assert.equal(inDisplayUnit(100), 220.5);
  assert.equal(inDisplayUnit(102.5), 226);
  assert.equal(inDisplayUnit(20), 44.1);
  assert.equal(inDisplayUnit(2.5), 5.5);
  assert.equal(inDisplayUnit(1.25), 2.8);
  assert.equal(inDisplayUnit(0), 0);
});

test('a band-assisted load reads as the mirror of its own magnitude', (t) => {
  reading(t, LB);
  for (const kg of [20, 102.5, 2.5, 0.05, 47.5]) {
    assert.equal(inDisplayUnit(-kg), -inDisplayUnit(kg), `${kg} kg`);
  }
});

test('a unit this build has never heard of reads as kilograms rather than throwing', (t) => {
  reading(t, 'stone');
  assert.equal(weightUnit(), KG);
  assert.equal(inDisplayUnit(102.5), 102.5);
});

test('the pound is defined in exactly one file in this product', () => {
  const carriers = sourceFiles(GYM)
    .filter((file) => /0\.45359237|2\.204\d*|2\.2046/.test(fs.readFileSync(file, 'utf8')))
    .map((file) => path.relative(GYM, file));
  assert.deepEqual(carriers, ['domain/units.js']);
});

test('only the spelling and the weigh-in call the conversion, and training actions and drafts never import it', () => {
  const callers = sourceFiles(GYM)
    .filter((file) => /\binDisplayUnit\b/.test(fs.readFileSync(file, 'utf8')))
    .map((file) => path.relative(GYM, file))
    .sort();
  assert.deepEqual(callers, ['bodyweight/bodyweight.js', 'log.js', 'progress/progress.js', 'units.js']);

  const writers = ['domain/trainingActions.js', 'backfill/draft.js', 'fix.js', 'routines.js', 'logger/entry.js', 'mint.js'];
  const reaching = writers.filter((file) => /from '\.\.?\/?[a-z/]*units\.js'/.test(read(file)));
  assert.deepEqual(reaching, []);

  // The one field typed in the display unit: a weigh-in comes back to kilograms before the write.
  const back = sourceFiles(GYM)
    .filter((file) => /\bfromDisplayUnit\b/.test(fs.readFileSync(file, 'utf8')))
    .map((file) => path.relative(GYM, file))
    .sort();
  assert.deepEqual(back, ['gymRuntime.js', 'units.js']);
});

test('every field a lifter types into spells the kilogram, not the reading', () => {
  const fields = ['backfill/draft.js', 'logger/entry.js'];
  const wrong = fields.filter((file) => !/\bfmtKg\b/.test(read(file)) || /\bfmt\(/.test(read(file)));
  assert.deepEqual(wrong, []);
  assert.equal(/\bfmt\(|inDisplayUnit|fromDisplayUnit/.test(read('correction/correction.js')), false);
  assert.equal(/\bfmt\(/.test(read('backfill/Backfill.jsx')), false, 'the past workout draws its numbers through draft.js');
  // The target sheet's field is text the lifter types over: it is spelled by decimalField, every digit with the
  // formatting locale's separator, and by nothing else, so no transform can reach it on the way in or out.
  assert.equal(/\bfmt\(|inDisplayUnit|fromDisplayUnit/.test(read('routines.js')), false);
  assert.equal(read('routines.js').includes("weight: set.weightKg == null ? '' : decimalField(set.weightKg),"), true);
  assert.equal(/\bfmt\(/.test(read('Routines.jsx')), false);
});

test('every kilogram field on a screen carries the word kg', () => {
  // The past workout names it once, in the column head over every row, and in each cell's name.
  const catalog = { ...JSON.parse(read('i18n/entry/en.json')), ...JSON.parse(read('i18n/landing/en.json')), ...JSON.parse(read('i18n/en.json')) };
  assert.equal(read('backfill/Backfill.jsx').includes(`t('gym.backfill.columns', { times: <span className="gym-past-times">×</span> })`), true);
  assert.equal(catalog['gym.backfill.columns'], 'kg {times} reps');
  assert.equal(read('backfill/Backfill.jsx').includes("{ field: 'load', key: 'weightKg', label: (name, position, basis) => t('gym.backfill.loadCell', { name, position, basis }) },"), true);
  assert.equal(catalog['gym.backfill.loadCell'], '{name}, set {position}, load in {basis}');
  assert.equal(read('backfill/Backfill.jsx').includes('basis={loadBasisLabel(movementOf(log.catalog, movement.exerciseId), 0, KG)}'), true);
  // A typed load names its basis in kilograms: kg each, kg, kg added or kg total.
  assert.equal(read('FixSheet.jsx').includes('const basis = loadBasisLabel(exercise, 0, KG);'), true);
  assert.equal(read('FixSheet.jsx').includes("aria-label={t('gym.fix.loadIn', { basis })}"), true);
  assert.equal(catalog['gym.fix.loadIn'], 'Load in {basis}');
  assert.equal(read('correction/WorkoutEditor.jsx').includes("t('gym.correction.loadField', { name: String(names.get(exerciseId)), position: index + 1, basis: loadBasisLabel(movementOf(catalog, exerciseId), 0, KG) })"), true);
  assert.equal(catalog['gym.correction.loadField'], '{name} set {position} load in {basis}');
  // The unit rides in the field beside the sign control, and neither is part of the field's name.
  assert.equal(read('planning/TargetEditor.jsx').includes("label={t('gym.planning.weightKg')}"), true);
  assert.equal(catalog['gym.planning.weightKg'], 'Weight · kg');
  assert.equal(read('logger/entry.js').includes("WEIGHT_UNIT = t('gym.logger.weightUnit')"), true);
  assert.equal(catalog['gym.logger.weightUnit'], 'kg');
});

test('the two sheets that stand over a converted reading say what the other numeral is', () => {
  for (const file of ['FixSheet.jsx', 'planning/TargetEditor.jsx']) {
    assert.equal(read(file).includes('alsoReadsLabel('), true, file);
  }
  assert.equal(read('backfill/Backfill.jsx').includes('alsoReadsLabel'), false);
});

test('the shared workout’s page spells kilograms itself, in the render that prints the numbers', () => {
  const source = read('share/SharedSession.jsx');
  const set = source.indexOf('spellWeightsIn(KG);');
  assert.equal(set > 0, true);
  assert.equal(set < source.indexOf('view.phase'), true);
  assert.equal(source.includes('useEffect'), false);
  assert.equal((source.match(/spellWeightsIn\(/g) ?? []).length, 1);
});

test('the transform says out loud that the store holds kilograms and only kilograms', () => {
  const source = read('units.js');
  assert.equal(source.includes('The store holds kilograms and only kilograms'), true);
  assert.equal(source.includes('the one field typed in the display unit is a weigh-in'), true);
});

test('every field a lifter types a number into reads 72,5 and 72.5 as 72.5, a signed +2,5 where a load can carry a sign, and refuses what is not one number', async () => {
  const { typedNumber } = await import('../../../src/products/gym/workout/workout.js');
  const { readSetFields } = await import('../../../src/products/gym/correction/correction.js');
  const { refusalOf } = await import('../../../src/products/gym/routines.js');
  const { parseEntry } = await import('../../../src/products/gym/logger/entry.js');
  const { typedValue } = await import('../../../src/products/gym/backfill/draft.js');
  const { weighInKilograms } = await import('../../../src/products/gym/gymRuntime.js');
  const fields = {
    rack: (text) => typedNumber(text),
    correction: (text) => readSetFields({ weightKg: text, reps: '5', note: '' }).value?.weightKg ?? null,
    target: (text) => (refusalOf('weight', text) === null ? 'kept' : 'refused'),
    logger: (text) => parseEntry({ text }, 'weight', 0).value,
    pastWorkout: (text) => typedValue(text, 'load') ?? null,
    weighIn: (text) => weighInKilograms(text, KG).weightKg ?? null,
  };
  const read = (texts) => Object.fromEntries(Object.entries(fields).map(([field, of]) => [field, texts.map(of)]));
  assert.deepEqual(read(['72,5', '72.5', ' 72,5 ', '72']), {
    rack: [72.5, 72.5, 72.5, 72], correction: [72.5, 72.5, 72.5, 72], target: ['kept', 'kept', 'kept', 'kept'],
    logger: [72.5, 72.5, 72.5, 72], pastWorkout: [72.5, 72.5, 72.5, 72], weighIn: [72.5, 72.5, 72.5, 72],
  });
  assert.deepEqual(read(['+2,5', '+10', '1e2']), {
    rack: [2.5, 10, 100], correction: [2.5, 10, 100], target: ['kept', 'kept', 'kept'],
    logger: [2.5, 10, 100], pastWorkout: [null, null, null], weighIn: [null, null, null],
  }, 'an added load reads as the log prints it, `+2,5`; a past workout and a weigh-in take no sign or exponent');
  assert.deepEqual(read(['7,2,5', '72,5.0', 'abc']), {
    rack: [null, null, null], correction: [null, null, null], target: ['refused', 'refused', 'refused'],
    logger: [null, null, null], pastWorkout: [null, null, null], weighIn: [null, null, null],
  });
});

test('a field opens on its number in the formatting locale\'s decimals, every digit kept, and reads it back exactly', async () => {
  const { setFields, readSetFields } = await import('../../../src/products/gym/correction/correction.js');
  const { decimalField, decimalText, parseDecimal } = await import('../../../src/platform/i18n/index.js');
  assert.deepEqual(setFields({ weightKg: 47.502, reps: 4 }), { weightKg: '47.502', reps: '4', note: '' });
  assert.equal(readSetFields(setFields({ weightKg: 47.502, reps: 4 })).value.weightKg, 47.502);
  const german = 'de-AT-u-nu-latn';
  assert.deepEqual([decimalField(72.5, german), decimalField(47.502, german), decimalField(-20, german), decimalText(72.5, 2, german)],
    ['72,5', '47,502', '-20', '72,5']);
  assert.deepEqual([decimalField(72.5, german), decimalField(47.502, german)].map(parseDecimal), [72.5, 47.502]);
});

// The domain kit's readouts are English with point decimals, pinned by the shared vectors. A screen spells weights, units,
// days, durations and placeholders itself (log.js, the gym catalogs), so only the domain reads them; ProposalDiff's lines,
// which the Coach card draws, are the one place a screen still shows them.
test('no gym screen shows the domain kit\'s English readouts but the Coach card\'s ProposalDiff', () => {
  const screens = sourceFiles(GYM).filter((file) => !path.relative(GYM, file).startsWith(`domain${path.sep}`));
  const readers = (pattern) => screens.filter((file) => pattern.test(fs.readFileSync(file, 'utf8'))).map((file) => path.relative(GYM, file)).sort();
  assert.deepEqual([readers(/(^|[^A-Za-z])Readout\./), readers(/WeightLadder\.labels/), readers(/\bProposalDiff\b/)],
    [[], [], ['coach/CoachProposal.jsx', 'coach/conversations.js']]);
});
