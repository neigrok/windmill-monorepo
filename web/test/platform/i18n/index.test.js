import test from 'node:test';
import assert from 'node:assert/strict';
import { runInNewContext } from 'node:vm';
import { fileURLToPath } from 'node:url';
import { build } from 'esbuild';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import {
  APP_LOCALE, AVAILABLE_LOCALES, FORMAT_LOCALE, capitalized, createTranslator, dateParts, decimalField, decimalText, formattingLocale,
  loadTranslation, parseDecimal, resolveLocale,
} from '../../../src/platform/i18n/index.js';

const failureOf = (call) => { try { call(); return null; } catch (error) { return error.message; } };

async function productionBundle() {
  const { outputFiles } = await build({
    entryPoints: [fileURLToPath(new URL('../../../src/platform/i18n/index.js', import.meta.url))],
    bundle: true, write: false, format: 'iife', globalName: 'i18n', logLevel: 'silent',
    define: { 'import.meta.env': JSON.stringify({ PROD: true, VITE_SENTRY_DSN: 'https://abc@errors.example/42' }), 'process.env.NODE_ENV': '"production"' },
  });
  return outputFiles[0].text;
}

test('the app speaks the first of the browser languages it ships, matched by language alone, else English', () => {
  assert.deepEqual(AVAILABLE_LOCALES, ['en', 'de', 'es', 'fr', 'pt-BR', 'ru', 'bn', 'id']);
  const requests = [
    ['de-AT'], ['pt-PT'], ['pt-BR'], ['id'], ['in'], ['in-ID'], ['ja'], [], ['ja', 'ru-RU'], ['en-US', 'de'], ['es-419'],
    ['fr-CA'], ['bn-IN'], ['zh-Hans-CN', 'bn'], ['DE_de'], [42, 'de'], [null],
  ];
  assert.deepEqual(requests.map((requested) => resolveLocale(requested)), [
    'de', 'pt-BR', 'pt-BR', 'id', 'id', 'id', 'en', 'en', 'ru', 'en', 'es', 'fr', 'bn', 'bn', 'de', 'de', 'en',
  ]);
});

test('formatting keeps the region the person named for the app language, else the language, always in Latin digits', () => {
  const cases = [
    [['de-AT', 'de'], 'de'], [['en-GB'], 'en'], [['ja-JP', 'en-US'], 'en'], [['bn-BD'], 'bn'], [['pt-PT'], 'pt-BR'],
    [['de-DE-u-nu-arab'], 'de'], [[], 'ru'], [['in-ID'], 'id'], [['ar-EG', 'en'], 'en'], [['ar-EG'], 'en'],
  ];
  assert.deepEqual(cases.map(([requested, app]) => formattingLocale(requested, app)), [
    'de-AT-u-nu-latn', 'en-GB-u-nu-latn', 'en-US-u-nu-latn', 'bn-BD-u-nu-latn', 'pt-PT-u-nu-latn',
    'de-DE-u-nu-latn', 'ru-u-nu-latn', 'id-ID-u-nu-latn', 'en-u-nu-latn', 'en-u-nu-latn',
  ]);
  const spelled = (locale) => new Intl.NumberFormat(locale, { maximumFractionDigits: 1 }).format(1234.5);
  assert.deepEqual(['bn', formattingLocale(['bn-BD'], 'bn'), formattingLocale(['de'], 'de')].map(spelled), ['১,২৩৪.৫', '1,234.5', '1.234,5']);
});

test('without a document the app speaks the first available locale, whatever the machine\'s LANG says, and a page reads its browser\'s languages', async () => {
  assert.deepEqual([APP_LOCALE, FORMAT_LOCALE], ['en', 'en-u-nu-latn']);
  const bundle = await productionBundle();
  const localesReadIn = (globals) => {
    const read = [];
    const navigator = { get languages() { read.push('languages'); return ['de-AT', 'en']; } };
    const { APP_LOCALE: app, FORMAT_LOCALE: format } = runInNewContext(`${bundle}\ni18n`, { Intl, navigator, ...globals });
    return { app, format, read };
  };
  assert.deepEqual([localesReadIn({}), localesReadIn({ document: {} })], [
    { app: 'en', format: 'en-u-nu-latn', read: [] },
    { app: 'de', format: 'de-AT-u-nu-latn', read: ['languages'] },
  ]);
});

