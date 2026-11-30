import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const html = readFileSync(new URL('../../../../emails/reminder.html', import.meta.url), 'utf8');
const text = readFileSync(new URL('../../../../emails/reminder.txt', import.meta.url), 'utf8');

test('the steps are three fixed slots in both parts, never a provider-side repeat', () => {
  for (const source of [html, text]) {
    assert.equal(source.includes('#each'), false);
    for (const slot of [1, 2, 3]) assert.equal(source.includes(`{{{step_${slot}_label}}}`), true);
  }
  for (const slot of [1, 2, 3]) assert.equal(html.includes(`background:{{{step_${slot}_color}}};`), true);
});

test('an empty step slot takes no height: the row is its label line and the dot cancels its own', () => {
  for (const slot of [1, 2, 3]) {
    const row = html.slice(html.lastIndexOf('<tr>', html.indexOf(`{{{step_${slot}_color}}}`)), html.indexOf('</tr>', html.indexOf(`{{{step_${slot}_label}}}`)));
    assert.match(row, /<td width="20" valign="middle" style="width:20px; font-size:0; line-height:0;"><div style="width:8px; height:8px; margin:-4px 0;/);
    assert.match(row, /line-height:32px;[^"]*">\{\{\{step_\d_label\}\}\}<\/td>/);
    assert.equal(/padding/.test(row), false);
  }
});

test('the in-tree remainder and the other-trees line are separate slots that carry no padding', () => {
  for (const source of [html, text]) {
    assert.equal(source.includes('{{{more_on_tree}}}'), true);
    assert.equal(source.includes('{{{more_ready}}}'), true);
  }
  for (const name of ['more_on_tree', 'more_ready']) {
    const cell = html.slice(html.lastIndexOf('<td', html.indexOf(`{{{${name}}}}`)), html.indexOf(`{{{${name}}}}`));
    assert.equal(/padding/.test(cell), false, name);
    assert.equal(cell.endsWith('">'), true, name);
  }
});

test('the text twin leaves an empty slot as an empty line with no trailing whitespace', () => {
  assert.equal(
    text.includes('Ready now:\n{{{step_1_label}}}\n{{{step_2_label}}}\n{{{step_3_label}}}\n{{{more_on_tree}}}\n{{{more_ready}}}\n'),
    true,
  );
  const sent = text.replace(/\{\{\{(step_[23]_label|more_on_tree|more_ready)\}\}\}/g, '');
  assert.deepEqual(sent.match(/[ \t]+$/gm), null);
});

test('the done count is set in tabular figures', () => {
  assert.match(html, /font-variant-numeric:tabular-nums; [^"]*">\{\{\{done\}\}\}\/\{\{\{total\}\}\} done<\/td>/);
});

test('the footer keeps the promise line, the pause link and the settings link', () => {
  for (const source of [html, text]) {
    assert.equal(source.includes('You get this once a week, only while a tree has steps ready.'), true);
  }
  assert.equal(html.includes('<a href="{{{pause_url}}}"'), true);
  assert.equal(html.includes('<a href="{{{settings_url}}}"'), true);
  assert.equal(text.includes('Pause reminders: {{{pause_url}}}\nManage in settings: {{{settings_url}}}\n'), true);
});
