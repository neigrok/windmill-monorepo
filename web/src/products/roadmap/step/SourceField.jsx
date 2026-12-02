// A text's Markdown source, edited where the text reads (P.02): a native field at the text's own size whose frame stands
// 16px outside the column, so the words do not move, and which grows with what it holds. Done, a press outside it,
// leaving it by the keyboard, Escape and ⌘↵ all finish it, and finishing is the owner's to save. ⌘Z is the field's own.

import React, { useId, useLayoutEffect, useRef } from 'react';
import { Button } from '../../../design-system';
import { t } from '../i18n/index.js';

const APPLE = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform ?? '');
const FINISH_KEYS = APPLE ? '⌘↵' : 'Ctrl+↵';

// A press inside another layer that asks something of the person, as the draft's leave question does, is no press away.
const ASKING = '[aria-modal="true"], [role="alertdialog"], [role="dialog"]';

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
  const hintId = useId();
  const finish = useRef(onFinish);
  finish.current = onFinish;
  const onBlur = useLeaving(root, onFinish);

  useLayoutEffect(() => {
    const element = field.current;
    element.style.height = 'auto';
    element.style.height = `${element.scrollHeight}px`;
  }, [value]);

  useLayoutEffect(() => {
    const element = field.current;
    element.focus({ preventScroll: true });
    element.setSelectionRange(element.value.length, element.value.length);
  }, []);

  return (
    <div ref={root} className="st-source-field" onBlur={onBlur}>
      <textarea
        ref={(element) => {
          field.current = element;
          if (inputRef) inputRef.current = element;
        }}
        className="st-source-field-text"
        aria-label={label}
        aria-invalid={invalid || undefined}
        aria-describedby={[hintId, describedBy].filter(Boolean).join(' ')}
        value={value}
        rows={1}
        spellCheck
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return;
          if (event.key === 'Escape' || (event.key === 'Enter' && (event.metaKey || event.ctrlKey))) {
            event.preventDefault();
            event.stopPropagation();
            finish.current(event.key === 'Escape' ? 'escape' : 'key');
          }
        }}
      />
      <div className="st-source-field-foot">
        <span id={hintId} className="st-source-field-hint">{t('roadmap.step.sourceHint', { keys: FINISH_KEYS })}</span>
        <Button variant="secondary" size="sm" onClick={() => finish.current('done')}>{t('roadmap.step.doneEditing')}</Button>
      </div>
      {children}
    </div>
  );
}