test('t reads the app language\'s message with that language\'s plural rules, and English is the source every tier holds', () => {
  const steps = { 'x.steps': '{count, plural, one {# step} other {# steps}}', 'x.hi': 'Hi, {name}' };
  const english = createTranslator(steps);
  const russian = createTranslator(steps, { locale: 'ru', messages: { 'x.steps': '{count, plural, one {# шаг} few {# шага} many {# шагов} other {# шага}}', 'x.hi': 'Привет, {name}' } });
  assert.deepEqual(
    [english('x.hi', { name: 'Ada' }), english('x.steps', { count: 3 }), russian('x.hi', { name: 'Ada' }), ...[1, 3, 5, 21, 1.5].map((count) => russian('x.steps', { count }))],
    ['Hi, Ada', '3 steps', 'Привет, Ada', '1 шаг', '3 шага', '5 шагов', '21 шаг', '1.5 шага'],
  );
});

test('an element argument makes t return one fragment that renders in place', () => {
  const t = createTranslator({ 'x.trained': 'Last trained {when} · {count, plural, one {# set} other {# sets}}' });
  const line = createElement('p', null, t('x.trained', { when: createElement('strong', null, 'Monday'), count: 3 }));
  assert.equal(renderToStaticMarkup(line), '<p>Last trained <strong>Monday</strong> · 3 sets</p>');
});

test('outside production a message the app language cannot show throws, naming the key and the locale that lacks it', () => {
  const t = createTranslator({ 'x.hi': 'Hi, {name}', 'x.bye': 'Bye' }, { locale: 'de', messages: { 'x.hi': 'Hallo, {name}' } });
  assert.deepEqual([() => t('x.nope'), () => t('x.hi'), () => t('x.bye')].map(failureOf), [
    'i18n: "x.nope" cannot be shown: the de catalog has no "x.nope"',
    'i18n: "x.hi" cannot be shown: message needs the argument "name"',
    'i18n: "x.bye" cannot be shown: the de catalog has no "x.bye"',
  ]);
});

test('in production t shows English for a message the app language lacks or cannot parse, shows the rest as well as it can, never a key, and tells onMissing what broke', () => {
  const reported = [];
  const english = {
    'x.hi': 'Hi, {name}', 'x.bye': 'Bye', 'x.broken': 'Broken', 'x.sets': '{n, plural, one {# set} other {# sets}}', 'x.gone': '{n, plural, one {x}}',
  };
  const t = createTranslator(english, { locale: 'de', messages: { 'x.hi': 'Hallo, {name}', 'x.broken': '{n, plural, one {x}}', 'x.sets': '{n, plural, one {# Satz} other {# Sätze}}', 'x.gone': '{n, plural, one {x}}' } },
    { strict: false, onMissing: (key, reason) => reported.push(`${key} ${reason}`) });
  const shown = [t('x.bye'), t('x.hi'), t('x.hi', { name: null }), t('x.broken'), t('x.sets', { n: '3' }), t('x.sets', { n: 1 }), t('x.nope'), t('x.gone', { n: 1 })];
  assert.deepEqual(shown, ['Bye', 'Hallo, ', 'Hallo, ', 'Broken', '3 Sätze', '1 Satz', '', '']);
  assert.deepEqual(reported, ['x.bye key', 'x.hi argument', 'x.broken syntax', 'x.sets count', 'x.nope key', 'x.nope key', 'x.gone syntax', 'x.gone syntax']);
});

