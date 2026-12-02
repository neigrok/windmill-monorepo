import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const WEB = fileURLToPath(new URL('../../', import.meta.url));
const SCALE = 'src/styles/tokens/radius.css';

// A room still to be redrawn on the scale keeps the legacy corners until its pass: its count of corners off the roles may
// only fall. The gym room is the last.
const CEILINGS = { 'src/products/gym/': 158 };

const ROLE = String.raw`var\(--radius-(?:pill|frame|surface|mark)\)`;
const CORNER = new RegExp(String.raw`^(?:${ROLE}|0|\d+%|calc\(${ROLE} - \d+(?:\.\d+)?px\))$`);
const CSS_CORNER = /\bborder(?:-[a-z]+){0,2}-radius\s*:\s*([^;{}"'`\n]*)/g;
const JS_CORNER = /\bborder(?:[A-Z][a-z]+){0,2}Radius\s*:\s*/g;
const RADIUS_DEFINED = /(?<![\w-])(--[\w-]*radius[\w-]*)\s*:/g;
const RADIUS_NAMED = /--[\w-]*radius[\w-]*/g;
const ROLE_NAME = /^--radius-(?:pill|frame|surface|mark)$/;

function sources(folder) {
  return readdirSync(join(WEB, folder), { withFileTypes: true }).flatMap((entry) => {
    const path = `${folder}/${entry.name}`;
    if (entry.isDirectory()) return sources(path);
    return /\.(css|html|js|jsx|mjs)$/.test(entry.name) ? [path] : [];
  });
}

// A value is on the scale when every corner it lists is a role, 0, a share of its own box (a circle's 50%), or a role less
// the gap it nests in.
function onScale(value) {
  const written = value.replace(/\s*!important$/, '').trim();
  if (written === 'inherit') return true;
  const corners = [''];
  let depth = 0;
  for (const char of written) {
    if (/\s/.test(char) && depth === 0) {
      if (corners.at(-1) !== '') corners.push('');
      continue;
    }
    depth += char === '(' ? 1 : char === ')' ? -1 : 0;
    corners[corners.length - 1] += char;
  }
  return corners.every((corner) => CORNER.test(corner));
}

// A JS value as written: a string literal's contents, or the expression up to the next comma, brace or line end.
function jsValue(text, at) {
  const quote = text[at];
  if (`'"\``.includes(quote)) return { value: text.slice(at + 1, text.indexOf(quote, at + 1)), end: text.indexOf(quote, at + 1) + 1 };
  const end = text.slice(at).search(/[,}\n]/) + at;
  return { value: text.slice(at, end).trim(), end };
}

// Every corner a file draws off the scale and every radius custom property it defines or names beyond the roles.
function offences(file) {
  const raw = readFileSync(join(WEB, file), 'utf8');
  let text = /\.(css|html)$/.test(file) ? raw.replace(/\/\*[\s\S]*?\*\//g, (comment) => comment.replace(/[^\n]/g, ' ')) : raw;
  const found = [];
  const lineOf = (index) => text.slice(0, index).split('\n').length;
  const blank = (start, end) => { text = text.slice(0, start) + ' '.repeat(end - start) + text.slice(end); };
  for (const match of [...text.matchAll(CSS_CORNER)]) {
    if (!onScale(match[1])) found.push(`${file}:${lineOf(match.index)} ${match[0].trim()}`);
    blank(match.index, match.index + match[0].length);
  }
  for (const match of [...text.matchAll(JS_CORNER)]) {
    const { value, end } = jsValue(text, match.index + match[0].length);
    if (!onScale(value)) found.push(`${file}:${lineOf(match.index)} ${match[0]}${value}`);
    blank(match.index, end);
  }
  if (file === SCALE) return found;
  for (const match of [...text.matchAll(RADIUS_DEFINED)]) {
    found.push(`${file}:${lineOf(match.index)} defines ${match[1]}`);
    blank(match.index, match.index + match[1].length);
  }
  for (const match of text.matchAll(RADIUS_NAMED)) {
    if (!ROLE_NAME.test(match[0])) found.push(`${file}:${lineOf(match.index)} names ${match[0]}`);
  }
  return found;
}

const scale = Object.fromEntries([...readFileSync(join(WEB, SCALE), 'utf8').matchAll(/--radius-(pill|frame|surface|mark):\s*([^;]+);/g)]
  .map(([, role, value]) => [role, value]));

test('the scale is four roles: pill, frame, surface and mark', () => {
  assert.deepEqual(scale, { pill: '999px', frame: '16px', surface: '12px', mark: '6px' });
});

test('every corner outside the gym room takes a role of the scale, the roadmap room\'s included', () => {
  const owed = Object.keys(CEILINGS);
  const files = ['src', 'public', 'scripts'].flatMap(sources).filter((file) => !owed.some((folder) => file.startsWith(folder)));
  assert.deepEqual(files.flatMap(offences), [],
    `a corner is var(--radius-pill|frame|surface|mark), 0, a percentage of its own box or calc(var(--radius-<role>) - <n>px), and the scale is defined only in ${SCALE}`);
});

test('the gym room draws no more legacy corners than before', () => {
  const counts = Object.fromEntries(Object.keys(CEILINGS).map((folder) => [folder, sources(folder).flatMap(offences).length]));
  for (const [folder, ceiling] of Object.entries(CEILINGS)) {
    assert.ok(counts[folder] <= ceiling, `${folder} draws ${counts[folder]} corners off the scale, over its ceiling of ${ceiling}: take a role of ${SCALE} instead`);
  }
});

test('every corner an email draws is a value of the scale, which a mail client cannot read as a custom property', () => {
  const allowed = new Set(['0', ...Object.values(scale)]);
  const folder = join(WEB, 'emails');
  const strays = readdirSync(folder).filter((name) => name.endsWith('.html')).flatMap((name) =>
    [...readFileSync(join(folder, name), 'utf8').matchAll(CSS_CORNER)]
      .filter((match) => !match[1].trim().split(/\s+/).every((corner) => allowed.has(corner)))
      .map((match) => `emails/${name} ${match[0].trim()}`));
  assert.deepEqual(strays, []);
});
