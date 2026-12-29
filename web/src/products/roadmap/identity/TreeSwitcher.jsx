// Rows wear a tag: "on this device" for the roadmaps of the browser's own copy, "synced" for the account's. They stand under
// their folders where the person has any, the open roadmap's first, and are carried from one to another; a search lists them
// flat, each saying its folder. New folder names one where it stands.

import { readNavigation, requestNavigation } from '../../../shell/navigation.js';
import React, { useEffect, useId, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { Check, ChevronDown, Folder, FolderPlus, Globe, Plus, Search, X } from 'lucide-react';
import { Icon } from '../../../design-system';
import { reportUnexpectedFailure } from '../reportFailure.js';
import { track } from '../../../telemetry/beacon.js';
import { hueOf } from '../theme.js';
import { dismissOverlayOutside } from '../board/BoardControls.jsx';
import { LABELS, ON_DEVICE, ROADMAP_SHEET, formatCount, roadmapMatches, roadmapsHeading } from '../copy.js';
import { FolderNameField } from '../folders/FolderNameField.jsx';
import { FolderLabel, roadmapGroups } from '../folders/RoadmapGroups.jsx';
import { placeOf, useFolderDrag } from '../folders/useFolderDrag.js';
import { useLanding } from '../folders/useLanding.js';
import { t } from '../i18n/index.js';
import { OpeningGlyph } from '../OpeningMarks.jsx';
import { deleteCost } from '../model/deleteCost.js';
import { HeldDeletion, YOUR_ROADMAPS, heldActs } from './heldActs.js';
import { roadmapMatch, SEARCH_THRESHOLD } from './roadmapSearch.js';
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
// `openersOf(id)` reads what deleting a roadmap takes from the person's others (`deleteCost.js`), null where the device
// cannot say yet. `shelf` is the person's folders and what is done to them here (`useRoomFolders`), null where the menu only
// lists.
export function TreeSwitcher({ current, listTrees, openersOf = () => null, onNew, onRename, onPreviewTitle, onDelete, shelf = null, guide = null }) {
  const [open, setOpen] = useState(false);
  const [trees, setTrees] = useState(null); // null = not loaded; [] = loaded, none
  const [hoverId, setHoverId] = useState(null);
  const [editingId, setEditingId] = useState(null);
  const [draft, setDraft] = useState('');
  const [confirmId, setConfirmId] = useState(null);
  const [flashId, setFlashId] = useState(null);
  const [menuHeight, setMenuHeight] = useState(null);
  const [query, setQuery] = useState('');
  const [renamedIds, setRenamedIds] = useState([]); // rows renamed since the query last changed stay listed
  const [namingFolder, setNamingFolder] = useState(false);
  const [fieldShown, setFieldShown] = useState(false); // once shown, the field stands until the menu next opens
  const costId = useId();
  const groupId = useId();
  const headingId = useId();
  const rootRef = useRef(null);
  const triggerRef = useRef(null);
  const menuRef = useRef(null);
  const fieldRef = useRef(null);
  const rowsRef = useRef(null);
  const treesRef = useRef(null);
  const currentRef = useRef(current);
  const deleteRequestsRef = useRef(new Set());
  const newFolderRef = useRef(null);
  const rowRefs = useRef(new Map());
  const focusRef = useRef(null);
  const inputRef = useRef(null);
  // The document listeners and async callbacks read what the latest render drew through these.
  const editingRef = useRef(null);
  const confirmRef = useRef(null);
  const searchRef = useRef('');
  const listedRef = useRef([]);
  const searchedRef = useRef(false); // this opening has told its first typed character
  const commitRef = useRef(null);
  const goTimerRef = useRef(null); // an editable row's click waits a beat so a double-click can become the editor
  const swallowRef = useRef(null); // {rowId, at} — a blur-commit eats the one click that caused it

  // Above eight roadmaps the field lists the rows it matches and those renamed since it last changed.
  const rows = withCurrentFirst(trees, current);
  const searchable = fieldShown || rows.length > SEARCH_THRESHOLD;
  if (open && searchable && !fieldShown) setFieldShown(true);
  const search = searchable ? query : '';
  const typed = search.trim() !== '';
  const listed = rows.flatMap((tree) => {
    const title = tree.title?.trim() || t('roadmap.common.untitled');
    const match = typed ? roadmapMatch(title, search) : null;
    return !typed || match || renamedIds.includes(tree.id) ? [{ tree, title, match }] : [];
  });
  const heading = !searchable ? t('roadmap.switcher.yours')
    : typed ? roadmapMatches({ shown: listed.length, total: rows.length })
      : roadmapsHeading({ count: rows.length });
  const { landing, land } = useLanding(shelf?.folders);
  const drag = useFolderDrag((tree, id) => moveTo(tree, id && groups.find(({ folder }) => folder?.id === id).folder));
  const groups = typed ? null : roadmapGroups(listed, { folders: trees === null ? [] : shelf?.folders, loose: drag.fromFolder });
  const highlighted = typed ? listed.find(({ match }) => match)?.tree : current; // what Enter in the field opens

  editingRef.current = editingId;
  confirmRef.current = confirmId;
  currentRef.current = current;
  searchRef.current = search;
  listedRef.current = listed.map(({ tree }) => tree.id);

  // Async callbacks share the current registry before React renders its next snapshot.
  const updateTrees = (change) => {
    const next = change(treesRef.current);
    treesRef.current = next;
    setTrees(next);
    return next;
  };
  const treeOf = (id) => withCurrentFirst(treesRef.current, currentRef.current).find((tree) => tree.id === id);

  const closeToTrigger = () => {
    setOpen(false);
    triggerRef.current?.focus();
  };

  // A new query also puts away a delete's question and the hover of a row it may hide.
  const changeQuery = (value) => {
    setQuery(value);
    setRenamedIds([]);
    setConfirmId(null);
    setHoverId(null);
    if (!value || searchedRef.current) return;
    searchedRef.current = true;
    track('roadmap_sheet', { step: 'search', door: 'switcher' });
  };

  const clearSearch = () => {
    changeQuery('');
    fieldRef.current?.focus();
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
    const action = target.action && seamOf(treeOf(target.id) ?? {}) !== null
      ? row?.querySelector(`[data-switcher-action="${target.action}"]`) : null;
    (action ?? row ?? fieldRef.current ?? menuRef.current ?? triggerRef.current)?.focus();
  });

  // Load the registry each time the menu opens, and again as a folder comes or goes; degrades to the current tree alone when
  // it can't answer.
  useEffect(() => {
    if (!open) return undefined;
    let cancelled = false;
    listTrees().then((rows) => { if (!cancelled) updateTrees(() => rows); });
    return () => { cancelled = true; };
  }, [open, listTrees, shelf?.folders]);

  // The menu ends a window margin above the bottom edge, never shorter than a few rows, and its rows scroll inside it.
  const fitMenu = () => setMenuHeight(Math.max(FEWEST_PX, Math.floor(window.innerHeight - rootRef.current.getBoundingClientRect().bottom - MENU_GAP - WINDOW_MARGIN)));

  useEffect(() => {
    if (!open) return undefined;
    // Clicking away commits an in-flight rename: blur may never fire once the menu unmounts.
    const onDown = (event) => {
      const close = () => {
        if (editingRef.current != null) commitRef.current?.();
        closeToTrigger();
      };
      dismissOverlayOutside(event, rootRef.current, close);
    };
    // Escape takes back one thing at a time: a rename, a delete's question, what is typed, then the menu.
    const onKey = (e) => {
      if (e.key !== 'Escape' || e.isComposing || e.keyCode === 229) return;
      if (editingRef.current != null) return; // the field's own esc handler restores it
      e.preventDefault();
      if (confirmRef.current != null) return void cancelDelete();
      if (searchRef.current) return void clearSearch();
      closeToTrigger();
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
    setNamingFolder(false);
  }, [open]);

  // The field takes focus as it shows, unless the person has already moved focus into the menu.
  useEffect(() => {
    if (!open || !searchable) return;
    const held = document.activeElement;
    if (!held || held === document.body || held === triggerRef.current || held === menuRef.current) fieldRef.current?.focus();
  }, [open, searchable]);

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

  const go = (id) => {
    if (!id || id === current?.id) { setOpen(false); return; }
    return requestNavigation({ key: `tree:switch:${id}`, run: (tx) => {
      setOpen(false);
      track('roadmap_sheet', { step: 'switch', door: 'switcher' });
      tx.navigate(`#/app/${id}`);
    } });
  };

  const moveTo = async (tree, folder) => {
    if (!await shelf.move(tree.id, folder)) return;
    const moved = await listTrees();
    updateTrees(() => moved);
    land({ mark: 'arrived', roadmaps: [tree.id] });
  };

  // The new folder is brought into view over whatever was searched.
  const createFolder = async (name) => {
    const folder = await shelf.create(name);
    if (folder === null) return;
    setQuery('');
    land({ folder });
  };

  const closeFolderField = ({ refocus }) => {
    flushSync(() => setNamingFolder(false));
    if (refocus) newFolderRef.current?.focus();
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
    const tree = treeOf(id);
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
    setRenamedIds((ids) => [...ids, id]);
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

  // `openers` is what the device's copy read of the tree's death as the question stood, null where it could not say, and
  // `cost` what the question said of it.
  const confirmDelete = (tree, openers, cost) => {
    const run = async (transaction) => {
      if (deleteRequestsRef.current.has(tree.id)) return;
      focusRef.current = { id: tree.id, action: 'delete' };
      setConfirmId(null);
      const seam = seamOf(treeOf(tree.id) ?? {});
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
      track('roadmap_sheet', { step: 'delete', door: 'switcher', openers: openers === null ? 'unknown' : cost ? 'some' : 'none', place });
      const listedIds = listedRef.current;
      const remaining = updateTrees((latest) => (Array.isArray(latest) ? latest : []).filter((row) => row.id !== tree.id));
      if (menuRef.current !== menuAtDelete || readNavigation().hash !== routeAtDelete || currentRef.current?.id !== currentAtDelete) return;
      const removedFocus = tree.id === currentAtDelete ? menuRef.current : rowRefs.current.get(tree.id);
      if (removedFocus?.contains(document.activeElement)) {
        const nextIds = listedIds.filter((id) => id !== tree.id);
        focusRef.current = { id: tree.id === currentAtDelete ? null : nextIds[Math.min(listedIds.indexOf(tree.id), nextIds.length - 1)] };
      }
      if (tree.id !== currentAtDelete) return;
      setOpen(false);
      // A deletion held on the device's copy lands on the person's roadmaps with its Undo standing; any other on the newest
      // remaining, or hands bare #/app to the resolver.
      if (deleted instanceof HeldDeletion) {
        heldActs.keep(deleted);
        transaction.navigate(YOUR_ROADMAPS);
        return;
      }
      transaction.navigate(remaining.length ? `#/app/${remaining[0].id}` : '#/app');
    };
    if (tree.id !== currentRef.current?.id) return run(null);
    return requestNavigation({ key: `tree:delete:${tree.id}`, run });
  };

  // The field's ↓ reaches the rows and its Enter opens the highlighted row; the open roadmap's only closes the menu.
  const onFieldKey = (event) => {
    // A key an input method composes with is its own, and its Escape is not the search field's clear.
    if (event.nativeEvent.isComposing || event.keyCode === 229) {
      if (event.key === 'Escape') event.preventDefault();
      return;
    }
    if (event.key === 'ArrowDown') {
      event.preventDefault();
      rowsRef.current.querySelector('[role="menuitem"]')?.focus();
      return;
    }
    if (event.key !== 'Enter') return;
    event.preventDefault();
    if (!highlighted) return;
    if (highlighted.id !== current?.id) return void go(highlighted.id);
    closeToTrigger();
  };

  // ↓ and ↑ walk the rows, the first row's ↑ back to the field; a character typed on a row goes to the field.
  const onRowsKey = (event) => {
    if (event.target.getAttribute('role') !== 'menuitem') return;
    const items = [...event.currentTarget.querySelectorAll('[role="menuitem"]')];
    const index = items.indexOf(event.target);
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      (event.key === 'ArrowDown' ? items[index + 1] : items[index - 1] ?? fieldRef.current)?.focus();
      return;
    }
    const printable = event.key.length === 1 && event.key !== ' ' && !event.ctrlKey && !event.metaKey && !event.altKey;
    if (!printable || !fieldRef.current) return;
    event.preventDefault();
    changeQuery(query + event.key);
    fieldRef.current.focus();
  };

  const liveDraft = editingId != null && editingId === current?.id;
  const name = (liveDraft ? draft : current?.title)?.trim() || t('roadmap.common.untitled');

  const drawRow = ({ tree, title: rowTitle, match }) => {
    const isCurrent = tree.id === current?.id;
    const editable = seamOf(tree) !== null;
    const editing = editingId === tree.id;
    const confirming = confirmId === tree.id;
    const hinted = typed && tree.id === highlighted?.id;
    const openers = confirming ? openersOf(tree.id) : null;
    const carriable = groups !== null && shelf !== null && editable && !editing && !confirming;
    const landed = landing.roadmaps.includes(tree.id) ? ` is-${landing.mark}` : '';
    const cost = deleteCost(openers, { untitled: t('roadmap.common.untitled'), order: rows.map((each) => each.id) });
    return (
      <div key={tree.id} role="menuitem" tabIndex={0} aria-label={match ? rowTitle : undefined}
        ref={(element) => { if (element) rowRefs.current.set(tree.id, element); else rowRefs.current.delete(tree.id); }}
        className={`st-switcher-row${flashId === tree.id ? ' st-switcher-flash' : ''}${drag.carried === tree.id ? ' is-carried' : ''}${landed}`}
        {...(carriable ? drag.row(tree, rowTitle) : {})}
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
          background: isCurrent || hinted || (hoverId === tree.id && !confirming && drag.carried === null) ? 'var(--surface-hover)' : 'transparent',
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
                onClick={(e) => { e.stopPropagation(); confirmDelete(tree, openers, cost); }} style={confirmDeleteBtn}>{t('roadmap.common.delete')}</button>
              <button type="button" onClick={(e) => { e.stopPropagation(); cancelDelete(); }} style={confirmKeepBtn}>{t('roadmap.switcher.keep')}</button>
            </span>
          </span>
        ) : (
          <span style={rowText}>
            <span className="st-switcher-name" style={rowName} title={tree.title?.trim() || undefined}>
              {match ? <>
                {rowTitle.slice(0, match.start)}
                <mark>{rowTitle.slice(match.start, match.end)}</mark>
                {rowTitle.slice(match.end)}
              </> : rowTitle}
            </span>
            <RowMeta tree={tree} folder={typed ? tree.folder : null} />
          </span>
        )}
        {(editable || hinted) && !editing && !confirming && (
          <span className="st-switcher-end">
            {editable && (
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
            {hinted && <kbd className="wm-menu-key st-switcher-enter" aria-hidden="true">↵</kbd>}
          </span>
        )}
        {isCurrent && !editing && !confirming && <Check size={16} aria-hidden style={{ flex: 'none', color: 'var(--color-brand)' }} />}
      </div>
    );
  };

  return (
    <div ref={rootRef} style={{ position: 'relative', display: 'inline-flex', maxWidth: '100%' }}>
      <button
        ref={triggerRef}
        type="button"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => {
          if (open) return void setOpen(false);
          // Each opening starts on an empty field, in the render that opens it.
          track('roadmap_sheet', { step: 'open', door: 'switcher' });
          searchedRef.current = false;
          setQuery('');
          setRenamedIds([]);
          setFieldShown(false);
          fitMenu();
          setOpen(true);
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
        <div ref={menuRef} className="st-switcher-menu" tabIndex={-1} style={{ ...menu, maxHeight: menuHeight ?? undefined }}>
          <div style={stack}>
            {searchable && (
              <div className={`st-board-find st-board-find--wide st-switcher-find${query ? ' is-typed' : ''}`}>
                <Search className="st-board-find-glyph" size={16} strokeWidth={1.33333} aria-hidden />
                <input ref={fieldRef} className="st-board-find-input" type="search" value={query}
                  placeholder={ROADMAP_SHEET.findRoadmap} aria-label={ROADMAP_SHEET.findRoadmap} autoComplete="off" spellCheck={false}
                  onChange={(e) => changeQuery(e.target.value)} onKeyDown={onFieldKey} />
                {query && (
                  <button type="button" className="st-board-find-clear" aria-label={LABELS.clearSearch} onClick={clearSearch}>
                    <X size={16} strokeWidth={1.33333} aria-hidden />
                  </button>
                )}
              </div>
            )}
            <div id={headingId} aria-live="polite" style={groupLabel}>{heading}</div>
          </div>

          <div role="menu" aria-label={t('roadmap.switcher.menuLabel')} style={items}>
            <div ref={rowsRef} role="group" aria-labelledby={headingId} onKeyDown={onRowsKey} style={scrollingRows}>
              {groups === null ? listed.map(drawRow) : groups.map(({ folder, rows: grouped }) => (
                <div key={folder?.id ?? 'none'} role="group" aria-labelledby={`${groupId}${folder?.id ?? 'none'}`} data-folder={placeOf(folder)}
                  className={`st-switcher-group${drag.over === placeOf(folder) ? ' is-over' : ''}${folder && landing.folder === folder.id ? ' st-folder-flash' : ''}`} style={stack}>
                  <FolderLabel id={`${groupId}${folder?.id ?? 'none'}`} folder={folder} />
                  {grouped.length > 0 ? grouped.map(drawRow) : <p className="st-switcher-empty">{t('roadmap.folder.dropHere')}</p>}
                </div>
              ))}
              {typed && !listed.length && <>
                <p role="status" style={noMatch}>{t('roadmap.switcher.noRoadmapsMatch', { query: search.trim() })}</p>
                <ActionRow glyph={X} label={LABELS.clearSearch} onClick={clearSearch} />
              </>}
            </div>

            <div style={stack}>
              <div role="separator" style={divider} />
              <ActionRow glyph={Plus} label={ROADMAP_SHEET.newRoadmap}
                onClick={() => requestNavigation({ key: 'tree:new', run: (tx) => { setOpen(false); track('roadmap_sheet', { step: 'new', door: 'switcher' }); onNew(tx); } })} />
              {shelf && (namingFolder ? (
                <div className="st-switcher-naming" style={{ ...row, alignItems: 'flex-start', cursor: 'default' }}>
                  <Folder size={16} aria-hidden style={glyph} />
                  <FolderNameField holderOf={shelf.holderOf} onSave={createFolder} onClose={closeFolderField} />
                </div>
              ) : <ActionRow ref={newFolderRef} glyph={FolderPlus} label={t('roadmap.folder.new')} onClick={() => setNamingFolder(true)} />)}
              <ActionRow glyph={Globe} label={ROADMAP_SHEET.plantedInPublic} aria-label={t('roadmap.switcher.browse')}
                onClick={() => requestNavigation({ key: 'tree:browse', run: (tx) => { setOpen(false); track('roadmap_sheet', { step: 'browse', door: 'switcher' }); tx.navigate('#/browse'); } })} />
              {guide && <>
                <div role="separator" style={divider} />
                <div style={{ display: 'contents' }} onClick={() => setOpen(false)}>{guide}</div>
              </>}
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

export default TreeSwitcher;

// The person's roadmaps, the open one first: its own row where the list holds it.
function withCurrentFirst(trees, current) {
  const list = Array.isArray(trees) ? trees : [];
  if (!current) return list;
  const own = list.find((tree) => tree.id === current.id)
    ?? { id: current.id, title: current.title, done: current.done, total: current.total, dominantKind: current.dominantKind };
  return [own, ...list.filter((tree) => tree.id !== current.id)];
}

// A row that acts rather than names a roadmap: New roadmap, New folder, Planted in public, Clear search.
const ActionRow = React.forwardRef(function ActionRow({ glyph: Glyph, label, ...button }, ref) {
  return (
    <button ref={ref} type="button" role="menuitem" {...button}
      onMouseEnter={(e) => { e.currentTarget.style.background = 'var(--surface-hover)'; }}
      onMouseLeave={(e) => { e.currentTarget.style.background = 'transparent'; }}
      style={row}>
      <Glyph size={16} aria-hidden style={glyph} />
      {label}
    </button>
  );
});

function readout(tree) {
  const ago = agoFrom(tree.updatedAt);
  const count = tree.total != null ? t('roadmap.switcher.progress', { done: tree.done ?? 0, total: tree.total }) : null;
  return [count, ago].filter(Boolean).join(' · ');
}

// The cost line's one sentence, the titles of the trees it names in bold; it names the subtrees where a step it counts
// opens one.
function costSentence(cost) {
  const shown = formatCount(cost.steps);
  const first = <strong>{cost.first}</strong>;
  const second = <strong>{cost.second}</strong>;
  if (cost.form === 'one') {
    const tree = <strong>{cost.tree}</strong>;
    return cost.subtrees ? t('roadmap.switcher.costSubtreesOne', { count: cost.steps, shown, tree }) : t('roadmap.switcher.costOne', { count: cost.steps, shown, tree });
  }
  if (cost.form === 'two') {
    return cost.subtrees ? t('roadmap.switcher.costSubtreesTwo', { count: cost.steps, shown, first, second }) : t('roadmap.switcher.costTwo', { count: cost.steps, shown, first, second });
  }
  if (cost.form === 'more') {
    return cost.subtrees ? t('roadmap.switcher.costSubtreesMore', { count: cost.steps, shown, first, second, more: cost.more })
      : t('roadmap.switcher.costMore', { count: cost.steps, shown, first, second, more: cost.more });
  }
  return cost.subtrees ? t('roadmap.switcher.costSubtreesUnnamed', { count: cost.steps, shown, trees: cost.trees })
    : t('roadmap.switcher.costUnnamed', { count: cost.steps, shown, trees: cost.trees });
}

// The tag span is keyed by its text so a live flip remounts it into the cross-fade.
function RowMeta({ tree, folder }) {
  const meta = [folder?.name, readout(tree)].filter(Boolean).join(' · ');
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

// The menu as I.12 draws it: a 320px surface whose head and foot stand while its rows, 2px apart, scroll between them.
const MENU_GAP = 6;
const WINDOW_MARGIN = 16;
const FEWEST_PX = 120;
const ROWS_INSET = 6;
const ONE_ROW_PX = 48;
const menu = {
  position: 'absolute', top: `calc(100% + ${MENU_GAP}px)`, left: 0,
  display: 'flex', flexDirection: 'column', gap: 2,
  width: 320, maxWidth: `calc(100vw - ${2 * WINDOW_MARGIN}px)`, boxSizing: 'border-box', padding: 6,
  // A window too short for the heading, one row and the foot leaves the whole menu to scroll.
  overflowY: 'auto', overscrollBehavior: 'contain', scrollPaddingBlock: 6,
  background: 'var(--surface-card)', border: '1px solid var(--border-default)',
  borderRadius: 'var(--radius-surface)', boxShadow: 'var(--shadow-lg)', zIndex: 40,
  fontFamily: 'var(--font-text)', animation: 'wm-fade-in-up var(--duration-fast) var(--ease-soft)',
};
// Grid rows keep their content's height in a short stack; the one column keeps its width, so a long title truncates.
const stack = { display: 'grid', gridTemplateColumns: 'minmax(0, 1fr)', gridAutoRows: 'max-content', alignContent: 'start', gap: 2, flex: 'none' };
const items = { display: 'flex', flexDirection: 'column', gap: 2, flex: '0 1 auto', minHeight: 0 };
// The rows stand at least one row tall and reach into the menu's padding, so a focused row's ring stays whole.
const scrollingRows = {
  ...stack, flex: '0 1 auto', minHeight: ONE_ROW_PX + 2 * ROWS_INSET, margin: -ROWS_INSET, padding: ROWS_INSET,
  overflowY: 'auto', overscrollBehavior: 'contain', scrollPaddingBlock: ROWS_INSET,
};
const noMatch = { margin: 0, padding: '6px 8px', fontSize: 14, lineHeight: '20px', color: 'var(--text-secondary)', overflowWrap: 'anywhere' };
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
const costMark = { display: 'flex', flex: 'none', paddingTop: 1, color: 'var(--color-danger)' };
const confirmDeleteBtn = {
  padding: '2px 8px', border: 'none', borderRadius: 'var(--radius-mark)', cursor: 'pointer',
  background: 'var(--color-danger-bg)', color: 'var(--color-danger)',
  fontFamily: 'inherit', fontSize: '10.5px', fontWeight: 800,
};
const confirmKeepBtn = {
  padding: '2px 8px', border: 'none', borderRadius: 'var(--radius-mark)', cursor: 'pointer',
  background: 'transparent', color: 'var(--text-tertiary)',
  fontFamily: 'inherit', fontSize: '10.5px', fontWeight: 700,
};
const divider = { flex: 'none', height: 1, margin: '4px 0', background: 'var(--border-subtle)' };
const bud = { width: 15, height: 15, flex: 'none', borderRadius: '50%', border: '2px dashed var(--accent-terracotta-400)', background: 'var(--color-brand-soft)', boxSizing: 'border-box' };