test('a tier loads the app language\'s catalogs it names, and nothing in English', async () => {
  const asked = [];
  const load = async (locale) => { asked.push(locale); return [{ default: { 'x.a': `a ${locale}` } }, { default: { 'x.b': `b ${locale}` } }]; };
  assert.deepEqual([await loadTranslation(load, { locale: 'en' }), await loadTranslation(load, { locale: 'pt-BR' })],
    [null, { locale: 'pt-BR', messages: { 'x.a': 'a pt-BR', 'x.b': 'b pt-BR' } }]);
  assert.deepEqual(asked, ['pt-BR']);
  const missing = async () => { throw new Error('Unknown variable dynamic import: ./ru.json'); };
  assert.equal(await loadTranslation(missing, { locale: 'ru' }).catch((error) => error.message), 'i18n: the ru catalogs cannot load: Unknown variable dynamic import: ./ru.json');
});

test('the production build reports a missing message to Sentry under i18n-missing-message, tagged with the key, what broke and the app language', async () => {
  const sent = [];
  const { createTranslator: productionTranslator } = runInNewContext(`${await productionBundle()}\ni18n`, {
    window: { location: { hostname: 'windmill.works', hash: '#/gym/log', pathname: '/app' }, addEventListener() {} },
    navigator: { languages: ['ru-RU', 'de'] },
    crypto: { randomUUID: () => '00000000-0000-0000-0000-000000000001' },
    fetch: (url, request) => { sent.push({ url, body: request.body }); return Promise.resolve(); },
  });
  const t = productionTranslator({ 'gym.title': 'Gym', 'gym.log': 'Log' }, { locale: 'ru', messages: { 'gym.title': 'Зал' } });
  assert.deepEqual([t('gym.title'), t('gym.log'), t('gym.log'), t('gym.nope')], ['Зал', 'Log', 'Log', '']);
  const events = sent.map(({ body }) => JSON.parse(body.split('\n')[2]));
  assert.deepEqual(events.map(({ tags, request, exception }) => ({ tags, request, type: exception.values[0].type, value: exception.values[0].value, frames: exception.values[0].stacktrace.frames })), [
    { tags: { key: 'gym.log', reason: 'key', locale: 'en', kind: 'i18n' }, request: { url: '/app/gym' }, type: 'i18n', value: 'i18n-missing-message', frames: [] },
    { tags: { key: 'gym.nope', reason: 'key', locale: 'en', kind: 'i18n' }, request: { url: '/app/gym' }, type: 'i18n', value: 'i18n-missing-message', frames: [] },
  ]);
  assert.deepEqual(sent.map(({ url }) => url), ['https://errors.example/api/42/envelope/', 'https://errors.example/api/42/envelope/']);
});

test('the production build reports a key once per page load whichever translator reads it, for what broke first', async () => {
  const sent = [];
  const location = { hostname: 'windmill.works', hash: '', pathname: '/' };
  const { createTranslator: productionTranslator } = runInNewContext(`${await productionBundle()}\ni18n`, {
    window: { location, addEventListener() {} },
    navigator: { languages: ['en'] },
    crypto: { randomUUID: () => '00000000-0000-0000-0000-000000000001' },
    fetch: (url, request) => { sent.push({ url, body: request.body }); return Promise.resolve(); },
  });
  const landing = productionTranslator({ 'shell.landing.title': 'Windmill' });
  const chrome = productionTranslator({ 'shell.auth.signIn': 'Sign in as {name}' });
  const shown = [landing('shell.auth.signIn')];
  location.pathname = '/app/roadmap';
  shown.push(chrome('shell.auth.signIn'), landing('shell.auth.signIn'));
  assert.deepEqual(shown, ['', 'Sign in as ', '']);
  const events = sent.map(({ body }) => JSON.parse(body.split('\n')[2]));
  assert.deepEqual(events.map(({ tags, request }) => ({ tags, request })), [
    { tags: { key: 'shell.auth.signIn', reason: 'key', locale: 'en', kind: 'i18n' }, request: { url: '/' } },
  ]);
});

