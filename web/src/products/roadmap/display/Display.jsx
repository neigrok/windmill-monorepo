// Display ⌄: how the room shows its roadmap, for every role. On the Board from 744px it is the row's menu of Sort and Filter
// by kind, with one removable chip per kind filtered beside it (I.03, I.04); on the phone the dock's Display opens the same
// rows in a sheet (I.02). On the Graph from 744px it highlights a kind and turns the legend and the minimap on or off (I.09).
// The query a menu shows is the Board's among the kinds the roadmap wears; its changes reach the host's unnarrowed query,
// so All also drops a kind no row offers any more.

import React, { useLayoutEffect, useRef, useState } from 'react';
import { ChevronDown, SlidersHorizontal, X } from 'lucide-react';
import { track } from '../../../telemetry/beacon.js';
import { BOARD_SORTS } from '../board/Board.js';
import { Sheet, sortBy, toggleKind } from '../board/BoardControls.jsx';
import { DISPLAY, LABELS, ROADMAP_ORDER_DETAIL, SORT_LABELS, displayNamed, removeFilter } from '../copy.js';
import { KIND_CSS } from '../theme.js';
import { MenuList, RoomMenu } from '../RoomMenu.jsx';
import './display.css';

function boardSections({ query, worn, onQuery }) {
  const sort = {
    id: 'sort', heading: LABELS.sort,
    rows: BOARD_SORTS.map((value) => ({
      id: value, role: 'menuitemradio', label: SORT_LABELS[value], detail: value === 'roadmap' ? ROADMAP_ORDER_DETAIL : null,
      checked: query.sort === value, run: () => sortBy(query, onQuery, value),
    })),
  };
  if (worn.length === 0) return [sort];
  const all = {
    id: 'all', role: 'menuitemcheckbox', label: LABELS.allKinds, checked: query.kinds.length === 0,
    run: () => {
      if (query.kinds.length > 0) track('roadmap_board_filter', { count: 0 });
      onQuery((current) => (current.kinds.length === 0 ? current : current.without('kinds')));
    },
  };
  const kinds = worn.map((kind) => ({
    id: kind.hue, role: 'menuitemcheckbox', label: kind.label, hue: kind.hue, checked: query.kinds.includes(kind.hue),
    run: () => toggleKind(query, onQuery, kind.hue),
  }));
  return [sort, { id: 'kinds', heading: LABELS.filterByKind, rows: [all, ...kinds] }];
}

function graphSections({ kinds, highlighted, onHighlight, overlays }) {
  const sections = [];
  if (kinds.length >= 2) {
    sections.push({ id: 'highlight', heading: DISPLAY.highlight, rows: [
      { id: 'all', role: 'menuitemradio', label: LABELS.allKinds, checked: highlighted === null, run: () => onHighlight(null) },
      ...kinds.map((kind) => ({
        id: kind.id, role: 'menuitemradio', label: kind.label, hue: kind.hue, checked: highlighted === kind.id, run: () => onHighlight(kind.id),
      })),
    ] });
  }
  const shown = [
    overlays.offered.legend && { id: 'legend', label: DISPLAY.legend, keys: 'L' },
    overlays.offered.minimap && { id: 'minimap', label: DISPLAY.minimap, keys: 'M' },
  ].filter(Boolean).map((overlay) => ({
    ...overlay, role: 'menuitemcheckbox', mark: 'switch', checked: overlays[overlay.id], run: () => overlays.toggle(overlay.id, 'menu'),
  }));
  if (shown.length > 0) sections.push({ id: 'show', heading: DISPLAY.show, rows: shown });
  return sections;
}

// `sort` other than Roadmap order leaves a dot on the closed opener and goes into its name.
function DisplayMenu({ sections, onOpen, sort = 'roadmap' }) {
  const sorted = sort !== 'roadmap';
  return (
    <RoomMenu label={DISPLAY.title} sections={sections} onOpen={onOpen} opener={({ open, ...wiring }) => (
      <button type="button" className={`st-display-open${open ? ' is-open' : ''}`} aria-label={sorted ? displayNamed({ sort }) : undefined} {...wiring}>
        <SlidersHorizontal size={16} strokeWidth={1.33333} aria-hidden />
        <span>{DISPLAY.title}</span>
        {sorted && <span className="st-display-dot" aria-hidden />}
        <ChevronDown size={14} strokeWidth={1.33333} aria-hidden />
      </button>
    )} />
  );
}

// From 744px on the Board: a removable chip per kind filtered, then Display ⌄. A removed chip hands focus to the chip that
// took its place, or to Display once the last has gone.
export function BoardDisplay({ query: asked, worn, onQuery }) {
  const query = asked.among(worn.map((kind) => kind.hue));
  const box = useRef(null);
  const [handoff, setHandoff] = useState(null);
  const filtered = worn.filter((kind) => query.kinds.includes(kind.hue));
  useLayoutEffect(() => {
    if (handoff === null) return;
    setHandoff(null);
    const chips = box.current.querySelectorAll('.st-display-chip');
    (chips[Math.min(handoff, chips.length - 1)] ?? box.current.querySelector('.st-display-open'))?.focus();
  }, [handoff]);
  return (
    <div ref={box} className="st-display">
      {filtered.map((kind, index) => (
        <button key={kind.hue} type="button" className="st-display-chip" aria-label={removeFilter({ kind: kind.label })}
          onClick={() => {
            toggleKind(query, onQuery, kind.hue);
            setHandoff(index);
          }}>
          <span className="st-display-chip-dot" style={{ '--st-display-dot': KIND_CSS[kind.hue].base }} aria-hidden />
          <span>{kind.label}</span>
          <X size={14} strokeWidth={1.33333} aria-hidden />
        </button>
      ))}
      <DisplayMenu sections={boardSections({ query, worn, onQuery })} sort={query.sort} onOpen={() => track('roadmap_board_menu', { menu: 'sortFilter' })} />
    </div>
  );
}

// From 744px on the Graph: Highlight a kind, as the legend's rows do, and the overlays the room can show at its width.
export function GraphDisplay({ kinds, highlighted, onHighlight, overlays, band }) {
  return (
    <div className="st-display">
      <DisplayMenu sections={graphSections({ kinds, highlighted, onHighlight, overlays })}
        onOpen={() => track('roadmap_graph_display', { step: 'open', band })} />
    </div>
  );
}

// The phone dock's Display: a dot while the Board is narrowed or sorted, which its name says, and the Board's rows in a
// sheet over the Board.
export function PhoneDisplay({ query: asked, worn, onQuery }) {
  const query = asked.among(worn.map((kind) => kind.hue));
  const opener = useRef(null);
  const [host, setHost] = useState(null);
  const narrowed = query.kinds.length > 0 || query.sort !== 'roadmap';
  const close = () => {
    setHost(null);
    opener.current.focus();
  };
  return (
    <>
      <button ref={opener} type="button" className="st-display-tool" aria-label={displayNamed({ sort: query.sort, filtered: query.kinds.length > 0 })}
        aria-haspopup="dialog" aria-expanded={host !== null}
        onClick={() => {
          track('roadmap_board_menu', { menu: 'sortFilter' });
          setHost(opener.current.closest('.st-board'));
        }}>
        <SlidersHorizontal size={16} strokeWidth={1.33333} aria-hidden />
        {narrowed && <span className="st-display-tool-dot" aria-hidden />}
      </button>
      {host && (
        <Sheet host={host} variant="menu" title={DISPLAY.title} onClose={close}>
          <MenuList label={DISPLAY.title} sections={boardSections({ query, worn, onQuery })} />
        </Sheet>
      )}
    </>
  );
}
