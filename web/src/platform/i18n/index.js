import { createElement, Fragment } from 'react';
import { routeFamily } from '../../telemetry/beacon.js';
import { captureError } from '../../telemetry/sentry.js';
import { formatMessage, MessageError, parseMessage } from './message.js';

// English is the language every catalog is written in first and what a message the app language lacks shows.
export const SOURCE_LOCALE = 'en';
export const AVAILABLE_LOCALES = [SOURCE_LOCALE, 'de', 'es', 'fr', 'pt-BR', 'ru', 'bn', 'id'];

// A tag's language alone; `in` is the code Java still gives Indonesian.
function languageOf(tag) {
  const language = String(tag).toLowerCase().replaceAll('_', '-').split('-')[0];
  return language === 'in' ? 'id' : language;
}

// The first of the person's languages the app ships, matched by language alone: de-AT reads German, pt-PT Brazilian
// Portuguese. None of them reads the first available locale.
export function resolveLocale(requested, available = AVAILABLE_LOCALES) {
  for (const tag of requested) {
    const shipped = available.find((locale) => languageOf(locale) === languageOf(tag));
    if (shipped) return shipped;
  }
  return available[0];
}

// Numbers, dates, times and lists are spelled in the app language, in the region the person named for that language
// (en-GB, de-AT) or the language's own, and always in Latin digits.
export function formattingLocale(requested, appLocale) {
  const latin = (tag) => new Intl.Locale(tag, { numberingSystem: 'latn' }).toString();
  const regional = requested.find((tag) => languageOf(tag) === languageOf(appLocale));
  if (!regional) return latin(appLocale);
  try { return latin(String(regional).replaceAll('_', '-')); } catch { return latin(appLocale); }
}

// Node has no document, and there the app speaks the source language whatever the machine's LANG says.
const requested = typeof document === 'undefined' ? [] : globalThis.navigator?.languages ?? [];
export const APP_LOCALE = resolveLocale(requested);
export const FORMAT_LOCALE = formattingLocale(requested, APP_LOCALE);

// One Intl formatter per kind, locale and options, kept: a log draws a weight per set.
const formatters = new Map();
function formatter(Kind, locale, options) {
  const key = `${Kind.name} ${locale} ${JSON.stringify(options)}`;
  if (!formatters.has(key)) formatters.set(key, new Kind(locale, options));
  return formatters.get(key);
}

// A date's parts in the formatting locale, each spelled as the date `options` asks for spells it — a month inside a day
// takes the form it has there (Russian мая, not май) — for a message that sets them in its own order. An instant that is
// not a date has no parts: each reads empty.
export function dateParts(at, options, locale = FORMAT_LOCALE) {
  const parts = { weekday: '', day: '', month: '', year: '' };
  if (!Number.isFinite(new Date(at).getTime())) return parts;
  for (const part of formatter(Intl.DateTimeFormat, locale, options).formatToParts(at)) {
    if (part.type in parts) parts[part.type] = part.value;
  }
  return parts;
}

// A heading or line that opens with a name Intl spells in lower case (French mercredi, Russian среда) starts with a
// capital, cased in the app language; inside a sentence the name keeps its lower case.
export function capitalized(text) {
  return text ? text.charAt(0).toLocaleUpperCase(APP_LOCALE) + text.slice(1) : text;
}

// A number as the person reads it: the formatting locale's decimal separator, at most `digits` decimals, never grouped.
// From 1e21, where JavaScript writes an exponent, it keeps that form rather than spell every digit.
export function decimalText(value, digits = 2, locale = FORMAT_LOCALE) {
  if (Math.abs(value) >= 1e21) return String(value);
  return formatter(Intl.NumberFormat, locale, { maximumFractionDigits: digits, useGrouping: false }).format(value);
}

// A number as a field holds it for the person to type over: every digit it has, with the formatting locale's decimal
// separator, so parseDecimal reads back exactly the number it was.
export function decimalField(value, locale = FORMAT_LOCALE) {
  const separator = formatter(Intl.NumberFormat, locale, {}).formatToParts(0.5).find((part) => part.type === 'decimal').value;
  return String(value).replace('.', separator);
}

