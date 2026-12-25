import React, { useEffect, useRef, useState } from 'react';
import { Icon } from '../../../../design-system/Icon.jsx';
import { track } from '../../../../telemetry/beacon.js';
import { Checklist } from './Checklist.jsx';
import { WORKSPACE } from '../../copy.js';
import { Markdown } from '../../markdown/Markdown.jsx';
import { useNoteField } from '../../step/useNoteField.js';
import { t } from '../../i18n/index.js';

export function LinkRow({ url, title, domain, onDelete }) {
  const host = domain || url.replace(/^\w+:\/\//, '').replace(/[/?#].*$/, '');
  return (
    <div className="st-link-row">
      <a className="st-link-open" href={url} target="_blank" rel="noopener noreferrer">
        <span className="st-link-tile">{(host.charAt(0) || '?').toUpperCase()}</span>
        <span className="st-link-main">
          <span className="st-link-title">{title || host}</span>
          <span className="st-link-domain">{host}</span>
        </span>
        <span className="st-link-go"><Icon name="external-link" size={14} /></span>
      </a>
      {onDelete && (
        <button type="button" className="st-link-del" aria-label={WORKSPACE.removeLink} onClick={onDelete}>
          <Icon name="x" size={13} />
        </button>
      )}
    </div>
  );
}

const ADD_CHOICES = [
  { kind: 'subtask', label: WORKSPACE.subtask, icon: 'clipboard-check' },
  { kind: 'note', label: WORKSPACE.note, icon: 'pencil' },
  { kind: 'link', label: t('roadmap.workspace.link'), icon: 'external-link' },
];

const workspaceEvent = (action) => track('roadmap_board_workspace', { action, surface: 'dock' });

export function NodeWorkspace({ nodeId, workspace, hue, onAddSubtask, onToggleSubtask, onEditSubtask, onDeleteSubtask, onSetNote, onAddLink, onDeleteLink }) {
  const subtasks = workspace?.subtasks ?? [];
  const links = workspace?.links ?? [];

  const [menuOpen, setMenuOpen] = useState(false);
  const [checklistBootstrap, setChecklistBootstrap] = useState(false);
  const field = useNoteField(workspace?.note ?? '', (written) => onSetNote(nodeId, written));
  const { note } = field;
  const noteEditing = field.text !== null;
  const [linkAdding, setLinkAdding] = useState(false);
  const [linkDraft, setLinkDraft] = useState('');
  const addRef = useRef(null);

  useEffect(() => {
    if (!menuOpen) return;
    const onDown = (event) => { if (!addRef.current?.contains(event.target)) setMenuOpen(false); };
    document.addEventListener('pointerdown', onDown);
    return () => document.removeEventListener('pointerdown', onDown);
  }, [menuOpen]);

  const checklistVisible = subtasks.length > 0 || checklistBootstrap;
  const noteVisible = note !== '' || noteEditing;
  const linksVisible = links.length > 0 || linkAdding;

  const missing = ADD_CHOICES.filter((choice) => {
    if (choice.kind === 'subtask') return subtasks.length === 0 && !checklistBootstrap;
    if (choice.kind === 'note') return note === '' && !noteEditing;
    return links.length === 0 && !linkAdding;
  });

  const choose = (kind) => {
    setMenuOpen(false);
    if (kind === 'subtask') setChecklistBootstrap(true);
    if (kind === 'note') field.open();
    if (kind === 'link') setLinkAdding(true);
  };

  // A note left open as the dock turns to another step keeps what was written, as leaving its field does.
  const pendingNote = useRef(null);
  pendingNote.current = field.changed ? () => {
    workspaceEvent('noteSave');
    field.save();
  } : null;
  useEffect(() => () => pendingNote.current?.(), []);
  const commitNote = () => {
    pendingNote.current?.();
    pendingNote.current = null;
    field.close();
  };

  const commitLink = () => {
    const raw = linkDraft.trim();
    if (raw !== '') {
      workspaceEvent('linkAdd');
      onAddLink(nodeId, raw);
    }
    setLinkDraft('');
  };
  const blurLink = () => {
    commitLink();
    setLinkAdding(false);
  };

  return (
    <>
      {checklistVisible && (
        <Checklist
          items={subtasks}
          hue={hue}
          autoStartAdd={checklistBootstrap}
          onToggle={(id) => { workspaceEvent('subtaskToggle'); onToggleSubtask(nodeId, id); }}
          onEdit={(id, label) => { workspaceEvent('subtaskEdit'); onEditSubtask(nodeId, id, label); }}
          onDelete={(id) => { workspaceEvent('subtaskDelete'); onDeleteSubtask(nodeId, id); }}
          onAdd={(label) => { workspaceEvent('subtaskAdd'); onAddSubtask(nodeId, label); }}
          onClose={() => setChecklistBootstrap(false)}
        />
      )}

      {noteVisible && (
        <div>
          <div className="st-step-heading">{WORKSPACE.note}</div>
          {noteEditing ? (
            <textarea
              autoFocus
              className="st-note-edit"
              value={field.text}
              placeholder={t('roadmap.workspace.notePlaceholder')}
              onChange={(event) => field.write(event.target.value)}
              onBlur={commitNote}
              onKeyDown={(event) => {
                event.stopPropagation();
                if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) { event.preventDefault(); commitNote(); }
                if (event.key === 'Escape') { event.preventDefault(); field.close(); }
              }}
            />
          ) : (
            <div className="st-note-body" onClick={(event) => {
              if (event.target.closest('a, button')) return;
              field.open();
            }}>
              <Markdown source={note} />
            </div>
          )}
        </div>
      )}

      {linksVisible && (
        <div>
          <div className="st-step-heading">{t('roadmap.workspace.links')}</div>
          <div className="st-links">
            {links.map((link) => (
              <LinkRow key={link.id} url={link.url} title={link.title} domain={link.domain} onDelete={() => { workspaceEvent('linkDelete'); onDeleteLink(nodeId, link.id); }} />
            ))}
            <div className="st-link-add">
              <input
                autoFocus={linkAdding}
                className="st-link-input"
                value={linkDraft}
                placeholder={t('roadmap.workspace.linkPlaceholder')}
                onChange={(event) => setLinkDraft(event.target.value)}
                onBlur={blurLink}
                onKeyDown={(event) => {
                  event.stopPropagation();
                  if (event.key === 'Enter') { event.preventDefault(); commitLink(); }
                  if (event.key === 'Escape') { event.preventDefault(); setLinkAdding(false); setLinkDraft(''); }
                }}
              />
            </div>
          </div>
        </div>
      )}

      {missing.length > 0 && (
        <div className="st-ws-add" ref={addRef}>
          <button
            type="button"
            className="st-ws-add-btn"
            aria-haspopup="menu"
            aria-expanded={menuOpen}
            onClick={() => setMenuOpen((open) => !open)}
          >
            <Icon name="plus" size={14} />
            {t('roadmap.workspace.addToStep')}
          </button>
          {menuOpen && (
            <div className="st-ws-add-menu" role="menu">
              {missing.map((choice) => (
                <button
                  key={choice.kind}
                  type="button"
                  role="menuitem"
                  className="st-ws-add-item"
                  onClick={() => choose(choice.kind)}
                >
                  <span className="st-ws-add-ico"><Icon name={choice.icon} size={15} /></span>
                  {choice.label}
                </button>
              ))}
            </div>
          )}
        </div>
      )}
    </>
  );
}
