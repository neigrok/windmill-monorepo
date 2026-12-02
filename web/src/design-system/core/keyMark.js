const KEY_MARKS = { Meta: '⌘', Control: '⌃', Alt: '⌥', Shift: '⇧' };

// A shortcut as `aria-keyshortcuts` writes it ('Meta+K'), drawn as its key mark ('⌘K'), its modifiers as symbols.
export const keyMark = (keys) => keys.split('+').map((key) => KEY_MARKS[key] ?? key).join('');
