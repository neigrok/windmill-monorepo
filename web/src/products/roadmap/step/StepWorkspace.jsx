// The owner's private layer on one step, under one Only you mark after the shared text (P.01): the subtasks as a
// checklist, the note read and edited in place like the description, and the personal links. With nothing private it is
// three quiet Add rows. Readers never receive these records.

import React, { useContext, useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { Check, ExternalLink, Link, Lock, Pencil, Plus, X } from 'lucide-react';
import { Button } from '../../../design-system';
import { track } from '../../../telemetry/beacon.js';
import { SAFE_URL } from '../domain/roadmapRules.js';
import { t } from '../i18n/index.js';
import { DetailFocusContext } from './composerFocus.js';
import { SourceField } from './SourceField.jsx';
import { useStepDraft } from './StepDraftProvider.jsx';
import { Markdown } from '../markdown/Markdown.jsx';
import { WORKSPACE, WORKSPACE_EMPTY, LINK_EDITOR } from '../copy.js';
import './workspace.css';

const workspaceEvent = (action) => track('roadmap_board_workspace', { action });

// `writable()` answers whether the owner may still write as a write is made; `stepLinks` opens a `?step=` link in the note
// as the description's do; `onEditing(open)` says while the note's source is open; `onEditNote` that it opened;
// `onChecked(item)` that a subtask was checked, with the item as it stood.
export function StepWorkspace({ nodeId, workspace, actions, writable, stepLinks, onEditing, onEditNote, onChecked }) {
  const subtasks = workspace?.subtasks ?? [];
  const note = workspace?.note ?? '';
  const links = (workspace?.links ?? []).filter((link) => SAFE_URL.test(link.url));
  const headingId = useId();
  const focus = useContext(DetailFocusContext);
  // The note as it stood when its source opened: only a change of that is saved, never an untouched source over a newer note.
  const [noteDraft, setNoteDraft] = useState(null);
  const noteOpened = useRef(null);
  const [noted, setNoted] = useState(false);
  const [addingTask, setAddingTask] = useState(false);
  const [taskDraft, setTaskDraft] = useState('');
  const [addingLink, setAddingLink] = useState(false);
  const noteOpener = useRef(null);
  const taskOpener = useRef(null);
  const linkOpener = useRef(null);
  const taskInput = useRef(null);
  const section = useRef(null);
  // A row removed hands focus to the next row's ×, or else to its list's Add row, once the list stands without it.
  const removed = useRef(null);
  const remove = (list, rows, id, write) => {
    const at = rows.findIndex((row) => row.id === id);
    removed.current = { list, next: rows[at + 1]?.id ?? null };
    write();
  };
  useEffect(() => {
    const handed = removed.current;
    if (!handed) return;
    removed.current = null;
    const next = handed.next === null ? null : section.current?.querySelector(`[data-${handed.list}="${CSS.escape(handed.next)}"] .st-step-row-remove`);
    (next ?? (handed.list === 'subtask' ? taskOpener : linkOpener).current)?.focus({ preventScroll: true });
  }, [subtasks, links]);

  // A note left open as the page leaves keeps what was written, as a press away from it would.
  const pending = useRef(null);
  pending.current = noteDraft !== null && noteDraft !== noteOpened.current ? () => {
    if (!writable()) return;
    actions.onSetNote(nodeId, noteDraft);
    workspaceEvent('noteSave');
  } : null;
  useEffect(() => () => pending.current?.(), []);
  // A note written and still open is asked about as the page or the document leaves, as the description's draft is: Keep
  // editing returns to it, Discard drops what was written.
  const drafts = useStepDraft();
  const noteField = useRef(null);
  const noteOpen = noteDraft !== null;
  useLayoutEffect(() => {
    if (!noteOpen || !drafts) return undefined;
    return drafts.holdDraft({
      dirty: () => pending.current !== null,
      discard: () => {
        pending.current = null;
        setNoteDraft(null);
        onEditing(false);
      },
      focus: () => noteField.current?.focus(),
      event: (step) => workspaceEvent({ guard: 'noteGuard', keep: 'noteKeep', discard: 'noteDiscard' }[step]),
    });
  }, [noteOpen, drafts]);
  useEffect(() => { if (addingTask) taskInput.current?.focus(); }, [addingTask]);

  const openNote = () => {
    noteOpened.current = note;
    setNoteDraft(note);
    onEditing(true);
    onEditNote();
  };
  const finishNote = (how) => {
    pending.current?.();
    pending.current = null;
    setNoteDraft(null);
    setNoted(true);
    onEditing(false);
    if (how !== 'away') focus?.restore(noteOpener);
  };
  const closeTask = () => {
    setAddingTask(false);
    setTaskDraft('');
    focus?.restore(taskOpener);
  };
  const commitTask = () => {
    const label = taskDraft.trim();
    if (!label) {
      closeTask();
      return;
    }
    actions.onAddSubtask(nodeId, label);
    workspaceEvent('subtaskAdd');
    setTaskDraft('');
  };
  const closeLink = () => {
    setAddingLink(false);
    focus?.restore(linkOpener);
  };

  return (
    <section ref={section} className="st-step-private" aria-labelledby={headingId}>
      <h3 id={headingId} className="st-step-private-mark"><Lock size={16} aria-hidden />{t('roadmap.step.onlyYou')}</h3>
      {subtasks.length > 0 && (
        <ul className="st-step-checklist" aria-label={WORKSPACE.subtasks}>
          {subtasks.map((item) => (
            <li key={item.id} data-subtask={item.id} className={`st-step-check${item.done ? ' is-done' : ''}`}>
              <label>
                <input type="checkbox" checked={item.done} onChange={() => {
                  actions.onToggleSubtask(nodeId, item.id);
                  workspaceEvent('subtaskToggle');
                  onChecked(item);
                }} />
                <span className="st-step-check-box" aria-hidden>{item.done && <Check size={14} strokeWidth={2.5} />}</span>
                <span className="st-step-check-label">{item.label}</span>
              </label>
              <button type="button" className="st-step-row-remove" aria-label={WORKSPACE.removeSubtask} onClick={() => remove('subtask', subtasks, item.id, () => {
                actions.onDeleteSubtask(nodeId, item.id);
                workspaceEvent('subtaskDelete');
              })}><X size={16} aria-hidden /></button>
            </li>
          ))}
        </ul>
      )}
      {addingTask ? (
        <form className="st-step-add-field" onSubmit={(event) => {
          event.preventDefault();
          commitTask();
        }}>
          <input ref={taskInput} aria-label={WORKSPACE.addSubtask} value={taskDraft} onChange={(event) => setTaskDraft(event.target.value)}
            onBlur={(event) => { if (!event.currentTarget.form.contains(event.relatedTarget) && taskDraft.trim() === '') closeTask(); }}
            onKeyDown={(event) => {
              if (event.key !== 'Escape') return;
              event.preventDefault();
              event.stopPropagation();
              closeTask();
            }} />
        </form>
      ) : <AddRow opener={taskOpener} label={WORKSPACE.addSubtask} onClick={() => setAddingTask(true)} />}

      {noteDraft !== null && (
        <div className="st-step-note">
          <SourceField value={noteDraft} label={WORKSPACE.note} onChange={setNoteDraft} onFinish={finishNote} inputRef={noteField} />
        </div>
      )}
      {noteDraft === null && note && (
        <div className={`st-step-note st-step-editable${noted ? ' st-step-fade' : ''}`} onClick={(event) => {
          if (event.target.closest('a, button') || !window.getSelection()?.isCollapsed) return;
          openNote();
        }}>
          <Markdown source={note} className="st-step-note-text" step={stepLinks} />
          <button ref={noteOpener} type="button" className="st-step-pencil" aria-label={t('roadmap.step.editNote')} onClick={openNote}><Pencil size={16} aria-hidden /></button>
        </div>
      )}
      {noteDraft === null && !note && <AddRow opener={noteOpener} label={WORKSPACE_EMPTY.addNote} onClick={openNote} />}

      {links.length > 0 && (
        <ul className="st-step-links" aria-label={WORKSPACE.personalLinks}>
          {links.map((link) => (
            <li key={link.id} data-link={link.id} className="st-step-link-row">
              <LinkRow url={link.url} label={link.title} />
              <button type="button" className="st-step-row-remove" aria-label={WORKSPACE.removeLink} onClick={() => remove('link', links, link.id, () => {
                actions.onDeleteLink(nodeId, link.id);
                workspaceEvent('linkDelete');
              })}><X size={16} aria-hidden /></button>
            </li>
          ))}
        </ul>
      )}
      {addingLink ? (
        <LinkEditor onCancel={closeLink} onApply={({ text, url }) => {
          actions.onAddLink(nodeId, { url, title: text });
          workspaceEvent('linkAdd');
          closeLink();
        }} />
      ) : <AddRow opener={linkOpener} label={WORKSPACE.addLink} onClick={() => setAddingLink(true)} />}
    </section>
  );
}

// A link of the step's, shared or the owner's own: it opens in a new tab, and only a SAFE_URL address reaches it.
export function LinkRow({ url, label }) {
  return (
    <a className="st-step-link" href={url} target="_blank" rel="noopener noreferrer">
      <Link size={16} aria-hidden />
      <span className="st-step-link-label">{label || url}</span>
      <ExternalLink size={16} aria-hidden />
    </a>
  );
}

// The quiet way to add one more of something, or to change it, at the end of its list. `field` names the shared field
// it opens, which the draft returns focus to.
export function AddRow({ opener, label, onClick, icon: Glyph = Plus, field }) {
  return (
    <button ref={opener} type="button" className="st-step-add" data-step-field={field} onClick={onClick}>
      <Glyph size={16} aria-hidden />{label}
    </button>
  );
}

function LinkEditor({ onApply, onCancel }) {
  const [label, setLabel] = useState('');
  const [url, setUrl] = useState('');
  const box = useRef(null);
  const textId = useId();
  const urlId = useId();
  useEffect(() => {
    box.current.querySelector('input[type="url"]').focus();
  }, []);
  let valid = false;
  try {
    valid = ['http:', 'https:'].includes(new URL(url.trim()).protocol);
  } catch {
    valid = false;
  }
  return (
    <form
      ref={box}
      className="st-step-link-editor"
      aria-label={WORKSPACE.addLink}
      onSubmit={(event) => {
        event.preventDefault();
        if (valid) onApply({ text: label.trim(), url: url.trim() });
      }}
      onKeyDown={(event) => {
        if (event.key !== 'Escape') return;
        event.preventDefault();
        event.stopPropagation();
        onCancel();
      }}
    >
      <label htmlFor={urlId}>{LINK_EDITOR.url}</label>
      <input id={urlId} type="url" value={url} placeholder={LINK_EDITOR.urlPlaceholder} onChange={(event) => setUrl(event.target.value)} />
      <label htmlFor={textId}>{LINK_EDITOR.text}</label>
      <input id={textId} value={label} onChange={(event) => setLabel(event.target.value)} />
      <div className="st-step-link-editor-actions">
        <Button variant="secondary" size="sm" onClick={onCancel}>{LINK_EDITOR.cancel}</Button>
        <Button type="submit" size="sm" disabled={!valid}>{LINK_EDITOR.apply}</Button>
      </div>
    </form>
  );
}
