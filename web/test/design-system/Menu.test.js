import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import React from 'react';

import { browserWith, elementsOf, findByClass, loadScreen, renderHook, textOf } from '../products/gym/harness.mjs';

const DS = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../src/design-system');

// The window's listeners, so a key or a pointer can be sent the way the browser would.
function listeningWindow() {
  browserWith();
  const bound = new Map();
  window.addEventListener = (type, fn) => bound.set(type, [...(bound.get(type) ?? []), fn]);
  window.removeEventListener = (type, fn) => bound.set(type, (bound.get(type) ?? []).filter((each) => each !== fn));
  document.addEventListener = window.addEventListener;
  document.removeEventListener = window.removeEventListener;
  return {
    fire: (type, event) => (bound.get(type) ?? []).forEach((fn) => fn(event)),
    count: (type) => (bound.get(type) ?? []).length,
  };
}

const items = (ran) => [
  { label: 'Duplicate', run: () => ran.push('Duplicate') },
  { label: 'Delete', run: () => ran.push('Delete') },
];

test('the menu is closed until its opener is pressed, and the opener says so', async (t) => {
  listeningWindow();
  const { Menu } = await loadScreen('design-system/core/Menu.jsx');
  const menu = renderHook(t, () => Menu({ label: 'More for Push A', items: items([]) }));

  const opener = () => findByClass(menu.tree, 'wm-menu-open')[0];
  assert.equal(opener().props['aria-label'], 'More for Push A');
  assert.equal(opener().props['aria-haspopup'], 'menu');
  assert.equal(opener().props['aria-expanded'], false);
  assert.equal(findByClass(menu.tree, 'wm-menu-list').length, 0);

  opener().props.onClick({ detail: 1 });
  assert.equal(opener().props['aria-expanded'], true);
  const list = findByClass(menu.tree, 'wm-menu-list');
  assert.equal(list.length, 1);
  assert.equal(list[0].props.role, 'menu');
  const drawn = findByClass(menu.tree, 'wm-menu-item');
  assert.deepEqual(drawn.map(textOf), ['Duplicate', 'Delete']);
  assert.deepEqual(drawn.map((each) => each.props.role), ['menuitem', 'menuitem']);

  opener().props.onClick({ detail: 1 });
  assert.equal(opener().props['aria-expanded'], false, 'the opener toggles');
});

test('an item runs its act and closes the menu in the same press', async (t) => {
  listeningWindow();
  const { Menu } = await loadScreen('design-system/core/Menu.jsx');
  const ran = [];
  const menu = renderHook(t, () => Menu({ label: 'More', items: items(ran) }));
  findByClass(menu.tree, 'wm-menu-open')[0].props.onClick({ detail: 1 });
  findByClass(menu.tree, 'wm-menu-item')[1].props.onClick();
  assert.deepEqual(ran, ['Delete']);
  assert.equal(findByClass(menu.tree, 'wm-menu-list').length, 0);
});

test('Escape and a pointer outside close it, and the listeners live only while it is open', async (t) => {
  const win = listeningWindow();
  const { Menu } = await loadScreen('design-system/core/Menu.jsx');
  const menu = renderHook(t, () => Menu({ label: 'More', items: items([]) }));
  const open = () => findByClass(menu.tree, 'wm-menu-open')[0].props.onClick({ detail: 1 });
  const isOpen = () => findByClass(menu.tree, 'wm-menu-list').length === 1;
  assert.equal(win.count('keydown'), 0);
  assert.equal(win.count('pointerdown'), 0);

  open();
  assert.equal(isOpen(), true);
  assert.equal(win.count('keydown'), 1);
  assert.equal(win.count('pointerdown'), 1);
  win.fire('keydown', { key: 'Enter' });
  assert.equal(isOpen(), true, 'only Escape closes');
  const escape = { key: 'Escape', prevented: false, stopped: false,
    preventDefault() { this.prevented = true; }, stopPropagation() { this.stopped = true; } };
  win.fire('keydown', escape);
  assert.equal(escape.prevented, true);
  assert.equal(escape.stopped, true);
  assert.equal(isOpen(), false);
  assert.equal(win.count('keydown'), 0, 'unbound with the close');
  assert.equal(win.count('pointerdown'), 0);

  open();
  // No element is mounted in this harness, so nothing is inside the box: the pointer is outside.
  win.fire('pointerdown', { target: {} });
  assert.equal(isOpen(), false);
});

