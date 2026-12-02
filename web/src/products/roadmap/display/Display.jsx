// Display ⌄: how the room shows its roadmap, for every role. On the Board from 744px it is the row's menu of Sort and Filter
// by kind, with one removable chip per kind filtered beside it (I.03, I.04); on the phone the dock's Display opens the same
// rows in a sheet (I.02). On the Graph from 744px it highlights a kind and turns the legend and the minimap on or off (I.09).
// The query a menu shows is the Board's among the kinds the roadmap wears; its changes reach the host's unnarrowed query,
// so All also drops a kind no row offers any more.

import React, { useCallback, useContext, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ChevronDown, SlidersHorizontal, X } from 'lucide-react';
import { track } from '../../../telemetry/beacon.js';
import { BOARD_SORTS } from '../board/Board.js';
import { Sheet, sortBy, toggleKind, useFocusHandoff } from '../board/BoardControls.jsx';
import { RowTools } from '../identity/RoadmapIdentity.jsx';
import { DISPLAY, LABELS, ROADMAP_ORDER_DETAIL, SORT_LABELS, displayNamed, foldedKinds, removeFilter } from '../copy.js';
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

// `sort` other than Roadmap order leaves a dot on the closed opener and goes into its name. `opener` reaches the button.
function DisplayMenu({ sections, onOpen, sort = 'roadmap', opener = null }) {
  const sorted = sort !== 'roadmap';
  return (
    <RoomMenu label={DISPLAY.title} sections={sections} onOpen={onOpen} opener={({ open, ...wiring }) => (
      <button ref={opener} type="button" className={`st-display-open${open ? ' is-open' : ''}`} aria-label={sorted ? displayNamed({ sort }) : undefined} {...wiring}>
        <SlidersHorizontal size={16} strokeWidth={1.33333} aria-hidden />
        <span>{DISPLAY.title}</span>
        {sorted && <span className="st-display-dot" aria-hidden />}
        <ChevronDown size={14} strokeWidth={1.33333} aria-hidden />
      </button>
    )} />
  );
}

// From 744px on the Board, among the row's tools: a removable chip per kind filtered, then Display ⌄.
export function BoardDisplay({ query: asked, worn, onQuery }) {
  const query = asked.among(worn.map((kind) => kind.hue));
  const opener = useRef(null);
  return (
    <>
      <KindChips kinds={worn.filter((kind) => query.kinds.includes(kind.hue))} query={query} onQuery={onQuery} opener={opener} />
      <DisplayMenu sections={boardSections({ query, worn, onQuery })} sort={query.sort} opener={opener}
        onOpen={() => track('roadmap_board_menu', { menu: 'sortFilter' })} />
    </>
  );
}

// How many chips fit `room`, `gap` apart, with a +N chip `more` wide after them once any folds.
function chipsThatFit(widths, { room, gap, more }) {
  if (widths.reduce((sum, width) => sum + width, 0) + gap * (widths.length - 1) <= room) return widths.length;
  let used = more;
  let fitting = 0;
  while (fitting < widths.length && used + widths[fitting] + gap <= room) {
    used += widths[fitting] + gap;
    fitting += 1;
  }
  return fitting;
}

// The room on the row's tools for the chips and their +N: the tools' width less every other tool and the gap beside each.
// `widths` holds each kind's chip at its own width, as the unseen ruler draws them.
function measureSpace({ tools, own, ruler }) {
  const width = (element) => element.getBoundingClientRect().width;
  const gap = parseFloat(getComputedStyle(tools).columnGap);
  const others = [...tools.children].filter((child) => !own.includes(child) && child.getClientRects().length > 0);
  const marks = [...ruler.children];
  return {
    room: others.reduce((left, other) => left - width(other) - gap, width(tools)),
    gap,
    more: width(marks.at(-1)),
    widths: Object.fromEntries(marks.slice(0, -1).map((mark) => [mark.dataset.hue, width(mark)])),
  };
}

