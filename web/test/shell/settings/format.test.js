import test from 'node:test';
import assert from 'node:assert/strict';

import { deviceMark, formatMoney, formatUserAgent, mcpKeyMeta, relativeTime, shortDate, shortDayMonth, storeDisplayName } from '../../../src/shell/settings/format.js';

test('formatUserAgent — browser on OS for the common desktop agents', () => {
  assert.equal(
    formatUserAgent('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36'),
    'Chrome on macOS',
  );
  assert.equal(
    formatUserAgent('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15'),
    'Safari on macOS',
  );
  assert.equal(
    formatUserAgent('Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:121.0) Gecko/20100101 Firefox/121.0'),
    'Firefox on Windows',
  );
  assert.equal(
    formatUserAgent('Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36 Edg/120.0.0.0'),
    'Edge on Windows',
  );
});

test('formatUserAgent — the mobile agents keep their OS distinct from macOS', () => {
  assert.equal(
    formatUserAgent('Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1'),
    'Safari on iOS',
  );
  assert.equal(
    formatUserAgent('Mozilla/5.0 (Linux; Android 13; Pixel 7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Mobile Safari/537.36'),
    'Chrome on Android',
  );
});

test('formatUserAgent — degrades gracefully with nothing to read', () => {
  assert.equal(formatUserAgent(''), 'Unknown device');
  assert.equal(formatUserAgent(null), 'Unknown device');
  assert.equal(formatUserAgent(undefined), 'Unknown device');
});

test('relativeTime — the near-now boundaries and the empty case', () => {
  const now = Date.now();
  assert.equal(relativeTime(0), '');
  assert.equal(relativeTime(now), 'just now');
  assert.equal(relativeTime(now - 5 * 60 * 1000), '5m ago');
  assert.equal(relativeTime(now - 3 * 60 * 60 * 1000), '3h ago');
  assert.equal(relativeTime(now - 2 * 24 * 60 * 60 * 1000), '2d ago');
});

test('shortDate — a fixed timestamp renders a plain date, empty for none', () => {
  assert.equal(shortDate(0), '');
  assert.equal(shortDate(Date.parse('2026-08-16T00:00:00Z')).includes('2026'), true);
});

test('mcpKeyMeta — a key says what it reaches and when it was made, "just now" for a minute, and Never used until its first call', () => {
  const created = Date.parse('2026-08-16T00:00:00Z');
  assert.equal(mcpKeyMeta({ createdMs: created, lastUsedMs: null }), `Roadmaps and training log, through MCP · Created ${shortDayMonth(created)} · Never used`);
  assert.equal(mcpKeyMeta({ createdMs: Date.now() - 5000, lastUsedMs: null }), 'Roadmaps and training log, through MCP · Created just now · Never used');
});

test('mcpKeyMeta — a used key reports its last-used recency', () => {
  const created = Date.parse('2026-08-16T00:00:00Z');
  assert.equal(mcpKeyMeta({ createdMs: created, lastUsedMs: Date.now() - 3 * 60 * 60 * 1000 }),
    `Roadmaps and training log, through MCP · Created ${shortDayMonth(created)} · Used 3h ago`);
});

test('deviceMark — a session\'s mark comes from its OS alone: a phone, a laptop or a desk', () => {
  const marks = [
    'Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Mobile/15E148 Safari/604.1',
    'Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Mobile Safari/537.36',
    'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36',
    'Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:133.0) Gecko/20100101 Firefox/133.0',
    '',
  ].map((agent) => deviceMark(agent).displayName);
  assert.deepEqual(marks, ['Smartphone', 'Smartphone', 'Laptop', 'Monitor', 'Monitor']);
});

test('shortDayMonth — formats day and short month in the reader locale, empty for invalid inputs', () => {
  const ts = Date.parse('2026-12-14T12:00:00Z');
  assert.equal(shortDayMonth(ts), new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'short' }).format(new Date(ts)));
  assert.equal(shortDayMonth(null), '');
  assert.equal(shortDayMonth(undefined), '');
  assert.equal(shortDayMonth(Number.NaN), '');
});

test('formatMoney — formats ISO currencies via Intl.NumberFormat and degrades cleanly', () => {
  assert.equal(formatMoney('12.00', 'USD'), new Intl.NumberFormat(undefined, { style: 'currency', currency: 'USD' }).format(12));
  assert.equal(formatMoney('7.000000000', 'USD'), new Intl.NumberFormat(undefined, { style: 'currency', currency: 'USD' }).format(7));
  assert.equal(formatMoney('1800', 'JPY'), new Intl.NumberFormat(undefined, { style: 'currency', currency: 'JPY' }).format(1800));
  assert.equal(formatMoney('12.00', 'NOT_A_CURRENCY'), '12.00 NOT_A_CURRENCY');
  assert.equal(formatMoney('bad', 'USD'), '');
  assert.equal(formatMoney('', 'USD'), '');
  assert.equal(formatMoney('   ', 'USD'), '');
  assert.equal(formatMoney(null, 'USD'), '');
  assert.equal(formatMoney(undefined, 'USD'), '');
  assert.equal(formatMoney({}, 'USD'), '');
  assert.equal(formatMoney('12.00', ''), '');
});

test('storeDisplayName — maps known stores and passes unknown store identifiers through', () => {
  assert.equal(storeDisplayName('app_store'), 'Apple');
  assert.equal(storeDisplayName('play_store'), 'Google Play');
  assert.equal(storeDisplayName('paddle'), 'Paddle');
  assert.equal(storeDisplayName('other_store'), 'other_store');
  assert.equal(storeDisplayName(null), '');
});
