// Rows wear a tag: "on this device" for the roadmaps of the browser's own copy, "synced" for the account's.

import { readNavigation, requestNavigation } from '../../../shell/navigation.js';
import React, { useEffect, useId, useRef, useState } from 'react';
import { Check, ChevronDown, Globe, Plus } from 'lucide-react';
import { Icon } from '../../../design-system';
import { reportUnexpectedFailure } from '../reportFailure.js';
import { track } from '../../../telemetry/beacon.js';
import { hueOf } from '../theme.js';
import { dismissOverlayOutside } from '../board/BoardControls.jsx';
import { ON_DEVICE, ROADMAP_SHEET, formatCount } from '../copy.js';
import { t } from '../i18n/index.js';
import { OpeningGlyph } from '../OpeningMarks.jsx';
import { deleteCost, withoutTree } from './deleteCost.js';
import { HeldDeletion } from './HeldDeletion.js';
import './identity.css';

// Where a row's roadmap lives, as its delete event says it; null for a row the menu does not edit.
function seamOf(tree) {
  if (tree.origin === 'device') return tree.claimed ? null : 'local';
  return tree.origin === 'server' ? 'server' : null;
}

function tagOf(tree) {
  if (!tree.origin) return null;
  return tree.origin === 'device' && !tree.claimed ? ON_DEVICE : t('roadmap.switcher.synced');
}

function agoFrom(updatedAt) {
  if (!updatedAt) return null;
  const then = typeof updatedAt === 'number' ? updatedAt : Date.parse(updatedAt);
  if (Number.isNaN(then)) return null;
  const secs = Math.max(0, Math.round((Date.now() - then) / 1000));
  if (secs < 60) return t('roadmap.ago.justNow');
  const mins = Math.round(secs / 60);
  if (mins < 60) return t('roadmap.ago.minutesShort', { count: mins });
  const hrs = Math.round(mins / 60);
  if (hrs < 24) return t('roadmap.ago.hoursShort', { count: hrs });
  const days = Math.round(hrs / 24);
  return days < 7 ? t('roadmap.ago.daysShort', { count: days }) : t('roadmap.ago.weeksShort', { count: Math.round(days / 7) });
}

