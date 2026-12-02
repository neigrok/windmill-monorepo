import { Laptop, Monitor, Smartphone } from 'lucide-react';
import { t } from '../i18n/settings/index.js';
import { FORMAT_LOCALE } from '../../platform/i18n/index.js';

// Test order is load-bearing: Edge, Opera and Brave all carry "Chrome", and Chrome carries
// "Safari", so the more specific token is tested first.
export function formatUserAgent(userAgent) {
  const ua = String(userAgent ?? '');
  const browser = browserOf(ua);
  const os = osOf(ua);
  if (browser && os) return t('shell.device.browserOnOs', { browser, os });
  if (os) return os;
  if (browser) return browser;
  return t('shell.device.unknown');
}

function browserOf(ua) {
  if (/Edg\//.test(ua)) return 'Edge';
  if (/OPR\/|Opera/.test(ua)) return 'Opera';
  if (/Firefox\//.test(ua)) return 'Firefox';
  if (/Chrome\/|CriOS\//.test(ua)) return 'Chrome';
  if (/Safari\//.test(ua)) return 'Safari';
  return '';
}

// A session's mark comes from its OS alone: a phone, a laptop or a desk. Never a place or an address.
const MARKS = { iOS: Smartphone, iPadOS: Smartphone, Android: Smartphone, macOS: Laptop, ChromeOS: Laptop };

export function deviceMark(userAgent) {
  return MARKS[osOf(String(userAgent ?? ''))] ?? Monitor;
}

function osOf(ua) {
  if (/iPhone/.test(ua)) return 'iOS';
  if (/iPad/.test(ua)) return 'iPadOS';
  if (/Android/.test(ua)) return 'Android';
  if (/CrOS/.test(ua)) return 'ChromeOS';
  if (/Mac OS X|Macintosh/.test(ua)) return 'macOS';
  if (/Windows/.test(ua)) return 'Windows';
  if (/Linux/.test(ua)) return 'Linux';
  return '';
}

export function relativeTime(ms) {
  if (!ms) return '';
  const seconds = Math.max(0, Math.round((Date.now() - ms) / 1000));
  if (seconds < 45) return t('shell.time.justNow');
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return t('shell.time.minutesAgo', { minutes });
  const hours = Math.round(minutes / 60);
  if (hours < 24) return t('shell.time.hoursAgo', { hours });
  const days = Math.round(hours / 24);
  if (days < 7) return t('shell.time.daysAgo', { days });
  return shortDate(ms);
}

const SHORT_DATE = new Intl.DateTimeFormat(FORMAT_LOCALE, { year: 'numeric', month: 'short', day: 'numeric' });
const DAY_MONTH = new Intl.DateTimeFormat(FORMAT_LOCALE, { day: 'numeric', month: 'short' });

export function shortDate(ms) {
  if (!ms) return '';
  return SHORT_DATE.format(ms);
}

export function shortDayMonth(ms) {
  if (!Number.isFinite(ms)) return '';
  return DAY_MONTH.format(ms);
}

export function formatMoney(amount, currency) {
  if (typeof amount !== 'number' && (typeof amount !== 'string' || amount.trim().length === 0)) return '';
  const value = typeof amount === 'number' ? amount : Number(amount);
  if (!Number.isFinite(value) || typeof currency !== 'string' || !currency) return '';
  try {
    return new Intl.NumberFormat(FORMAT_LOCALE, { style: 'currency', currency }).format(value);
  } catch {
    return `${amount} ${currency}`;
  }
}

export function storeDisplayName(store) {
  if (store === 'app_store') return t('shell.plan.storeApple');
  if (store === 'play_store') return t('shell.plan.storeGooglePlay');
  if (store === 'paddle') return t('shell.plan.storePaddle');
  return typeof store === 'string' ? store : '';
}

// A key reaches everything in the account (its scope is the account-wide grant), and says when it was made and last used.
export function mcpKeyMeta(key) {
  const reach = t('shell.scopes.everything');
  const created = Date.now() - key.createdMs < 45_000 ? t('shell.time.justNow') : shortDayMonth(key.createdMs);
  if (!key.lastUsedMs) return t('shell.keys.metaNeverUsed', { reach, created });
  return t('shell.keys.metaUsed', { reach, created, used: relativeTime(key.lastUsedMs) });
}
