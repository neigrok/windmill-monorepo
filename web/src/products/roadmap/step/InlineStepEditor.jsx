import React, { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { Check } from 'lucide-react';
import { Button } from '../../../design-system';
import { track } from '../../../telemetry/beacon.js';
import { kindChoices } from '../model/Legend.js';
import { handleMenuKey } from '../board/BoardControls.jsx';
import { hueOf } from '../theme.js';
import { t } from '../i18n/index.js';
import { PrerequisiteChoices } from './StepDraft.js';
import { PickerSearch } from './PrerequisitePicker.jsx';
import { fieldValue, sameFieldValue } from './InlineStepDraft.js';
import { fieldLabel, useStepDraft } from './StepDraftProvider.jsx';
import { useComposerViewport } from './composerFocus.js';
import { SourceField, useLeaving } from './SourceField.jsx';

export function useInlineStepEditor({ treeId, tree, owner, loading, readAuthority, acts, legend, completed, stepId }) {
  const host = useStepDraft();
  const latest = useRef(null);
  const fieldFocus = useRef(null);
  const [failure, setFailure] = useState(null);
  const slot = host?.slot;
  const active = slot?.mode === 'active' && slot.treeId === treeId ? slot : null;
  const draft = active?.draft;
  const authority = readAuthority();
  const display = (field, value) => {
    if (field === 'color') return kindChoices(legend).find((kind) => kind.hue === value)?.label ?? value;
    if (field === 'prerequisites') return value.map((id) => tree?.nodesById.get(id)?.label ?? t('roadmap.inline.unnamed')).join('\n');
    return value;
  };
  latest.current = { read: readAuthority, display };
  useLayoutEffect(() => host?.registerRoom({ read: () => latest.current.read(), display: (...args) => latest.current.display(...args) }), [host?.store, treeId]);
  useLayoutEffect(() => {
    if (!slot || slot.treeId !== treeId || loading) return;
    const authority = readAuthority();
    const step = authority.tree?.nodesById.get(slot.draft.stepId);
    if (slot.mode === 'retained') {
      if (!slot.returnToken || !authority.ready) return;
      if (!authority.editable || !step) { host.refuseReturn(slot.token); return; }
      if (slot.draft.stepId !== stepId) return;
      host.adopt(slot.token, slot.returnToken);
      return;
    }
    if (!authority.editable || (authority.ready && !step)) {
      if (!slot.unavailable) { host.store.update(slot.token, { unavailable: true }); host.event('unavailable'); }
      return;
    }
    if (!authority.ready || slot.unavailable) return;
    const next = slot.draft.reconcile(authority.tree);
    if (next !== slot.draft) {
      host.change(slot.token, next, display(next.field, next.draftValue));
      host.event('selection_updated');
    }
  }, [host?.store, slot, tree, owner, loading, stepId, authority.ready, authority.editable]);
  if (!host) return null;
  const step = draft && authority.tree?.nodesById.get(draft.stepId);
  const unavailable = Boolean(active && (active.unavailable || !authority.editable || (authority.ready && !step)));
  const currentValue = step && draft ? fieldValue(step, draft.field) : null;
  const conflict = draft && authority.ready && !unavailable && !sameFieldValue(draft.field, currentValue, draft.baselineValue);
  const problem = failure && active && failure.token === active.token && failure.revision === draft.draftRevision ? failure : null;
  const change = (value) => {
    if (!active || unavailable || host.store.getSnapshot()?.token !== active.token) return;
    const next = draft.withValue(value);
    host.change(active.token, next, display(next.field, next.draftValue));
    if (['color', 'prerequisites'].includes(draft.field)) host.event('change');
  };
  // `restore` returns focus to the field's launcher once saved: not for a field left by a press elsewhere. While the
  // field's value has changed elsewhere, only `anyway`, the notice's Save anyway, replaces it: any other way out keeps
  // the field open with its draft and answers 'held', for the field to show the notice.
  const save = ({ restore = true, anyway = false } = {}) => {
    const held = host.store.getSnapshot();
    if (!held || held.token !== active?.token || held.draft !== draft) return;
    const authority = readAuthority();
    if (!authority.editable || held.unavailable || (authority.ready && !authority.tree?.nodesById.has(draft.stepId))) {
      host.store.update(held.token, { unavailable: true });
      host.event('unavailable');
      return;
    }
    if (!authority.ready || authority.savingBlocked) return;
    const changedElsewhere = conflict || problem?.kind === 'conflict';
    if (changedElsewhere && !anyway) return 'held';
    let request;
    try { request = draft.request(changedElsewhere ? currentValue : draft.baselineValue); }
    catch { setFailure({ token: held.token, revision: draft.draftRevision, kind: 'name' }); host.event('invalid'); host.input.current?.focus(); return; }
    if (sameFieldValue(draft.field, request.value, draft.baselineValue)) {
      host.event('unchanged'); host.finish(held.token, { restore }); return;
    }
    if (problem?.kind === 'save') host.event('retry');
    const result = acts.edit(request);
    if (!request.matches(host.store.getSnapshot()?.draft)) return;
    if (result.ok) { host.event('saved'); host.finish(held.token, { restore }); return; }
    if (result.reason === 'unavailable') { host.store.update(held.token, { unavailable: true }); host.event('unavailable'); return; }
    if (result.reason === 'conflict') { setFailure({ token: held.token, revision: draft.draftRevision, kind: 'conflict' }); return 'held'; }
    if (result.reason === 'stale') return;
    setFailure({ token: held.token, revision: draft.draftRevision, kind: 'save' });
    host.event('failed');
  };
  const loadLatest = () => {
    const authority = readAuthority();
    const latestStep = authority.tree?.nodesById.get(draft.stepId);
    if (!authority.ready || !authority.editable || !latestStep || host.store.getSnapshot()?.token !== active.token) return;
    const next = draft.loadLatest(latestStep);
    host.change(active.token, next, display(next.field, next.draftValue));
    host.event('load_latest'); host.input.current?.focus();
  };
  return { host, active, draft, fieldFocus, unavailable, conflict: authority.ready && (conflict || problem?.kind === 'conflict'),
    currentValue,
    problem, display, change, save: () => save(), saveAway: () => save({ restore: false }), saveAnyway: () => save({ anyway: true }), loadLatest,
    legend, tree, completed, savingBlocked: !authority.ready || authority.savingBlocked,
    start: (step, field, element) => host.start(step, field, treeId, element),
  };
}

// A shared field of the open step, edited where it reads, on the one draft the room holds (P.02). The name is a field at
// the title's size: Enter or leaving it saves, Escape restores. The description is its Markdown source in place: Done,
// leaving it, Escape and ⌘↵ all save. The kind is the roadmap's kinds as a menu under the meta line's kind: a choice
// saves. The prerequisites are the picker inside Requires, with its Cancel and Save. While the field's value has changed
// elsewhere, none of these replaces it: the field stays open with its draft and focus goes to the notice, whose Save
// anyway is the one way to replace the latest value, and whose Load latest takes it.
export function InlineField({ editor, field, anchor = null }) {
  const id = useId();
  const root = useRef(null);
  const search = useRef(null);
  const shownConflict = useRef(null);
  const notice = useRef(null);
  const [query, setQuery] = useState('');
  const [chosen, setChosen] = useState(null);
  const { draft, host } = editor;
  const shown = draft?.field === field;
  // Any way out but Save anyway: a save, or the notice in focus where the value changed elsewhere.
  const finish = (how) => {
    if ((how === 'away' ? editor.saveAway() : editor.save()) === 'held') requestAnimationFrame(() => notice.current?.focus());
  };
  const leaveName = useLeaving(root, () => { if (shown && field === 'label') finish('away'); });
  useLayoutEffect(() => {
    if (!shown) return;
    editor.fieldFocus.current = null;
    // The field's own input, else the kind it holds in the kinds menu, else the menu's first row or the picker's first control.
    const element = root.current?.querySelector('input, textarea') ?? root.current?.querySelector('[role="menuitemradio"][aria-checked="true"]')
      ?? root.current?.querySelector('[role="menuitemradio"], button');
    host.input.current = element;
    element?.focus({ preventScroll: true });
    const container = root.current;
    return () => {
      const focused = document.activeElement;
      if (container?.contains(focused) && host.store.getSnapshot()?.token === editor.active.token)
        editor.fieldFocus.current = { token: editor.active.token, start: focused.selectionStart, end: focused.selectionEnd, direction: focused.selectionDirection };
      if (container?.contains(host.input.current)) host.input.current = null;
    };
  }, [shown, draft?.editId]);
  useEffect(() => {
    if (!shown || !editor.conflict) { shownConflict.current = null; return; }
    const previous = shownConflict.current;
    if (previous?.editId === draft.editId && sameFieldValue(field, previous.value, editor.currentValue)) return;
    shownConflict.current = { editId: draft.editId, value: editor.currentValue };
    host.event('conflict');
  }, [shown, editor.conflict, editor.currentValue, draft?.editId]);
  // The kinds menu closes unchanged on a press outside it and its kind.
  useEffect(() => {
    if (!shown || field !== 'color') return undefined;
    const away = (event) => {
      if (root.current?.contains(event.target) || anchor?.current?.contains(event.target)) return;
      host.cancel();
    };
    document.addEventListener('pointerdown', away, true);
    return () => document.removeEventListener('pointerdown', away, true);
  }, [shown, field]);
  // A kind chosen from the menu saves once the draft holds it.
  useEffect(() => {
    if (shown && chosen !== null && draft.draftValue === chosen) {
      setChosen(null);
      finish('key');
    }
  }, [shown, chosen, draft?.draftValue]);
  if (!shown) return null;
  const notices = <>
    {editor.problem?.kind === 'name' && <p id={`${id}-error`} className="st-inline-problem" role="alert">{t('roadmap.inline.nameRequired')}</p>}
    {editor.problem?.kind === 'save' && <p className="st-inline-problem" role="alert">{t('roadmap.inline.saveFailed')}</p>}
    {editor.conflict && <div ref={notice} tabIndex={-1} className="st-inline-notice" role="status"><strong>{t('roadmap.inline.changed')}</strong><p>{t('roadmap.inline.conflict')}</p>
      <p>{t('roadmap.inline.latest', { value: editor.display(field, editor.currentValue) || t('roadmap.inline.emptyValue') })}</p>
      <div className="st-inline-notice-actions"><Button variant="secondary" size="sm" onClick={editor.loadLatest}>{t('roadmap.inline.loadLatest')}</Button>
        <Button variant="secondary" size="sm" onClick={editor.saveAnyway} disabled={editor.savingBlocked}>{t('roadmap.inline.saveAnyway')}</Button></div></div>}
  </>;
  const escape = (event) => {
    if (event.key !== 'Escape' || event.defaultPrevented) return;
    event.preventDefault(); event.stopPropagation(); host.cancel();
  };
  const remember = (event) => {
    if (event.target.matches('input, textarea, [role="menuitemradio"], [role="checkbox"]')) host.input.current = event.target;
  };

  if (field === 'description') {
    return <div ref={root} className="st-inline-field st-inline-field--description" onFocusCapture={remember}>
      <SourceField value={draft.draftValue} label={fieldLabel(field)} onChange={editor.change}
        onFinish={finish}>{notices}</SourceField>
    </div>;
  }
  if (field === 'label') {
    return <div ref={root} className="st-inline-field st-inline-field--label" onFocusCapture={remember} onKeyDown={escape} onBlur={leaveName}>
      <form onSubmit={(event) => { event.preventDefault(); finish('key'); }}>
        <input id={id} className="st-inline-title" value={draft.draftValue} autoComplete="off" aria-label={fieldLabel(field)} aria-invalid={editor.problem?.kind === 'name'}
          aria-describedby={editor.problem?.kind === 'name' ? `${id}-error` : undefined} onChange={(event) => editor.change(event.target.value)} />
      </form>
      {notices}
    </div>;
  }
  if (field === 'color') {
    const kinds = kindChoices(editor.legend);
    return <div ref={root} className="st-inline-field st-inline-field--color" onFocusCapture={remember}
      onKeyDown={(event) => handleMenuKey(event, { root: root.current, selector: '[role="menuitemradio"]', onEscape: host.cancel, onTab: host.cancel })}
      onBlur={(event) => { if (event.relatedTarget && !root.current?.contains(event.relatedTarget) && event.relatedTarget !== anchor?.current) host.cancel(); }}>
      <div role="menu" aria-label={fieldLabel(field)}>
        {kinds.map((kind) => <button key={kind.hue} type="button" role="menuitemradio" aria-checked={draft.draftValue === kind.hue}
          className="st-step-menu-item" onClick={() => {
            if (draft.draftValue === kind.hue) { finish('key'); return; }
            setChosen(kind.hue);
            editor.change(kind.hue);
          }}>
          <i className="st-step-meta-kind-dot" style={{ background: hueOf(kind.hue).base }} aria-hidden />
          <span>{kind.label}</span>
          {draft.draftValue === kind.hue && <Check size={16} aria-hidden />}
        </button>)}
      </div>
      {notices}
    </div>;
  }
  const choices = new PrerequisiteChoices(editor.tree, editor.completed, { selected: draft.draftValue, query, editing: draft.stepId, limit: Infinity });
  return <div ref={root} className="st-inline-field st-inline-field--prerequisites" onFocusCapture={remember} onKeyDown={escape}>
    <p className="st-inline-prerequisite-intro">{t('roadmap.inline.choosePrerequisites')}</p>
    <PickerSearch inputRef={search} label={t('roadmap.inline.findStep')} value={query} onChange={setQuery} onClear={() => { setQuery(''); search.current.focus(); }} />
    <div className="st-inline-prerequisite-list">{choices.rows.map((row) => <button key={row.id} className="st-inline-prerequisite" type="button" role="checkbox" aria-checked={row.selected}
      onClick={() => editor.change(choices.toggle(row.id).selectedIds)}><span className="st-inline-check">{row.selected && <Check size={16} aria-hidden />}</span><span><strong>{row.label}</strong><small>{row.state}</small></span></button>)}</div>
    {draft.selectionUpdated && <div className="st-inline-notice" role="status"><strong>{t('roadmap.inline.selectionUpdated')}</strong><p>{t('roadmap.inline.selectionBody')}</p></div>}
    {notices}
    <div className="st-inline-actions">
      <Button variant="secondary" size="sm" onClick={host.cancel}>{t('roadmap.inline.cancel')}</Button>
      <Button size="sm" onClick={editor.conflict ? editor.saveAnyway : editor.save} disabled={editor.savingBlocked}>{editor.conflict ? t('roadmap.inline.saveAnyway') : t('roadmap.inline.save')}</Button>
    </div>
  </div>;
}

export function UnavailableStepDraft({ editor, phone, onClose }) {
  const field = useRef(null);
  const layer = useRef(null);
  const viewport = useComposerViewport(phone, layer);
  useLayoutEffect(() => {
    const element = field.current;
    const previous = editor.fieldFocus.current;
    editor.fieldFocus.current = null;
    editor.host.input.current = element;
    if (previous?.token === editor.active.token && editor.host.store.getSnapshot()?.token === editor.active.token
      && document.activeElement === document.body && !element.closest('[inert]')) {
      element.focus({ preventScroll: true });
      if (['label', 'description'].includes(editor.draft.field) && previous.start != null)
        element.setSelectionRange(previous.start, previous.end, previous.direction);
    }
    return () => { if (editor.host.input.current === element) editor.host.input.current = null; };
  }, [editor.draft.editId]);
  return <section ref={layer} style={viewport.style} className="st-board-step-layer st-unavailable-draft" aria-label={t('roadmap.draft.title')} onKeyDown={(event) => {
    if (event.key !== 'Escape' || event.defaultPrevented || event.currentTarget.closest('[inert]')) return;
    event.preventDefault(); event.stopPropagation(); onClose();
  }}>
    <header><h2>{t('roadmap.draft.title')}</h2><Button variant="secondary" onClick={onClose}>{t('roadmap.draft.close')}</Button></header>
    <div className="st-draft-recovery-body"><strong className="st-draft-meta">{t('roadmap.draft.fieldStatus', { field: fieldLabel(editor.draft.field) })}</strong>
      <p>{t('roadmap.inline.unavailable')}</p><textarea ref={field} readOnly aria-label={fieldLabel(editor.draft.field)} value={editor.active.displayValue} />
      {editor.host.copyState === 'failed' && <><p role="status">{t('roadmap.draft.copyFailed')}</p><Button variant="secondary" onClick={() => { field.current.focus(); field.current.select(); track('roadmap_step_draft', { step: 'select' }); }}>{t('roadmap.draft.select')}</Button></>}
      {editor.host.copyState === 'copied' && <p role="status">{t('roadmap.draft.copied')}</p>}
      <strong className="st-draft-meta">{t('roadmap.draft.reloadNotice')}</strong></div>
    <footer><Button variant="secondary" onClick={onClose}>{t('roadmap.draft.close')}</Button><Button disabled={editor.host.copyState === 'pending'} onClick={editor.host.copy}>{editor.host.copyState === 'failed' ? t('roadmap.draft.tryAgain') : t('roadmap.draft.copy')}</Button></footer>
  </section>;
}
