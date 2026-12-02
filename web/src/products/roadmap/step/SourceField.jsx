// A text's Markdown source, edited where the text reads (P.02): a native field at the text's own size whose frame stands
// 16px outside the column, so the words do not move, and which grows with what it holds. Its words are drawn behind it,
// the Markdown's markers in secondary ink, while the field's own glyphs stay clear, so its caret, selection, IME and ⌘Z
// are the browser's. The words behind are one run of text, inked through a highlight rather than cut into elements, so
// they shape glyph for glyph as the field's own do; a browser without highlights shows them in one ink. Done, a press
// outside it, leaving it by the keyboard, Escape and ⌘↵ all finish it, and finishing is the owner's to save.

import React, { useEffect, useId, useLayoutEffect, useMemo, useRef } from 'react';
import { Button } from '../../../design-system';
import { sourceSegments } from '../markdown/markdown.js';
import { reportRoadmapFailure } from '../reportFailure.js';
import { t } from '../i18n/index.js';

const APPLE = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform ?? '');
const FINISH_KEYS = APPLE ? '⌘↵' : 'Ctrl+↵';

// A press inside another layer that asks something of the person, as the draft's leave question does, is no press away.
const ASKING = '[aria-modal="true"], [role="alertdialog"], [role="dialog"]';

// Every open field's markers, in the one highlight `::highlight(st-source-marker)` inks; null without highlights.
let markers;
function markerHighlight() {
  if (markers === undefined) {
    const supported = typeof CSS !== 'undefined' && CSS.highlights !== undefined && typeof Highlight === 'function';
    markers = supported ? new Highlight() : null;
    if (markers) CSS.highlights.set('st-source-marker', markers);
  }
  return markers;
}

// Leaving a field in place, by a press outside `root` or by moving focus out of it, finishes the field with 'away'.
// Focus taken by a layer that asks something first, or by the window, is not leaving.
export function useLeaving(root, onLeave) {
  const leave = useRef(onLeave);
  leave.current = onLeave;
  useLayoutEffect(() => {
    const away = (event) => {
      if (root.current?.contains(event.target) || event.target.closest?.(ASKING)) return;
      leave.current('away');
    };
    document.addEventListener('pointerdown', away, true);
    return () => document.removeEventListener('pointerdown', away, true);
  }, []);
  return (event) => {
    const next = event.relatedTarget;
    if (next && !root.current?.contains(next) && !next.closest(ASKING)) leave.current('away');
  };
}

export function SourceField({ value, label, onChange, onFinish, inputRef, invalid = false, describedBy = null, children }) {
  const root = useRef(null);
  const field = useRef(null);
  const words = useRef(null);
  const hintId = useId();
  const finish = useRef(onFinish);
  finish.current = onFinish;
  const onBlur = useLeaving(root, onFinish);
  // The field shows a line ending as one line break, whatever the text was written with; the words behind it do too, and
  // a last empty line holds its height there as it does in the field. Where the markers cannot be read, the words show
  // without them.
  const shown = value.replace(/\r\n?/g, '\n');
  const { segments, failure } = useMemo(() => {
    try {
      return { segments: sourceSegments(shown), failure: null };
    } catch (thrown) {
      return { segments: [{ text: shown, marker: false }], failure: thrown };
    }
  }, [shown]);
  useEffect(() => {
    if (failure) reportRoadmapFailure('roadmap-markdown-parse', failure);
  }, [failure]);
  useLayoutEffect(() => {
    const highlight = markerHighlight();
    const text = words.current.firstChild;
    if (!highlight || !text) return undefined;
    const ranges = [];
    let at = 0;
    for (const segment of segments) {
      if (segment.marker) {
        const range = new Range();
        range.setStart(text, at);
        range.setEnd(text, at + segment.text.length);
        highlight.add(range);
        ranges.push(range);
      }
      at += segment.text.length;
    }
    return () => ranges.forEach((range) => highlight.delete(range));
  }, [segments]);

  // The field holds its own value, so the browser keeps its undo runs whole: React is given neither its value nor its
  // default, either of which it writes on every render, and only a value from outside the field, the one it opens on or
  // the one Load latest sets, is written in.
  useLayoutEffect(() => {
    const element = field.current;
    if (element.value !== shown) element.value = shown;
    element.style.height = 'auto';
    element.style.height = `${element.scrollHeight}px`;
  }, [shown]);

  useLayoutEffect(() => {
    const element = field.current;
    element.focus({ preventScroll: true });
    element.setSelectionRange(element.value.length, element.value.length);
  }, []);

  return (
    <div ref={root} className="st-source-field" onBlur={onBlur}>
      <div className="st-source-field-body">
        <div ref={words} className="st-source-field-words" aria-hidden>{shown.endsWith('\n') ? `${shown}\u200b` : shown}</div>
        <textarea
          ref={(element) => {
            field.current = element;
            if (inputRef) inputRef.current = element;
          }}
          className="st-source-field-text"
          aria-label={label}
          aria-invalid={invalid || undefined}
          aria-describedby={[hintId, describedBy].filter(Boolean).join(' ')}
          rows={1}
          spellCheck
          onInput={(event) => onChange(event.currentTarget.value)}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing) return;
            if (event.key === 'Escape' || (event.key === 'Enter' && (event.metaKey || event.ctrlKey))) {
              event.preventDefault();
              event.stopPropagation();
              finish.current(event.key === 'Escape' ? 'escape' : 'key');
            }
          }}
        />
      </div>
      <div className="st-source-field-foot">
        <span id={hintId} className="st-source-field-hint">{t('roadmap.step.sourceHint', { keys: FINISH_KEYS })}</span>
        <Button variant="secondary" size="sm" onClick={() => finish.current('done')}>{t('roadmap.step.doneEditing')}</Button>
      </div>
      {children}
    </div>
  );
}