const sameSpace = (a, b) => a.room === b.room && a.gap === b.gap && a.more === b.more
  && Object.keys(a.widths).length === Object.keys(b.widths).length
  && Object.entries(b.widths).every(([hue, width]) => a.widths[hue] === width);

// One removable chip per kind while they fit the room the row's tools leave, the rest folded into a final +N that opens
// Display. The room is measured again whenever the tools change size or what they hold, Find unfolding among them. A
// removed chip hands focus to what takes its place: the next chip, else +N, else Display ⌄.
function KindChips({ kinds, query, onQuery, opener }) {
  const tools = useContext(RowTools);
  const list = useRef(null);
  const more = useRef(null);
  const ruler = useRef(null);
  const [space, setSpace] = useState(null);
  const handOff = useFocusHandoff(() => [...list.current.children, more.current, opener.current].filter(Boolean));
  const widths = kinds.map((kind) => space?.widths[kind.hue] ?? 0);
  const shown = space ? chipsThatFit(widths, space) : kinds.length;
  const folded = kinds.length - shown;

  const measure = useCallback(() => {
    if (!tools) return;
    const measured = measureSpace({ tools, own: [list.current, more.current, ruler.current], ruler: ruler.current });
    setSpace((current) => (current && sameSpace(current, measured) ? current : measured));
  }, [tools]);

  useLayoutEffect(measure);
  useEffect(() => {
    if (!tools) return undefined;
    const resized = new ResizeObserver(measure);
    const changed = new MutationObserver(measure);
    resized.observe(tools);
    resized.observe(list.current);
    changed.observe(tools, { childList: true, subtree: true });
    return () => {
      resized.disconnect();
      changed.disconnect();
    };
  }, [measure, tools]);

  return (
    <>
      <div ref={list} className="st-display-chips"
        style={{ flexBasis: widths.slice(0, shown).reduce((sum, width) => sum + width, 0) + (space?.gap ?? 0) * Math.max(shown - 1, 0) }}>
        {kinds.slice(0, shown).map((kind, index) => (
          <button key={kind.hue} type="button" className="st-display-chip" aria-label={removeFilter({ kind: kind.label })}
            onClick={() => {
              toggleKind(query, onQuery, kind.hue);
              handOff(index);
            }}>
            <ChipFace kind={kind} />
          </button>
        ))}
      </div>
      {folded > 0 && (
        <button ref={more} type="button" className="st-display-chip st-display-more" aria-haspopup="menu"
          aria-label={foldedKinds({ count: folded, all: shown === 0 })} onClick={() => opener.current.click()}>
          {`+${folded}`}
        </button>
      )}
      <span ref={ruler} className="st-display-ruler" aria-hidden="true">
        {kinds.map((kind) => <span key={kind.hue} className="st-display-chip" data-hue={kind.hue}><ChipFace kind={kind} /></span>)}
        <span className="st-display-chip st-display-more">{`+${kinds.length}`}</span>
      </span>
    </>
  );
}

function ChipFace({ kind }) {
  return (
    <>
      <span className="st-display-chip-dot" style={{ '--st-display-dot': KIND_CSS[kind.hue].base }} aria-hidden />
      <span>{kind.label}</span>
      <X size={14} strokeWidth={1.33333} aria-hidden />
    </>
  );
}

// From 744px on the Graph: Highlight a kind, as the legend's rows do, and the overlays the room can show at its width.
export function GraphDisplay({ kinds, highlighted, onHighlight, overlays, band }) {
  return (
    <DisplayMenu sections={graphSections({ kinds, highlighted, onHighlight, overlays })}
      onOpen={() => track('roadmap_graph_display', { step: 'open', band })} />
  );
}

// The phone dock's Display: a dot while the Board is narrowed or sorted, which its name says, and the Board's rows in a
// sheet over the Board. `opener` reaches its button, where a chip over the panes hands focus once the last has gone.
export function PhoneDisplay({ query: asked, worn, onQuery, opener }) {
  const query = asked.among(worn.map((kind) => kind.hue));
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