test('a row\'s keys are its aria-keyshortcuts and a key mark at its end with modifiers as symbols, and a group\'s first row has a hairline above it', async (t) => {
  listeningWindow();
  const { Menu } = await loadScreen('design-system/core/Menu.jsx');
  const ran = [];
  const menu = renderHook(t, () => Menu({ label: 'More actions', items: [
    { label: 'New step', startsGroup: true, run: () => ran.push('New step') },
    { label: 'Activity', keys: 'A', startsGroup: true, run: () => ran.push('Activity') },
    { label: 'Export', keys: '', run: () => ran.push('Export') },
    { label: 'Coach', keys: 'Meta+K', run: () => ran.push('Coach') },
    { label: 'Keyboard shortcuts', keys: '?', run: () => ran.push('Keyboard shortcuts') },
  ] }));
  findByClass(menu.tree, 'wm-menu-open')[0].props.onClick({ detail: 1 });
  const drawn = elementsOf(findByClass(menu.tree, 'wm-menu-list')[0]).filter((element) => ['menuitem', 'separator'].includes(element.props.role))
    .map((element) => {
      if (element.props.role === 'separator') return { type: element.type, className: element.props.className, children: element.props.children };
      return {
        shortcut: element.props['aria-keyshortcuts'],
        children: element.props.children.map((child) => (React.isValidElement(child)
          ? { type: child.type, className: child.props.className, hidden: child.props['aria-hidden'], text: textOf(child) } : child)),
      };
    });
  const key = (text) => ({ type: 'kbd', className: 'wm-menu-key', hidden: 'true', text });
  assert.deepEqual(drawn, [
    { shortcut: undefined, children: [null, 'New step', null] },
    { type: 'span', className: 'wm-menu-separator', children: undefined },
    { shortcut: 'A', children: [null, 'Activity', key('A')] },
    { shortcut: undefined, children: [null, 'Export', null] },
    { shortcut: 'Meta+K', children: [null, 'Coach', key('⌘K')] },
    { shortcut: '?', children: [null, 'Keyboard shortcuts', key('?')] },
  ]);
  findByClass(menu.tree, 'wm-menu-item')[1].props.onClick();
  assert.deepEqual(ran, ['Activity']);
});

test('rows are keyed by their id, so two rows may share a label', async (t) => {
  listeningWindow();
  const { Menu } = await loadScreen('design-system/core/Menu.jsx');
  const ran = [];
  const menu = renderHook(t, () => Menu({ label: 'More actions', items: [
    { id: 'export-a', label: 'Export', run: () => ran.push('export-a') },
    { id: 'export-b', label: 'Export', run: () => ran.push('export-b') },
    { label: 'Settings', run: () => ran.push('settings') },
  ] }));
  findByClass(menu.tree, 'wm-menu-open')[0].props.onClick({ detail: 1 });
  assert.deepEqual(findByClass(menu.tree, 'wm-menu-list')[0].props.children.map((row) => row.key), ['export-a', 'export-b', 'Settings']);
  findByClass(menu.tree, 'wm-menu-item')[1].props.onClick();
  assert.deepEqual(ran, ['export-b']);
});

test('an opener the caller draws is handed the menu\'s wiring and whether its list is open, in place of the ⋯', async (t) => {
  listeningWindow();
  const { Menu } = await loadScreen('design-system/core/Menu.jsx');
  const handed = [];
  const opener = (wiring) => {
    handed.push(wiring);
    const { open, ...button } = wiring;
    return React.createElement('button', { type: 'button', className: open ? 'mine is-open' : 'mine', ...button });
  };
  const menu = renderHook(t, () => Menu({ label: 'More actions', items: items([]), opener }));
  assert.equal(findByClass(menu.tree, 'wm-menu-open').length, 0);
  const wiring = (open) => ({ 'aria-label': 'More actions', 'aria-haspopup': 'menu', 'aria-expanded': open, onClick: handed.at(-1).onClick, onKeyDown: handed.at(-1).onKeyDown, open });
  assert.deepEqual(handed.at(-1), wiring(false));
  findByClass(menu.tree, 'mine')[0].props.onClick({ detail: 1 });
  assert.deepEqual(handed.at(-1), wiring(true));
  assert.deepEqual(findByClass(menu.tree, 'wm-menu-item').map(textOf), ['Duplicate', 'Delete']);
  findByClass(menu.tree, 'mine')[0].props.onClick({ detail: 1 });
  assert.deepEqual(handed.at(-1), wiring(false));
  assert.equal(findByClass(menu.tree, 'wm-menu-list').length, 0);
});

test('the menu paints off the shared roles alone, and gym reaches it through the index', () => {
  const css = fs.readFileSync(path.join(DS, '../styles/global.css'), 'utf8');
  for (const rule of ['.wm-menu {', '.wm-menu-open {', '.wm-menu-list {', '.wm-menu-item {', '.wm-menu-separator {', '.wm-menu-key {']) {
    assert.equal(css.includes(rule), true, rule);
  }
  const corner = (rule) => css.slice(css.indexOf(`${rule} {`)).match(/border-radius:\s*([^;]+);/)[1];
  assert.deepEqual(['.wm-menu-list', '.wm-menu-item', '.wm-menu-key'].map(corner), ['var(--radius-surface)', 'var(--radius-mark)', 'var(--radius-mark)']);
  const block = css.slice(css.indexOf('.wm-menu {'));
  assert.equal(/--gym-/.test(block), false, 'no product token in the design system');
  assert.equal(fs.readFileSync(path.join(DS, 'index.js'), 'utf8').includes("export { Menu } from './core/Menu.jsx';"), true);
});

test('a menu tells its caller each time its list opens, from a press or the keyboard, and never as it closes', async (t) => {
  listeningWindow();
  const { Menu } = await loadScreen('design-system/core/Menu.jsx');
  const opened = [];
  const menu = renderHook(t, () => Menu({ label: 'More', items: items([]), onOpen: () => opened.push('open') }));
  const opener = () => findByClass(menu.tree, 'wm-menu-open')[0];
  opener().props.onClick({ detail: 1 });
  opener().props.onClick({ detail: 1 });
  opener().props.onKeyDown({ key: 'ArrowDown', preventDefault() {} });
  opener().props.onKeyDown({ key: 'ArrowDown', preventDefault() {} });
  assert.deepEqual(opened, ['open', 'open'], 'the press that closes it and the arrow on an open menu tell nothing');
});