// A number a person typed, with `,` or `.` as its decimal separator, a sign (`+`, `-` or U+2212) and an exponent if it
// carries them; NaN for anything else, empty included. `72,5` is 72.5 and `+2,5` is 2.5 in every language.
export function parseDecimal(text) {
  const typed = String(text ?? '').trim().replace('−', '-');
  if (!/^[+-]?(\d+([.,]\d*)?|[.,]\d+)([eE][+-]?\d+)?$/.test(typed)) return Number.NaN;
  return Number(typed.replace(',', '.'));
}

const reportedThisPageLoad = new Set();

function reportMissingMessage(key, reason) {
  if (reportedThisPageLoad.has(key)) return;
  reportedThisPageLoad.add(key);
  const route = typeof window === 'undefined' ? '' : routeFamily(window.location);
  captureError('i18n', 'i18n-missing-message', '', route, { key, reason, locale: APP_LOCALE });
}

// A tier's copy in the app language, read before the tier's first message: null in the source language, which every
// tier holds already. `load(locale)` imports the tier's catalogs in that locale. A production build that cannot load
// them reports once per page load and the tier shows English.
export async function loadTranslation(load, { locale = APP_LOCALE, strict = !import.meta.env?.PROD } = {}) {
  if (locale === SOURCE_LOCALE) return null;
  try {
    const modules = await load(locale);
    return { locale, messages: Object.assign({}, ...modules.map((module) => module.default)) };
  } catch (error) {
    if (strict) throw new Error(`i18n: the ${locale} catalogs cannot load: ${error.message}`, { cause: error });
    if (!reportedThisPageLoad.has(`catalogs ${locale}`)) {
      reportedThisPageLoad.add(`catalogs ${locale}`);
      captureError('i18n', 'i18n-catalog-load', '', typeof window === 'undefined' ? '' : routeFamily(window.location), { locale });
    }
    return null;
  }
}

// One locale's messages, each parsed on first use, with the plural rules of that locale.
class Catalog {
  constructor(locale, messages) {
    this.locale = locale;
    this.messages = messages;
    this.pluralRules = new Intl.PluralRules(locale);
    this.parsed = new Map();
  }

  format(key, args, lenient) {
    if (!this.parsed.has(key)) {
      if (!Object.hasOwn(this.messages, key)) throw new MessageError('key', `the ${this.locale} catalog has no "${key}"`);
      this.parsed.set(key, parseMessage(this.messages[key]));
    }
    if (!lenient) return formatMessage(this.parsed.get(key), args, this.pluralRules);
    return formatMessage(this.parsed.get(key), args, this.pluralRules, () => lenient('count'), () => lenient('argument'));
  }
}

// `source` holds every English message the tier reads; `translation` is what loadTranslation answered. Outside a
// production build a message the app language cannot show throws. A production build reports it and shows it as well
// as it can: an uncounted plural takes its other branch and an absent argument shows nothing, while a key the app
// language lacks or a message that does not parse shows the English, and nothing when English cannot show it either.
export function createTranslator(source, translation = null, {
  strict = !import.meta.env?.PROD, onMissing = reportMissingMessage,
} = {}) {
  const english = new Catalog(SOURCE_LOCALE, source);
  const catalogs = translation ? [new Catalog(translation.locale, translation.messages), english] : [english];

  return function t(key, args = {}) {
    for (const catalog of catalogs) {
      try {
        const parts = catalog.format(key, args, strict ? null : (reason) => onMissing(key, reason));
        if (parts.every((part) => typeof part === 'string')) return parts.join('');
        return createElement(Fragment, null, ...parts);
      } catch (error) {
        if (strict) throw new Error(`i18n: "${key}" cannot be shown: ${error.message}`, { cause: error });
        onMissing(key, error instanceof SyntaxError ? 'syntax' : error.reason);
      }
    }
    return '';
  };
}
