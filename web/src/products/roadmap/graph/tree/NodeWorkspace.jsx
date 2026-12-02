import React, { useEffect, useRef, useState } from 'react';
import { Icon } from '../../../../design-system/Icon.jsx';
import { track } from '../../../../telemetry/beacon.js';
import { Checklist } from './Checklist.jsx';
import { WORKSPACE } from '../../copy.js';
import { SAFE_URL } from '../../domain/roadmapRules.js';
import { Markdown } from '../../markdown/Markdown.jsx';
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

function renderInline(text, key, sourceStart = null) {
  const nodes = [];
  let rest = text;
  let offset = sourceStart;
  let seq = 0;
  const plain = (value, start, tokenKey) => {
    if (start === null) return value;
    return <span key={tokenKey} data-note-text={start}>{value}</span>;
  };
  while (rest.length > 0) {
    const link = rest.match(/\[([^\]]+)\]\(([^)\s]+)\)/);
    const bold = rest.match(/\*\*([^*]+)\*\*/);
    const italic = rest.match(/\*([^*]+)\*/);
    const candidates = [
      link && { kind: 'link', at: link.index, match: link },
      bold && { kind: 'bold', at: bold.index, match: bold },
      italic && { kind: 'italic', at: italic.index, match: italic },
    ].filter(Boolean);
    if (candidates.length === 0) {
      nodes.push(plain(rest, offset, `${key}-tail`));
      break;
    }
    const next = candidates.reduce((best, one) => (one.at < best.at ? one : best));
    if (next.at > 0) nodes.push(plain(rest.slice(0, next.at), offset, `${key}-text${seq}`));
    const [whole, inner, url] = next.match;
    const k = `${key}-${seq++}`;
    const start = offset === null ? null : offset + next.at;
    const end = start === null ? null : start + whole.length;
    const markerLength = next.kind === 'bold' ? 2 : 1;
    const source = start === null ? {} : {
      'data-note-start': start,
      'data-note-end': end,
      'data-note-content-start': start + markerLength,
      'data-note-content-end': start + markerLength + inner.length,
    };
    if (next.kind === 'link') {
      const content = plain(inner, start === null ? null : start + 1, `${k}-label`);
      if (SAFE_URL.test(url)) {
        nodes.push(
          <a key={k} {...source} href={url} target="_blank" rel="noopener noreferrer" onClick={(event) => event.stopPropagation()}>
            {content}
          </a>,
        );
      } else if (start !== null) {
        nodes.push(<span key={k} {...source}>{content}</span>);
      } else {
        nodes.push(inner);
      }
    } else if (next.kind === 'bold') {
      nodes.push(<strong key={k} {...source}>{renderInline(inner, k, start === null ? null : start + 2)}</strong>);
    } else {
      nodes.push(<em key={k} {...source}>{renderInline(inner, k, start === null ? null : start + 1)}</em>);
    }
    const consumed = next.at + whole.length;
    rest = rest.slice(consumed);
    if (offset !== null) offset += consumed;
  }
  return nodes;
}

// The step page's note editor (step/StepWorkspace.jsx) reads its note in this dialect: **bold**, *italic*, [text](url) and
// "- " lists, with a source map for its contentEditable. A link's href is kept to the addresses SAFE_URL allows.
export function renderMarkdown(md, { sourceMap = false } = {}) {
  const blocks = [];
  let list = null;
  let para = null;
  let offset = 0;
  const flushPara = () => {
    if (!para) return;
    blocks.push(<p key={`p${blocks.length}`}>{para}</p>);
    para = null;
  };
  const flushList = () => {
    if (!list) return;
    blocks.push(<ul key={`u${blocks.length}`}>{list}</ul>);
    list = null;
  };
  md.split('\n').forEach((line, index) => {
    const start = offset;
    offset += line.length + 1;
    const source = sourceMap ? { 'data-note-start': start, 'data-note-end': start + line.length } : {};
    const bullet = line.match(/^\s*-\s+(.*)$/);
    if (bullet) {
      flushPara();
      if (!list) list = [];
      const contentStart = start + line.length - bullet[1].length;
      const marker = sourceMap ? { 'data-note-marker': start + line.indexOf('-') } : {};
      list.push(
        <li key={index} {...source} {...marker}>
          {renderInline(bullet[1], `l${index}`, sourceMap ? contentStart : null)}
        </li>,
      );
      return;
    }
    if (sourceMap) {
      flushList();
      blocks.push(
        <p key={`p${index}`} {...source}>
          {line ? renderInline(line, `t${index}`, start) : <br data-note-placeholder="" />}
        </p>,
      );
      return;
    }
    if (line.trim() === '') {
      flushPara();
      flushList();
      return;
    }
    flushList();
    if (!para) para = [];
    if (para.length > 0) para.push(<br key={`b${index}`} />);
    para.push(<React.Fragment key={index}>{renderInline(line, `t${index}`)}</React.Fragment>);
  });
  flushPara();
  flushList();
  return blocks;
}

const ADD_CHOICES = [
  { kind: 'subtask', label: WORKSPACE.subtask, icon: 'clipboard-check' },
  { kind: 'note', label: WORKSPACE.note, icon: 'pencil' },
  { kind: 'link', label: t('roadmap.workspace.link'), icon: 'external-link' },
];

const workspaceEvent = (action) => track('roadmap_board_workspace', { action, surface: 'dock' });

export function NodeWorkspace({ nodeId, workspace, hue, onAddSubtask, onToggleSubtask, onEditSubtask, onDeleteSubtask, onSetNote, onAddLink, onDeleteLink }) {
  const subtasks = workspace?.subtasks ?? [];
  const note = workspace?.note ?? '';
  const links = workspace?.links ?? [];

  const [menuOpen, setMenuOpen] = useState(false);
  const [checklistBootstrap, setChecklistBootstrap] = useState(false);
  const [noteEditing, setNoteEditing] = useState(false);
  const [noteDraft, setNoteDraft] = useState('');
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
    if (kind === 'note') { setNoteDraft(''); setNoteEditing(true); }
    if (kind === 'link') setLinkAdding(true);
  };

  const commitNote = () => {
    const markdown = noteDraft.trim();
    setNoteEditing(false);
    if (markdown === note) return;
    workspaceEvent('noteSave');
    onSetNote(nodeId, markdown);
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
              value={noteDraft}
              placeholder={t('roadmap.workspace.notePlaceholder')}
              onChange={(event) => setNoteDraft(event.target.value)}
              onBlur={commitNote}
              onKeyDown={(event) => {
                event.stopPropagation();
                if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) { event.preventDefault(); commitNote(); }
                if (event.key === 'Escape') { event.preventDefault(); setNoteEditing(false); }
              }}
            />
          ) : (
            <div className="st-note-body" onClick={(event) => {
              if (event.target.closest('a, button')) return;
              setNoteDraft(note);
              setNoteEditing(true);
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
