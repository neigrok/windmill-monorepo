import React, { useEffect, useId, useRef, useState } from 'react';
import { Check, ChevronRight, Compass, Plus, Search, X } from 'lucide-react';
import { requestNavigation } from '../../../shell/navigation.js';
import { track } from '../../../telemetry/beacon.js';
import { hueOf } from '../theme.js';
import { roadmapMatch, SEARCH_THRESHOLD } from './roadmapSearch.js';
import { Sheet } from '../board/BoardControls.jsx';
import { FolderEntry } from '../folders/FolderEntry.jsx';
import { FolderLabel } from '../folders/FolderLabel.jsx';
import { roadmapGroups } from '../folders/roadmapGroups.js';
import { useComposerViewport } from '../step/composerFocus.js';
import { COMPACT_COUNT_THRESHOLD, LABELS, ROADMAP_SHEET, exactProgress, progressFigure, progressLabel, roadmapMatches, roadmapsHeading } from '../copy.js';
import './identity.css';

// The phone's roadmap sheet, under an owner's title: the roadmap's name and progress, its guide, its Folder (`filing`,
// `useRoomFolders`' row, whose places open as a sheet in this one's place), Your roadmaps under their folders where there
// are any (searched above eight, flat), New roadmap and Planted in public. The room's verbs are the head's ⋯.
export function RoadmapSheet({ sheet, band, guide = null, guideOpen = false, filing = null, onClose }) {
  const { current, listTrees } = sheet;
  const [loaded, setLoaded] = useState(null);
  const roadmapsId = useId();
  const [query, setQuery] = useState('');
  const searched = useRef(false);
  const searchField = useRef(null);
  const viewport = useComposerViewport(band === 'phone');

  useEffect(() => {
    let active = true;
    Promise.resolve().then(listTrees).then((rows) => {
      if (active) setLoaded({ id: current.id, rows });
    }, () => {
      if (active) setLoaded({ id: current.id, rows: [] });
    });
    return () => { active = false; };
  }, [listTrees, current.id]);

  const close = (via) => {
    if (via === 'escape' && query) {
      setQuery('');
      searchField.current?.focus();
      return;
    }
    track('roadmap_sheet', { step: 'close', via });
    onClose(via);
  };

  const act = (callback, event, navigationKey) => requestNavigation({ key: navigationKey, run: (tx) => {
    onClose('act');
    track(event.name, event.props);
    return callback(tx);
  } });

  const hasStateCounts = current.upNext != null && current.locked != null;
  const currentProgress = hasStateCounts ? exactProgress(current) : progressLabel(current);
  const others = loaded?.id === current.id ? loaded.rows : [];
  const folder = others.find((tree) => tree.id === current.id)?.folder ?? null;
  const rows = [{ ...current, folder }, ...others.filter((tree) => tree.id !== current.id)];
  const searchable = rows.length > SEARCH_THRESHOLD;
  const matching = searchable && query.trim().length > 0;
  const matches = rows.map((tree) => ({ tree, match: roadmapMatch(tree.title, matching ? query : '') }))
    .filter(({ match }) => match !== null);
  const groups = matching ? null : roadmapGroups(matches);
  const heading = matching
    ? roadmapMatches({ shown: matches.length, total: rows.length })
    : roadmapsHeading({ count: rows.length });
  const listHeading = searchable ? heading : ROADMAP_SHEET.yourRoadmaps;

  const drawTree = ({ tree, match }) => {
    const selected = tree.id === current.id;
    const beforeMatch = tree.title.slice(0, match.start);
    const matchedText = tree.title.slice(match.start, match.end);
    const afterMatch = tree.title.slice(match.end);
    const progress = { done: tree.done ?? 0, total: tree.total ?? 0 };
    const hue = hueOf(tree.dominantKind).base;
    return (
      <button
        key={tree.id}
        type="button"
        className="st-roadmap-sheet-tree"
        aria-current={selected || undefined}
        aria-label={matching ? [tree.title, tree.folder?.name].filter(Boolean).join(', ') : undefined}
        onClick={() => {
          if (selected) {
            onClose('act');
            return;
          }
          act((tx) => sheet.onPickTree(tree.id, tx), { name: 'roadmap_sheet', props: { step: 'switch' } }, `tree:switch:${tree.id}`);
        }}
      >
        <span className="st-roadmap-sheet-dot" style={{ background: hue }} aria-hidden />
        <span className="st-roadmap-sheet-tree-name">{matching ? <>
          {beforeMatch}
          <mark>{matchedText}</mark>
          {afterMatch}
        </> : tree.title}</span>
        <span className="st-roadmap-sheet-count" aria-label={progressLabel(progress)}>{progressFigure({ ...progress, compact: true })}</span>
        <span className="st-roadmap-sheet-check" aria-hidden>{selected && <Check size={20} strokeWidth={1.7} />}</span>
      </button>
    );
  };

  return (
    <Sheet host={document.body} variant="roadmap" className={searchable ? 'st-roadmap-sheet--search' : ''}
      style={{ ...(searchable ? viewport.style : {}), opacity: guideOpen ? 0 : undefined }}
      title={ROADMAP_SHEET.title} onClose={close}>
      <div className="st-roadmap-sheet-content" tabIndex={-1}>
        {!matching && <>
          <h3 className="st-roadmap-sheet-name">{current.title}</h3>
          {current.total >= COMPACT_COUNT_THRESHOLD && <p className="st-roadmap-sheet-progress">{currentProgress}</p>}
          {guide}
          {filing && <FolderEntry place={filing.place} onOpen={() => {
            onClose('act');
            filing.open();
          }} />}
        </>}
        <h4 id={roadmapsId} className="st-roadmap-sheet-label">{listHeading}</h4>
        <div className="st-roadmap-sheet-trees" role="group" aria-labelledby={roadmapsId}>
          {groups === null ? matches.map(drawTree) : groups.map(({ folder, rows: grouped }) => (
            <div key={folder?.id ?? 'none'} className="st-roadmap-sheet-group" role="group" aria-labelledby={`${roadmapsId}${folder?.id ?? 'none'}`}>
              <FolderLabel id={`${roadmapsId}${folder?.id ?? 'none'}`} folder={folder} />
              {grouped.map(drawTree)}
            </div>
          ))}
        </div>
        {!searchable && sheet.onNewRoadmap && (
          <button type="button" className="st-roadmap-sheet-link" onClick={() => act(sheet.onNewRoadmap, { name: 'roadmap_sheet', props: { step: 'new' } }, 'tree:new')}>
            <Plus size={20} strokeWidth={1.7} aria-hidden />
            <span>{ROADMAP_SHEET.newRoadmap}</span>
          </button>
        )}
        {sheet.onBrowse && (
          <button type="button" className="st-roadmap-sheet-link" onClick={() => act(sheet.onBrowse, { name: 'roadmap_sheet', props: { step: 'browse' } }, 'tree:browse')}>
            <Compass size={20} strokeWidth={1.7} aria-hidden />
            <span>{ROADMAP_SHEET.plantedInPublic}</span>
            <ChevronRight size={20} strokeWidth={1.7} aria-hidden />
          </button>
        )}
      </div>
      {searchable && (
        <div className={`st-roadmap-sheet-search-bar${viewport.keyboardVisible ? ' st-roadmap-sheet-search-bar--keyboard' : ''}`}>
          <div className="st-roadmap-sheet-search-field">
            <Search size={20} strokeWidth={1.7} aria-hidden />
            <input ref={searchField} type="search" value={query} aria-label={ROADMAP_SHEET.findRoadmap}
              placeholder={ROADMAP_SHEET.findRoadmap} onChange={(event) => {
                const value = event.target.value;
                setQuery(value);
                if (!value || searched.current) return;
                searched.current = true;
                track('roadmap_sheet', { step: 'search' });
              }} />
            {query && <button type="button" aria-label={LABELS.clearSearch} onClick={() => {
              setQuery('');
              searchField.current.focus();
            }}><X size={20} strokeWidth={1.7} aria-hidden /></button>}
          </div>
          {sheet.onNewRoadmap && <button type="button" className="st-roadmap-sheet-new" aria-label={ROADMAP_SHEET.newRoadmap}
            onClick={() => act(sheet.onNewRoadmap, { name: 'roadmap_sheet', props: { step: 'new', door: 'search' } }, 'tree:new')}>
            <Plus size={20} strokeWidth={1.7} aria-hidden />
          </button>}
        </div>
      )}
    </Sheet>
  );
}