// `guide` is the guide's own row (`GuideEntry`'s menu door), drawn last after a hairline; choosing it closes the menu.
export function TreeSwitcher({ current, listTrees, onNew, onRename, onPreviewTitle, onDelete, guide = null }) {
  const [open, setOpen] = useState(false);
  const [trees, setTrees] = useState(null); // null = not loaded; [] = loaded, none
  const [hoverId, setHoverId] = useState(null);
  const [editingId, setEditingId] = useState(null);
  const [draft, setDraft] = useState('');
  const [confirmId, setConfirmId] = useState(null);
  const [flashId, setFlashId] = useState(null);
  const [menuHeight, setMenuHeight] = useState(null);
  const costId = useId();
  const rootRef = useRef(null);
  const triggerRef = useRef(null);
  const menuRef = useRef(null);
  const treesRef = useRef(null);
  const currentRef = useRef(current);
  const deleteRequestsRef = useRef(new Set());
  const rowRefs = useRef(new Map());
  const focusRef = useRef(null);
  const inputRef = useRef(null);
  const editingRef = useRef(null); // mirrors editingId/confirmId for the document-level listeners
  const confirmRef = useRef(null);
  const commitRef = useRef(null);
  const goTimerRef = useRef(null); // an editable row's click waits a beat so a double-click can become the editor
  const swallowRef = useRef(null); // {rowId, at} — a blur-commit eats the one click that caused it
  editingRef.current = editingId;
  confirmRef.current = confirmId;
  currentRef.current = current;

  // Async callbacks share the current registry before React renders its next snapshot.
  const updateTrees = (change) => {
    const next = change(treesRef.current);
    treesRef.current = next;
    setTrees(next);
    return next;
  };

  const cancelDelete = () => {
    focusRef.current = { id: confirmRef.current, action: 'delete' };
    setConfirmId(null);
  };

  useEffect(() => {
    const target = focusRef.current;
    if (!target) return;
    focusRef.current = null;
    const row = rowRefs.current.get(target.id);
    const tree = mergeCurrent(treesRef.current, currentRef.current).find((item) => item.id === target.id);
    const action = target.action && seamOf(tree ?? {}) !== null
      ? row?.querySelector(`[data-switcher-action="${target.action}"]`) : null;
    (action ?? row ?? menuRef.current ?? triggerRef.current)?.focus();
  });

  // Load the registry each time the menu opens; degrades to the current tree alone when it can't answer.
  useEffect(() => {
    if (!open) return undefined;
    let cancelled = false;
    listTrees().then((rows) => { if (!cancelled) updateTrees(() => rows); });
    return () => { cancelled = true; };
  }, [open, listTrees]);

  // The menu ends a window margin above the bottom edge, never shorter than a few rows, and its rows scroll inside it.
  const fitMenu = () => setMenuHeight(Math.max(FEWEST_PX, Math.floor(window.innerHeight - rootRef.current.getBoundingClientRect().bottom - MENU_GAP - WINDOW_MARGIN)));

  useEffect(() => {
    if (!open) return undefined;
    // Clicking away commits an in-flight rename: blur may never fire once the menu unmounts.
    const onDown = (event) => {
      const close = () => {
        if (editingRef.current != null) commitRef.current?.();
        setOpen(false);
        triggerRef.current?.focus();
      };
      dismissOverlayOutside(event, rootRef.current, close);
    };
    const onKey = (e) => {
      if (e.key !== 'Escape') return;
      if (editingRef.current != null) return; // the field's own esc handler restores it
      if (confirmRef.current != null) { cancelDelete(); return; }
      setOpen(false);
      triggerRef.current?.focus();
    };
    document.addEventListener('pointerdown', onDown);
    document.addEventListener('keydown', onKey);
    window.addEventListener('resize', fitMenu);
    return () => {
      document.removeEventListener('pointerdown', onDown);
      document.removeEventListener('keydown', onKey);
      window.removeEventListener('resize', fitMenu);
    };
  }, [open]);

  useEffect(() => {
    if (open) return;
    clearTimeout(goTimerRef.current);
    setEditingId(null);
    setConfirmId(null);
    setHoverId(null);
    setFlashId(null);
  }, [open]);

  useEffect(() => {
    if (editingId != null) inputRef.current?.select(); // the name arrives pre-selected
  }, [editingId]);

  // The gold flash retires on a timer: under prefers-reduced-motion the animation never runs, so
  // animationend alone would leave the class stuck forever.
  useEffect(() => {
    if (flashId == null) return undefined;
    const timer = setTimeout(() => setFlashId(null), 750);
    return () => clearTimeout(timer);
  }, [flashId]);

  useEffect(() => () => clearTimeout(goTimerRef.current), []);

  const rows = mergeCurrent(trees, current);

  const go = (id) => {
    if (!id || id === current?.id) { setOpen(false); return; }
    return requestNavigation({ key: `tree:switch:${id}`, run: (tx) => {
      setOpen(false);
      track('roadmap_sheet', { step: 'switch', door: 'switcher' });
      tx.navigate(`#/app/${id}`);
    } });
  };

  const startEdit = (tree) => {
    clearTimeout(goTimerRef.current); // the click that preceded the pencil/double-click must not still navigate
    setConfirmId(null);
    setDraft(tree.title ?? '');
    setEditingId(tree.id);
  };

  const commitEdit = (returnFocus = false) => {
    const id = editingRef.current;
    if (id == null) return;
    editingRef.current = null; // re-entry guard: blur and outside-close can both land here
    if (returnFocus) focusRef.current = { id, action: 'rename' };
    setEditingId(null);
    const tree = mergeCurrent(treesRef.current, currentRef.current).find((row) => row.id === id);
    const before = tree?.title ?? '';
    const seam = seamOf(tree ?? {});
    if (seam === null) return void onPreviewTitle?.(id, before);
    const next = draft.trim();
    if (!next) {
      setFlashId(id); // an empty commit keeps the old name
      onPreviewTitle?.(id, before);
      return;
    }
    if (next === before.trim()) return void onPreviewTitle?.(id, before);
    updateTrees((prev) => (Array.isArray(prev) ? prev.map((r) => (r.id === id ? { ...r, title: next } : r)) : prev));
    new Promise((resolve) => resolve(onRename?.(id, next))).then(() => {
      track('roadmap_sheet', { step: 'rename', door: 'switcher' });
    }, (error) => {
      reportUnexpectedFailure('roadmap-switcher-rename', error);
      track('roadmap_sheet', { step: 'rename', door: 'switcher', outcome: 'failed' });
      onPreviewTitle?.(id, before);
      listTrees().then((fresh) => updateTrees(() => fresh));
    });
  };
  commitRef.current = commitEdit;

  const cancelEdit = () => {
    const id = editingRef.current;
    if (id == null) return;
    editingRef.current = null;
    focusRef.current = { id, action: 'rename' };
    setEditingId(null);
    onPreviewTitle?.(id, rows.find((r) => r.id === id)?.title ?? '');
  };

  // `cost` is what the confirmation said goes with the tree, as the list read it when the menu opened.
  const confirmDelete = (tree, cost) => {
    const run = async (transaction) => {
      if (deleteRequestsRef.current.has(tree.id)) return;
      focusRef.current = { id: tree.id, action: 'delete' };
      setConfirmId(null);
      const seam = seamOf(mergeCurrent(treesRef.current, currentRef.current).find((row) => row.id === tree.id) ?? {});
      if (seam === null) return;
      const place = seam === 'local' ? 'device' : 'account';
      const menuAtDelete = menuRef.current;
      const routeAtDelete = readNavigation().hash;
      const currentAtDelete = currentRef.current?.id;
      deleteRequestsRef.current.add(tree.id);
      let deleted;
      try {
        deleted = await onDelete?.(tree.id);
      } catch (error) {
        reportUnexpectedFailure('roadmap-switcher-delete', error);
        track('roadmap_sheet', { step: 'delete', door: 'switcher', outcome: 'failed', place });
        return; // a refusal leaves the row standing
      } finally {
        deleteRequestsRef.current.delete(tree.id);
      }
      track('roadmap_sheet', { step: 'delete', door: 'switcher', openers: cost ? 'some' : 'none', place });
      const latestRows = mergeCurrent(treesRef.current, currentRef.current);
      const remaining = updateTrees((latest) => withoutTree(Array.isArray(latest) ? latest : [], tree.id));
      if (menuRef.current !== menuAtDelete || readNavigation().hash !== routeAtDelete || currentRef.current?.id !== currentAtDelete) return;
      const removedFocus = tree.id === currentAtDelete ? menuRef.current : rowRefs.current.get(tree.id);
      if (removedFocus?.contains(document.activeElement)) {
        const nextRows = latestRows.filter((row) => row.id !== tree.id);
        const nextRow = nextRows[Math.min(latestRows.findIndex((row) => row.id === tree.id), nextRows.length - 1)];
        focusRef.current = { id: tree.id === currentAtDelete ? null : nextRow?.id };
      }
      if (tree.id !== currentAtDelete) return;
      setOpen(false);
      // A deletion held on the device's copy lands on the person's roadmaps with its Undo standing; any other on the newest
      // remaining, or hands bare #/app to the resolver.
      if (deleted instanceof HeldDeletion) {
        deleted.landOn(transaction);
        return;
      }
      transaction.navigate(remaining.length ? `#/app/${remaining[0].id}` : '#/app');
    };
    if (tree.id !== currentRef.current?.id) return run(null);
    return requestNavigation({ key: `tree:delete:${tree.id}`, run });
  };

  const liveDraft = editingId != null && editingId === current?.id;
  const name = (liveDraft ? draft : current?.title)?.trim() || t('roadmap.common.untitled');

  return (
    <div ref={rootRef} style={{ position: 'relative', display: 'inline-flex', maxWidth: '100%' }}>
      <button
        ref={triggerRef}
        type="button"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => {
          if (!open) {
            track('roadmap_sheet', { step: 'open', door: 'switcher' });
            fitMenu();
          }
          setOpen((v) => !v);
        }}
        style={{
          display: 'inline-flex', alignItems: 'center', gap: 4, boxSizing: 'border-box',
          height: 32, padding: '2px 8px',
          border: 'none', borderRadius: 'var(--radius-pill)', cursor: 'pointer',
          background: open ? 'var(--surface-hover)' : 'transparent',
          fontFamily: 'var(--font-text)', fontWeight: 600, fontSize: 20, lineHeight: '28px', letterSpacing: '-0.28px',
          color: 'var(--text-primary)', maxWidth: '100%',
          transition: 'background var(--duration-fast) var(--ease-standard)',
        }}
      >
        <span title={name} style={{ overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' }}>{name}</span>
        <ChevronDown size={16} aria-hidden style={{ flexShrink: 0, color: 'var(--text-secondary)' }} />
      </button>

      {open && (
        <div ref={menuRef} role="menu" tabIndex={-1} style={{ ...menu, maxHeight: menuHeight ?? undefined }}>
          <div style={groupLabel}>{t('roadmap.switcher.yours')}</div>
          {rows.map((tree) => {
            const isCurrent = tree.id === current?.id;
            const editable = seamOf(tree) !== null;
            const editing = editingId === tree.id;
            const confirming = confirmId === tree.id;
            const rowTitle = tree.title?.trim() || t('roadmap.common.untitled');
            const cost = confirming ? deleteCost(tree, rows, { untitled: t('roadmap.common.untitled') }) : null;
            return (
              <div key={tree.id} role="menuitem" tabIndex={0}
                ref={(element) => { if (element) rowRefs.current.set(tree.id, element); else rowRefs.current.delete(tree.id); }}
                className={`st-switcher-row${flashId === tree.id ? ' st-switcher-flash' : ''}`}
                onClick={(e) => {
                  const swallow = swallowRef.current;
                  if (swallow?.rowId === tree.id && Date.now() - swallow.at < 350) {
                    swallowRef.current = null; // this click blurred the editor into a commit — it never switches trees
                    return;
                  }
                  if (editing || confirming) return;
                  if (!editable) return void go(tree.id); // no editor behind this row — navigate instantly
                  if (e.detail > 1) return void clearTimeout(goTimerRef.current); // second click of a double-click
                  clearTimeout(goTimerRef.current);
                  goTimerRef.current = setTimeout(() => go(tree.id), 220); // a beat of patience keeps the double-click door open
                }}
                onDoubleClick={() => { if (editable && !editing && !confirming) startEdit(tree); }}
                onKeyDown={(e) => {
                  if (e.key === 'Enter' && e.repeat) {
                    e.preventDefault();
                    return;
                  }
                  if (e.target !== e.currentTarget) return;
                  if ((e.key === 'Enter' || e.key === ' ') && !editing && !confirming) { e.preventDefault(); go(tree.id); }
                }}
                onMouseEnter={() => setHoverId(tree.id)}
                onMouseLeave={() => setHoverId((h) => (h === tree.id ? null : h))}
                style={{
                  ...row,
                  alignItems: cost ? 'flex-start' : 'center',
                  cursor: editing || confirming ? 'default' : 'pointer',
                  background: isCurrent || (hoverId === tree.id && !confirming) ? 'var(--surface-hover)' : 'transparent',
                  boxShadow: editing ? 'inset 0 0 0 1.5px var(--accent-terracotta-400)' : undefined,
                }}
              >
                <Ring done={tree.done} total={tree.total} kind={tree.dominantKind} onFirstLine={Boolean(cost)} />
                {editing ? (
                  <input ref={inputRef} value={draft} aria-label={t('roadmap.switcher.nameLabel')} maxLength={200}
                    onChange={(e) => { setDraft(e.target.value); onPreviewTitle?.(tree.id, e.target.value); }}
                    onBlur={() => { swallowRef.current = { rowId: tree.id, at: Date.now() }; commitEdit(); }}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') { e.preventDefault(); commitEdit(true); }
                      if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); cancelEdit(); }
                    }}
                    onClick={(e) => e.stopPropagation()}
                    onPointerDown={(e) => e.stopPropagation()}
                    style={editField}
                  />
                ) : confirming ? (
                  <span style={{ ...rowText, gap: cost ? 6 : 3 }}>
                    <span style={confirmCopy}>{t('roadmap.switcher.deleteConfirm', { title: rowTitle })}</span>
                    {cost && (
                      <span id={costId} style={costLine}>
                        <span style={costMark}><OpeningGlyph face="open" size={14} /></span>
                        <span>{costSentence(cost)}</span>
                      </span>
                    )}
                    <span className="st-switcher-confirm-actions" style={{ display: 'flex', gap: 8 }}>
                      <button type="button" data-switcher-action="confirm" aria-describedby={cost ? costId : undefined}
                        onClick={(e) => { e.stopPropagation(); confirmDelete(tree, cost); }} style={confirmDeleteBtn}>{t('roadmap.common.delete')}</button>
                      <button type="button" onClick={(e) => { e.stopPropagation(); cancelDelete(); }} style={confirmKeepBtn}>{t('roadmap.switcher.keep')}</button>
                    </span>
                  </span>
                ) : (
                  <span style={rowText}>
                    <span style={rowName} title={tree.title?.trim() || undefined}>{rowTitle}</span>
                    <RowMeta tree={tree} />
                  </span>
                )}
                {editable && !editing && !confirming && (
                  <span className="st-switcher-actions">
                    <button type="button" className="st-switcher-action" data-switcher-action="rename" aria-label={t('roadmap.switcher.rename', { title: rowTitle })}
                      onClick={(e) => { e.stopPropagation(); startEdit(tree); }}>
                      <Icon name="pencil" size={12} />
                    </button>
                    <button type="button" className="st-switcher-action" data-switcher-action="delete" aria-label={t('roadmap.switcher.deleteTree', { title: rowTitle })}
                      onClick={(e) => {
                        e.stopPropagation();
                        clearTimeout(goTimerRef.current);
                        if (deleteRequestsRef.current.has(tree.id)) return;
                        focusRef.current = { id: tree.id, action: 'confirm' };
                        setConfirmId(tree.id);
                      }}>
                      <Icon name="trash-2" size={12} />
                    </button>
                  </span>
                )}
                {isCurrent && !editing && !confirming && <Check size={16} aria-hidden style={{ flex: 'none', color: 'var(--color-brand)' }} />}
              </div>
            );
          })}

          <div role="separator" style={divider} />

          <button type="button" role="menuitem" onClick={() => requestNavigation({ key: 'tree:new', run: (tx) => { setOpen(false); track('roadmap_sheet', { step: 'new', door: 'switcher' }); onNew(tx); } })}
            onMouseEnter={(e) => { e.currentTarget.style.background = 'var(--surface-hover)'; }}
            onMouseLeave={(e) => { e.currentTarget.style.background = 'transparent'; }}
            style={row}>
            <Plus size={16} aria-hidden style={glyph} />
            {ROADMAP_SHEET.newRoadmap}
          </button>

          <button type="button" role="menuitem" aria-label={t('roadmap.switcher.browse')}
            onClick={() => requestNavigation({ key: 'tree:browse', run: (tx) => { setOpen(false); track('roadmap_sheet', { step: 'browse', door: 'switcher' }); tx.navigate('#/browse'); } })}
            onMouseEnter={(e) => { e.currentTarget.style.background = 'var(--surface-hover)'; }}
            onMouseLeave={(e) => { e.currentTarget.style.background = 'transparent'; }}
            style={row}>
            <Globe size={16} aria-hidden style={glyph} />
            {ROADMAP_SHEET.plantedInPublic}
          </button>

          {guide && <>
            <div role="separator" style={divider} />
            <div style={{ display: 'contents' }} onClick={() => setOpen(false)}>{guide}</div>
          </>}
        </div>
      )}
    </div>
  );
}

