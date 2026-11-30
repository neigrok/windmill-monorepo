import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';

const folder = new URL('../../emails/', import.meta.url);
const read = (name) => readFileSync(new URL(name, folder), 'utf8');
const readme = read('README.md');

const templates = ['magic-link', 'magic-code', 'magic-link-fork', 'reminder'].map((id) => ({
  id,
  html: read(`${id}.html`),
  text: read(`${id}.txt`),
}));

const variablesIn = (source) =>
  [...new Set([...source.matchAll(/\{\{\{(\w+)\}\}\}/g)].map((match) => match[1]))].sort();

const documentedVariables = (id) => {
  const rows = readme.split('\n').filter((line) => /^\| [a-z-]+(, [a-z-]+)* \| `\{\{\{/.test(line));
  const owned = rows.filter((row) => row.split('|')[1].split(',').map((name) => name.trim()).includes(id));
  return variablesIn(owned.map((row) => row.split('|')[2]).join(' '));
};

const FONT_STACK = "Inter,system-ui,-apple-system,'Segoe UI',Roboto,sans-serif";
const MONO_STACK = "ui-monospace,'SF Mono',Menlo,Consolas,monospace";

test('the folder holds exactly the four live templates and the README', () => {
  assert.deepEqual(readdirSync(folder).sort(), [
    'README.md',
    'magic-code.html', 'magic-code.txt',
    'magic-link-fork.html', 'magic-link-fork.txt',
    'magic-link.html', 'magic-link.txt',
    'reminder.html', 'reminder.txt',
  ]);
});

test('the README documents exactly the variables each template substitutes', () => {
  const expected = {
    'magic-link': ['magic_link'],
    'magic-code': ['sign_in_code'],
    'magic-link-fork': ['magic_link', 'tree_meta', 'tree_title'],
    reminder: [
      'done', 'more_on_tree', 'more_ready', 'pause_url', 'ready_phrase', 'settings_url',
      'step_1_color', 'step_1_label', 'step_2_color', 'step_2_label', 'step_3_color', 'step_3_label',
      'total', 'tree_name', 'tree_url',
    ],
  };
  for (const { id, html, text } of templates) {
    assert.deepEqual(variablesIn(html + text), expected[id], id);
    assert.deepEqual(documentedVariables(id), expected[id], id);
  }
});

test('every variable is triple-braced: raw substitution, no escaping tier', () => {
  for (const { id, html, text } of templates) {
    assert.equal(/(?<!\{)\{\{(?!\{)/.test(html + text), false, id);
    assert.equal(/\{\{[#/^]/.test(html + text), false, id);
  }
});

test('every mail is light-only in metadata, root CSS and the body tag', () => {
  for (const { id, html } of templates) {
    assert.equal(html.includes('<meta name="color-scheme" content="light">'), true, id);
    assert.equal(html.includes('<meta name="supported-color-schemes" content="light">'), true, id);
    assert.equal(html.includes(':root, body { color-scheme: only light; }'), true, id);
    assert.match(html, /<body [^>]*style="[^"]*color-scheme:only light;/, id);
    assert.equal(html.includes('prefers-color-scheme'), false, id);
  }
});

test('every mail has at most one button, and a button carries its raw URL beneath it', () => {
  for (const { id, html } of templates) {
    const buttons = html.match(/class="wm-button"/g) ?? [];
    assert.equal(buttons.length, id === 'magic-code' ? 0 : 1, id);
    if (buttons.length === 0) continue;
    const href = html.slice(html.indexOf('class="wm-button"')).match(/<a href="(\{\{\{\w+\}\}\})"/)[1];
    const fallback = html.slice(html.indexOf('class="wm-button"') + 1);
    assert.equal(fallback.includes(`<a href="${href}"`), true, id);
    assert.equal(fallback.includes(`>${href}</a>`), true, id);
  }
});

test('every mail shares the shell: preheader, 520 MSO column, live wordmark, system stacks, one media query', () => {
  for (const { id, html } of templates) {
    assert.match(html, /<body[^>]*>\n<div style="display:none;[^"]*mso-hide:all;">\n {2}\S[^\n]*(&zwnj;&nbsp;){10,}/, id);
    assert.equal(html.includes('<!--[if mso]><table role="presentation" align="center" width="520"'), true, id);
    assert.match(html, /color:#BC6C42;">Windmill<\/td>/, id);
    assert.equal(html.includes(`font-family:${FONT_STACK};`), true, id);
    assert.equal(html.includes(`font-family:${MONO_STACK};`), true, id);
    assert.deepEqual(html.match(/@media[^{]*/g), ['@media (max-width: 560px) '], id);
    assert.equal(/<link\b|<img\b|url\(/.test(html), false, id);
    assert.equal(/font-family:(?!Inter,system-ui|ui-monospace,'SF Mono')/.test(html), false, id);
  }
});

test('the sign-in code is set in tabular figures and never reaches the preheader', () => {
  const { html } = templates.find(({ id }) => id === 'magic-code');
  assert.match(html, /font-variant-numeric:tabular-nums; [^"]*">\{\{\{sign_in_code\}\}\}<\/td>/);
  assert.equal(html.match(/\{\{\{sign_in_code\}\}\}/g).length, 1);
});

test('the text twins carry no whitespace-only and no trailing-whitespace lines', () => {
  for (const { id, text } of templates) {
    assert.deepEqual(text.match(/[ \t]+$/gm), null, id);
  }
});
