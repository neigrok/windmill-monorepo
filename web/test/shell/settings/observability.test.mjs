import test from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parse } from 'acorn';
import { transformWithEsbuild } from 'vite';

// The settings, connect and consent pages tell their events in OBSERVABILITY.md's Plan and AI allowance and Settings and Connect
// tables, and report their writes' failures in its technical failures table: every event a page tells and every
// operation it reports has a row, every row still has a caller, and every prop a call writes out is one its row allows.
const web = fileURLToPath(new URL('../../../', import.meta.url));
const doc = readFileSync(join(web, 'OBSERVABILITY.md'), 'utf8');
const tables = doc.slice(doc.indexOf('## Plan and AI allowance'));

const sources = ['src/shell/settings', 'src/shell/connect'].flatMap((folder) => readdirSync(join(web, folder))
  .filter((name) => /\.jsx?$/.test(name)).map((name) => join(folder, name))).concat('src/shell/auth/OAuthConsent.jsx');

// Each documented row by event name: { prop: { values, optional } }.
function documentedRows() {
  const rows = new Map();
  for (const [, name, cell] of tables.matchAll(/^\| [^|]+ \| `([a-z_]+)` \| (.+) \|$/gm)) {
    const row = {};
    for (const [, key, optional, values] of cell.matchAll(/`([a-zA-Z_]+)(\?)?: ([^`]+)`/g)) row[key] = { values: values.split('/'), optional: optional === '?' };
    rows.set(name, row);
  }
  return rows;
}

function walk(node, visit) {
  if (!node || typeof node !== 'object') return;
  if (typeof node.type === 'string') visit(node);
  for (const child of Object.values(node)) {
    if (Array.isArray(child)) child.forEach((entry) => walk(entry, visit));
    else if (child && typeof child === 'object') walk(child, visit);
  }
}

// A value's literal readings, or null when only the running code knows it.
function literalValues(value) {
  if (value.type === 'Literal') return [String(value.value)];
  if (value.type !== 'ConditionalExpression') return null;
  const branches = [literalValues(value.consequent), literalValues(value.alternate)];
  return branches.every(Boolean) ? branches.flat() : null;
}

// Every call to `callee` the pages make: its first argument's literal, and the props it writes out where they are an
// object literal.
async function callsOf(callee) {
  const calls = [];
  for (const path of sources) {
    const { code } = await transformWithEsbuild(readFileSync(join(web, path), 'utf8'), path, { loader: 'jsx' });
    walk(parse(code, { ecmaVersion: 'latest', sourceType: 'module' }), (node) => {
      if (node.type !== 'CallExpression' || node.callee.name !== callee) return;
      const [name, props] = node.arguments;
      calls.push({ path, name: name.value, props: props?.type === 'ObjectExpression' ? props.properties : null });
    });
  }
  return calls;
}

test('every event the settings, connect and consent pages tell has its row, and every row in their tables still has a teller', async () => {
  const told = [...new Set((await callsOf('track')).map((call) => call.name))].sort();
  assert.deepEqual(told, [...documentedRows().keys()].sort());
});

test('every prop a settings, connect or consent call writes out is one its row allows, and none its row needs is missing', async () => {
  const rows = documentedRows();
  const problems = [];
  for (const { path, name, props } of await callsOf('track')) {
    const row = rows.get(name);
    if (!props || !row) continue;
    const keys = props.map((property) => property.key.name);
    for (const property of props) {
      const allowed = row[property.key.name];
      const values = literalValues(property.value);
      if (!allowed) problems.push(`${path}: ${name} writes ${property.key.name}, which its row does not allow`);
      else if (values?.some((value) => !allowed.values.includes(value))) problems.push(`${path}: ${name}.${property.key.name} writes ${values}`);
    }
    for (const [key, { optional }] of Object.entries(row)) if (!optional && !keys.includes(key)) problems.push(`${path}: ${name} misses ${key}`);
  }
  assert.deepEqual(problems, []);
});

test('every write failure the settings, connect and consent pages report has its row in the failures table, and every row still reports', async () => {
  const reported = [...new Set((await callsOf('writeFailure')).map((call) => call.name))].sort();
  const documented = [...doc.matchAll(/^\| `(account-[a-z-]+)` \|/gm)].map((match) => match[1]).sort();
  assert.deepEqual({ reported, documented }, {
    reported: ['account-key-mint', 'account-key-revoke', 'account-profile-save', 'account-session-revoke', 'account-sign-out-everywhere',
      'account-tool-consent', 'account-tool-disconnect'],
    documented: reported,
  });
});