export default TreeSwitcher;

function mergeCurrent(trees, current) {
  const list = Array.isArray(trees) ? trees : [];
  if (!current) return list;
  if (list.some((tree) => tree.id === current.id)) return list;
  return [{ id: current.id, title: current.title, done: current.done, total: current.total, dominantKind: current.dominantKind }, ...list];
}

function readout(tree) {
  const ago = agoFrom(tree.updatedAt);
  const count = tree.total != null ? t('roadmap.switcher.progress', { done: tree.done ?? 0, total: tree.total }) : null;
  return [count, ago].filter(Boolean).join(' · ');
}

// The cost line's one sentence, the titles of the trees it names in bold.
function costSentence(cost) {
  const shown = formatCount(cost.steps);
  if (cost.form === 'one') return t('roadmap.switcher.costOne', { count: cost.steps, shown, tree: <strong>{cost.tree}</strong> });
  if (cost.form === 'two') return t('roadmap.switcher.costTwo', { count: cost.steps, shown, first: <strong>{cost.first}</strong>, second: <strong>{cost.second}</strong> });
  if (cost.form === 'more') {
    return t('roadmap.switcher.costMore', { count: cost.steps, shown, first: <strong>{cost.first}</strong>, second: <strong>{cost.second}</strong>, more: cost.more });
  }
  return t('roadmap.switcher.costUnnamed', { count: cost.steps, shown, trees: cost.trees });
}