test('the production build shows English for a tier whose catalogs cannot load, and reports that once per page load under i18n-catalog-load', async () => {
  const sent = [];
  const { loadTranslation: productionLoad } = runInNewContext(`${await productionBundle()}\ni18n`, {
    window: { location: { hostname: 'windmill.works', hash: '', pathname: '/journal' }, addEventListener() {} },
    navigator: { languages: ['bn-BD'] },
    crypto: { randomUUID: () => '00000000-0000-0000-0000-000000000001' },
    fetch: (url, request) => { sent.push({ url, body: request.body }); return Promise.resolve(); },
  });
  const offline = async () => { throw new TypeError('Failed to fetch dynamically imported module: https://windmill.works/assets/i18n-journal-bn-x.js'); };
  assert.deepEqual([await productionLoad(offline, { locale: 'bn' }), await productionLoad(offline, { locale: 'bn' })], [null, null]);
  const events = sent.map(({ body }) => JSON.parse(body.split('\n')[2]));
  assert.deepEqual(events.map(({ tags, request, exception }) => ({ tags, request, value: exception.values[0].value, frames: exception.values[0].stacktrace.frames })), [
    { tags: { locale: 'bn', kind: 'i18n' }, request: { url: '/journal' }, value: 'i18n-catalog-load', frames: [] },
  ]);
});

test('a typed number takes either decimal separator, a sign and an exponent, and anything but one number is NaN', () => {
  const typed = ['72,5', '72.5', ' 72,5 ', '\u221220', '-20', '+10', '+2,5', '1e2', '1E-2', '2,5e1', '.5', ',5', '5.', '', '-', '+', '7,2,5', '1,000.5', '0x10', 'abc', null];
  assert.deepEqual(typed.map(parseDecimal), [72.5, 72.5, 72.5, -20, -20, 10, 2.5, 100, 0.01, 25, 0.5, 0.5, 5, NaN, NaN, NaN, NaN, NaN, NaN, NaN, NaN]);
});

test('a reading spells its decimals as the formatting locale does, ungrouped, and a field keeps every digit', () => {
  const locales = ['en-u-nu-latn', 'de-u-nu-latn', 'ru-u-nu-latn', 'bn-u-nu-latn', 'fr-u-nu-latn'];
  assert.deepEqual(locales.map((locale) => [decimalText(1234.567, 2, locale), decimalField(1234.567, locale)]), [
    ['1234.57', '1234.567'], ['1234,57', '1234,567'], ['1234,57', '1234,567'], ['1234.57', '1234.567'], ['1234,57', '1234,567'],
  ]);
});

test('a date\'s parts are spelled as the date spells them, so a month inside a day takes its form there, and a non-date reads empty', () => {
  const may = new Date(2026, 4, 3, 12);
  assert.deepEqual(dateParts(may, { weekday: 'short', day: 'numeric', month: 'short' }), { weekday: 'Sun', day: '3', month: 'May', year: '' });
  assert.deepEqual([dateParts(may, { day: 'numeric', month: 'long' }, 'ru-u-nu-latn').month, new Intl.DateTimeFormat('ru', { month: 'long' }).format(may)], ['мая', 'май']);
  assert.deepEqual(dateParts(may, { day: '2-digit', month: 'short' }, 'bn-u-nu-latn').day, '03');
  assert.deepEqual(dateParts(undefined, { weekday: 'short', day: 'numeric', month: 'short' }), { weekday: '', day: '', month: '', year: '' });
});

test('a line that opens with a name Intl spells in lower case starts with a capital, and English stays as Intl spells it', () => {
  const wednesday = new Date(2026, 9, 28, 12);
  const opening = (locale, options) => capitalized(new Intl.DateTimeFormat(`${locale}-u-nu-latn`, options).format(wednesday));
  assert.deepEqual([
    opening('fr', { weekday: 'long' }), opening('ru', { weekday: 'long' }), opening('es', { month: 'long', year: 'numeric' }),
    opening('pt-BR', { weekday: 'short', day: 'numeric', month: 'short' }), opening('en', { weekday: 'short', day: 'numeric', month: 'short' }),
    opening('bn', { weekday: 'long' }), capitalized('3 nov.'), capitalized(''),
  ], ['Mercredi', 'Среда', 'Octubre de 2026', 'Qua., 28 de out.', 'Wed, Oct 28', 'বুধবার', '3 nov.', '']);
});