// The tag span is keyed by its text so a live flip remounts it into the cross-fade.
function RowMeta({ tree }) {
  const meta = readout(tree);
  const tag = tagOf(tree);
  return (
    <span style={rowMeta}>
      {meta}
      {tag && <span key={tag} className="st-switcher-tag">{meta ? ' · ' : ''}{tag}</span>}
    </span>
  );
}

// In a row aligned to its top the ring sits on the first line of the text beside it.
function Ring({ done = 0, total, kind, onFirstLine = false }) {
  const hue = hueOf(kind).base;
  const seat = onFirstLine ? { marginTop: 2 } : {};
  if (!total) return <span style={{ ...bud, ...seat, borderColor: hue, background: 'transparent' }} />;
  const frac = Math.max(0, Math.min(1, done / total));
  const c = 2 * Math.PI * 6;
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" style={{ flex: 'none', ...seat }}>
      <circle cx="8" cy="8" r="6" fill="none" stroke="var(--border-default)" strokeWidth="2" />
      <circle cx="8" cy="8" r="6" fill="none" stroke={hue} strokeWidth="2" strokeLinecap="round"
        strokeDasharray={`${frac * c} ${c}`} transform="rotate(-90 8 8)" />
    </svg>
  );
}

// The menu and its rows as I.12 draws them: a 320px surface of 36px rows 2px apart; a confirming row's words wrap inside it.
const MENU_GAP = 6;
const WINDOW_MARGIN = 16;
const FEWEST_PX = 120;
const menu = {
  position: 'absolute', top: `calc(100% + ${MENU_GAP}px)`, left: 0,
  // Grid rows hold their height while the menu scrolls; the one column holds its width, so a long title truncates.
  display: 'grid', gridTemplateColumns: 'minmax(0, 1fr)', alignContent: 'start', gap: 2,
  width: 320, maxWidth: `calc(100vw - ${2 * WINDOW_MARGIN}px)`, boxSizing: 'border-box', padding: 6,
  overflowY: 'auto', overscrollBehavior: 'contain', scrollPaddingBlock: 6,
  background: 'var(--surface-card)', border: '1px solid var(--border-default)',
  borderRadius: 'var(--radius-surface)', boxShadow: 'var(--shadow-lg)', zIndex: 40,
  fontFamily: 'var(--font-text)', animation: 'wm-fade-in-up var(--duration-fast) var(--ease-soft)',
};
const groupLabel = { padding: '8px 8px 4px', fontSize: 11, lineHeight: '16px', fontWeight: 500, letterSpacing: '0.06em', textTransform: 'uppercase', color: 'var(--text-tertiary)' };
const row = { display: 'flex', alignItems: 'center', gap: 10, width: '100%', minHeight: 36, padding: '6px 8px', border: 'none', borderRadius: 'var(--radius-mark)', background: 'transparent', cursor: 'pointer', textAlign: 'left', fontFamily: 'inherit', fontSize: 14, lineHeight: '20px', fontWeight: 400, color: 'var(--text-primary)', boxSizing: 'border-box' };
const rowText = { display: 'flex', flexDirection: 'column', flex: 1, minWidth: 0 };
const rowName = { overflow: 'hidden', textOverflow: 'ellipsis', whiteSpace: 'nowrap' };
const rowMeta = { fontSize: 12, lineHeight: '16px', color: 'var(--text-tertiary)' };
const glyph = { flex: 'none', color: 'var(--text-secondary)' };
const editField = {
  flex: 1, minWidth: 0, padding: 0, margin: 0, border: 'none', outline: 'none',
  background: 'transparent', font: 'inherit', color: 'var(--text-primary)',
};
const confirmCopy = { fontWeight: 700, overflowWrap: 'break-word' };
const costLine = {
  display: 'flex', gap: 6, padding: '6px 8px', borderRadius: 'var(--radius-mark)', background: 'var(--color-danger-bg)',
  color: 'var(--text-primary)', fontSize: 12, lineHeight: '16px', overflowWrap: 'break-word',
};
const costMark = { display: 'flex', flex: 'none', paddingTop: 1, color: 'var(--accent-brick-500)' };
const confirmDeleteBtn = {
  padding: '2px 8px', border: 'none', borderRadius: 'var(--radius-mark)', cursor: 'pointer',
  background: 'var(--color-danger-bg)', color: 'var(--accent-brick-500)',
  fontFamily: 'inherit', fontSize: '10.5px', fontWeight: 800,
};
const confirmKeepBtn = {
  padding: '2px 8px', border: 'none', borderRadius: 'var(--radius-mark)', cursor: 'pointer',
  background: 'transparent', color: 'var(--text-tertiary)',
  fontFamily: 'inherit', fontSize: '10.5px', fontWeight: 700,
};
const divider = { flex: 'none', height: 1, margin: '4px 0', background: 'var(--border-subtle)' };
const bud = { width: 15, height: 15, flex: 'none', borderRadius: '50%', border: '2px dashed var(--accent-terracotta-400)', background: 'var(--color-brand-soft)', boxSizing: 'border-box' };
