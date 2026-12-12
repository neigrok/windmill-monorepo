// The owner's trees in a nested dialog, with phone inputs and Attach in the reach band: each top-level tree, opened by its
// leading chevron to the subtrees under it, the trees that would close a loop dimmed with the reason. Fork makes a
// readable tree the person's own before Attach can choose it.

import React, { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { Check, ChevronLeft, ChevronRight } from 'lucide-react';
import { Button } from '../../../design-system';
import { track } from '../../../telemetry/beacon.js';
import { handleMenuKey } from '../board/BoardControls.jsx';
import { boardKey } from '../shortcuts/shortcutMap.js';
import { ForkDoor } from '../share/ForkDoor.jsx';
import { OpeningGlyph } from '../OpeningMarks.jsx';
import { reportUnexpectedFailure } from '../reportFailure.js';
import { PickerSearch } from './PrerequisitePicker.jsx';
import { TreeChoices } from './TreeChoices.js';
import { coverBeneath, coverLayer, useComposerFocus, useComposerViewport } from './composerFocus.js';
import { LOAD_ERROR, ON_DEVICE, PICKER, backTo, formatCount, pickerFor, treeProgress } from '../copy.js';
import { t } from '../i18n/index.js';
import './composer.css';

// An address in the field is read once it has been still this long, or at once when it was pasted.
const ADDRESS_STILL_MS = 300;

// Why a dimmed row would close a loop, by `TreeChoices.loop`.
const LOOP_NOTES = {
  self: t('roadmap.treePicker.loopSelf'),
  holds: t('roadmap.treePicker.loopHolds'),
  opens: t('roadmap.treePicker.loopOpens'),
};

// `trees` reads the person's roadmaps a step of the tree `treeId` may open (`openable`) and the roadmap an address names
// (`read`) where they live (`place`: 'account' on the server, 'device' on this device, and then `signedIn`), from the
// device's copy: a read that fails is one the copy could not answer. `attachment(complete)` says what attaching a tree,
// complete or not, does to a hand's mark on the step: the steps it returns to Locked, or null where the step holds no
// mark. `onAttach(row)` sets the tree and answers whether the picker is done.
export function TreePicker({ step, treeId, standing, attachment, trees, layout, headingId, band, view, onAttach, onCancel }) {
  const phone = layout === 'phone';
  const { place } = trees;
  const onDevice = place === 'device';
  const layer = useRef(null);
  const region = useRef(null);
  const search = useRef(null);
  const rowList = useRef(null);
  const reported = useRef(new Set());
  const resolutions = useRef(new Map());
  const counted = useRef(new Set());
  const pasting = useRef(false);
  const committed = useRef(false);
  const [choices, setChoices] = useState(null);
  const [listFailed, setListFailed] = useState(false);
  const [listAttempt, setListAttempt] = useState(0);
  const [settled, setSettled] = useState(null);
  const [addressAttempt, setAddressAttempt] = useState(0);
  const [forking, setForking] = useState(false);
  const rowsId = useId();
  const viewport = useComposerViewport(phone);
  const trapTab = useComposerFocus(region, true, { restore: false });

  useLayoutEffect(() => {
    if (phone) return coverBeneath(layer.current);
    const host = region.current.closest('.st-step-picker-host');
    if (!host) return undefined;
    const restores = [];
    for (let branch = host; branch !== document.body; branch = branch.parentElement) {
      for (const sibling of branch.parentElement.children) {
        if (sibling !== branch) restores.push(coverLayer(sibling));
      }
    }
    return () => restores.forEach((restore) => restore());
  }, [phone]);

  useLayoutEffect(() => {
    if (!phone) search.current.focus({ preventScroll: true });
  }, [phone]);

  // A read the copy could not answer is handed on once per read, under the tags `read` and `reason: network`, where
  // `reportUnexpectedFailure` finds it unexpected.
  const readFailed = (read, error) => {
    if (reported.current.has(read)) return;
    reported.current.add(read);
    reportUnexpectedFailure('roadmap-tree-picker-load', error, { read, reason: 'network' });
  };
  // One `paste` event for each roadmap an address resolved to.
  const countPaste = (id, outcome) => {
    if (counted.current.has(id)) return;
    counted.current.add(id);
    track('roadmap_tree_attach', { step: 'paste', outcome, band, view, place });
  };

  // The list is read as the picker opens, again on Try again, and again when the trees it reads move from the device to
  // the account: what an address was read to answer then answers nothing.
  useEffect(() => {
    let wanted = true;
    resolutions.current = new Map();
    trees.openable(treeId).then(({ rows, authoritative }) => {
      if (!wanted) return;
      if (!authoritative) {
        readFailed('list', Object.assign(new Error('Roadmap list not read'), { status: 0 }));
        setListFailed(true);
        return;
      }
      setListFailed(false);
      const openable = rows.map((row) => ({ ...row, title: row.title?.trim() || t('roadmap.common.untitled'), done: row.done ?? 0, total: row.total ?? 0 }));
      setChoices((current) => (current ? current.listed(openable) : new TreeChoices({ rows: openable, from: treeId, standing })));
    });
    return () => { wanted = false; };
  }, [listAttempt, place]);

  // An address is read once the field has been still, at once when it was pasted, and once for each roadmap it names.
  const address = choices?.address ?? null;
  useEffect(() => {
    if (address === null) {
      setSettled(null);
      return undefined;
    }
    if (settled === address) return undefined;
    const timer = setTimeout(() => setSettled(address), ADDRESS_STILL_MS);
    return () => clearTimeout(timer);
  }, [address, settled]);

  useEffect(() => {
    if (settled === null) return undefined;
    const own = choices?.byId.get(settled);
    if (own) {
      countPaste(settled, 'own');
      // One that would close a loop chooses nothing: its dimmed row, shown under its trees, takes focus to be read with its reason.
      if (own.loops) rowList.current?.querySelector(`[data-tree-id="${settled}"]`)?.focus();
      return undefined;
    }
    const answered = (pasted) => setChoices((current) => (current?.address === settled ? current.resolved(pasted) : current));
    const known = resolutions.current.get(settled);
    if (known) {
      answered(known);
      return undefined;
    }
    let wanted = true;
    trees.read(settled).then((card) => ({ id: settled, card }), (error) => ({ id: settled, failed: true, error }))
      .then(({ error, ...pasted }) => {
        if (!pasted.failed) resolutions.current.set(settled, pasted);
        if (!wanted) return;
        if (pasted.failed) readFailed('paste', error);
        else countPaste(settled, pasted.card === null ? 'unreadable' : pasted.card.mine ? 'own' : 'readable');
        answered(pasted);
      });
    return () => { wanted = false; };
  }, [settled, addressAttempt]);

  const blocked = choices?.blocked ?? null;
  const listed = choices !== null && !listFailed;
  const addressFailed = listed && choices.failed;
  const mark = listed && !blocked && !addressFailed && choices.others
    ? attachment(Boolean(choices.chosenRow) && choices.chosenRow.total > 0 && choices.chosenRow.done === choices.chosenRow.total)
    : null;
  const known = listed && !choices.unresolved && !addressFailed;
  const context = known && choices.searched
    ? t('roadmap.treePicker.forMatches', { step, count: choices.count, shown: formatCount(choices.count) })
    : known && choices.rows.length > 0
      ? (onDevice
        ? t('roadmap.treePicker.forDeviceTrees', { step, count: choices.trees, shown: formatCount(choices.trees) })
        : t('roadmap.treePicker.forTrees', { step, count: choices.trees, shown: formatCount(choices.trees) }))
      : pickerFor({ step, total: null });
  const unmatched = known && choices.searched && choices.count === 0 && choices.outcome !== 'unreadable';
  const tabStop = choices?.shown.find((row) => row.id === choices.chosen)?.id ?? choices?.shown[0]?.id ?? null;
  // The rows shown under each tree, by the tree they stand in, '' for the top.
  const shownUnder = new Map();
  for (const row of choices?.shown ?? []) shownUnder.set(row.parent?.tree ?? '', [...shownUnder.get(row.parent?.tree ?? '') ?? [], row]);

  const narrow = (query) => {
    if (!choices) return;
    const next = choices.search(query);
    if (pasting.current && next.address) setSettled(next.address);
    pasting.current = false;
    setChoices(next);
  };
  const clear = () => {
    setChoices(choices.search(''));
    search.current.focus();
  };
  const retry = (read) => {
    track('roadmap_tree_attach', { step: 'retry', read, band, view, place });
    if (read === 'paste') {
      setChoices(choices.resolved(null));
      setAddressAttempt((count) => count + 1);
    } else {
      setListAttempt((count) => count + 1);
    }
    (phone ? region : search).current.focus({ preventScroll: true });
  };
  const attach = () => {
    if (committed.current) return;
    committed.current = onAttach(choices.chosenRow);
  };
  const fork = () => {
    track('roadmap_tree_attach', { step: 'fork', band, view, place });
    setForking(true);
  };
  // ↑ and ↓ walk the rows shown, → opens a row to its subtrees and ← closes it.
  const onRowsKey = (event) => {
    const id = event.target.closest('[role="radio"]')?.dataset.treeId;
    const row = id && choices.byId.get(id);
    if (row && (event.key === 'ArrowRight' || event.key === 'ArrowLeft')) {
      if (choices.holds(row) && choices.open.has(id) === (event.key === 'ArrowLeft')) setChoices(choices.toggle(id));
      event.preventDefault();
      return;
    }
    handleMenuKey(event, { root: rowList.current, selector: '[role="radio"]' });
  };
  // A row's name and count choose it, the rest of the row with them; its chevron only opens or closes it.
  const branch = (under) => (shownUnder.get(under) ?? []).map((row) => {
    const chosen = row.id === choices.chosen;
    const loop = choices.loop(row);
    const opened = choices.open.has(row.id);
    const group = `${rowsId}-${row.id}`;
    return (
      <React.Fragment key={row.id}>
        <div className={`st-tree-picker-item${chosen ? ' is-chosen' : ''}${loop ? ' is-loop' : ''}`} style={{ '--st-tree-depth': row.depth }}
          onClick={() => setChoices(choices.choose(row.id))}>
          {choices.holds(row)
            ? (
              <button type="button" tabIndex={-1} className="st-tree-picker-disclosure" aria-expanded={opened} aria-controls={opened ? group : undefined}
                aria-label={t('roadmap.treePicker.subtreesOf', { title: row.title })}
                onClick={(event) => { event.stopPropagation(); setChoices(choices.toggle(row.id)); }}>
                <ChevronRight size={16} strokeWidth={1.66667} absoluteStrokeWidth aria-hidden />
              </button>
            )
            : <span className="st-tree-picker-disclosure" aria-hidden />}
          {row.parent && <span className="st-tree-picker-mark"><OpeningGlyph face="open" size={16} /></span>}
          <button type="button" role="radio" data-tree-id={row.id} aria-checked={chosen} aria-disabled={loop ? 'true' : undefined}
            aria-describedby={loop ? `${group}-loop` : undefined} tabIndex={row.id === tabStop ? 0 : -1} className="st-tree-picker-choice">
            <span className="st-tree-picker-name">{row.title}</span>
            <span className="st-tree-picker-count">
              {row.parent && row.total === 0 ? t('roadmap.subtree.noSteps') : treeProgress(row)}{onDevice && <>{' · '}{ON_DEVICE}</>}
            </span>
          </button>
          {loop && <span id={`${group}-loop`} className="st-tree-picker-note">{LOOP_NOTES[loop]}</span>}
          {chosen && <Check className="st-tree-picker-check" size={16} strokeWidth={1.66667} absoluteStrokeWidth aria-hidden />}
        </div>
        {opened && shownUnder.has(row.id) && <div id={group} className="st-tree-picker-group">{branch(row.id)}</div>}
      </React.Fragment>
    );
  });
  const onKeyDown = (event) => {
    if (event.key === 'Escape') {
      event.preventDefault();
      event.stopPropagation();
      onCancel();
      return;
    }
    const typing = event.target.matches('input, textarea') || event.target.isContentEditable;
    if (boardKey(event, { typing }) === 'find') {
      event.preventDefault();
      event.stopPropagation();
      search.current.focus();
      return;
    }
    trapTab(event);
  };

  const searchField = (
    <PickerSearch inputRef={search} label={t('roadmap.treePicker.findTree')} value={choices?.query ?? ''} phone={phone}
      onChange={narrow} onClear={clear} onPaste={() => { pasting.current = true; }} />
  );
  const commit = blocked
    ? <button type="button" className="st-board-step-action st-board-step-action--primary" onClick={fork}>{t('roadmap.treePicker.forkTree')}</button>
    : <button type="button" className="st-board-step-action st-board-step-action--primary" disabled={!listed || !choices.attachable} onClick={attach}>{t('roadmap.treePicker.attach')}</button>;
  const closing = onDevice
    ? !trees.signedIn && <p className="st-board-tree-picker-fork">{t('roadmap.treePicker.deviceLine')}</p>
    : !blocked && <p className="st-board-tree-picker-fork">{t('roadmap.treePicker.forkFirst')}</p>;

  const page = (
    <div ref={region} tabIndex={-1} className={`st-board-picker st-board-tree-picker st-board-picker--${layout}`} onKeyDown={onKeyDown}
      role="dialog" aria-modal="true" aria-labelledby={headingId}>
      <header className="st-board-draft-heading">
        {phone
          ? <button className="st-board-draft-cancel" type="button" onClick={onCancel}>{PICKER.cancel}</button>
          : <button className="st-board-picker-back" type="button" aria-label={backTo({ screen: step })} onClick={onCancel}><ChevronLeft size={20} aria-hidden /></button>}
        <div className="st-board-picker-heading-copy">
          <h2 id={headingId}>{t('roadmap.treePicker.title')}</h2>
          {!phone && <p className="st-board-picker-context">{context}</p>}
        </div>
        {phone && <span className="st-board-draft-balance" />}
      </header>
      {phone ? <p className="st-board-picker-context">{context}</p> : searchField}
      <div className="st-board-picker-results" tabIndex={-1}>
        {listFailed && (
          <div className="st-board-tree-picker-unread" role="alert">
            <p>{t('roadmap.treePicker.loadFailed')}</p>
            <Button variant="secondary" onClick={() => retry('list')}>{LOAD_ERROR.action}</Button>
          </div>
        )}
        {addressFailed && (
          <div className="st-board-tree-picker-unread" role="alert">
            <p>{LOAD_ERROR.title}</p>
            <Button variant="secondary" onClick={() => retry('paste')}>{LOAD_ERROR.action}</Button>
          </div>
        )}
        {listed && choices.shown.length > 0 && (
          <div ref={rowList} className="st-tree-picker-rows" role="radiogroup" aria-labelledby={headingId} onKeyDown={onRowsKey}>
            {branch('')}
          </div>
        )}
        {blocked && (
          <>
            <div className="st-tree-picker-item is-blocked">
              <span className="st-tree-picker-disclosure" aria-hidden />
              <div role="radio" aria-checked="false" aria-disabled="true" className="st-tree-picker-choice">
                <span className="st-tree-picker-name">{blocked.title.trim() || t('roadmap.common.untitled')}</span>
                <span className="st-tree-picker-count">{blocked.author ? t('roadmap.treePicker.readableBy', { author: blocked.author }) : t('roadmap.treePicker.readable')}</span>
              </div>
            </div>
            <p className="st-board-tree-picker-line st-board-tree-picker-line--rule">{t('roadmap.treePicker.ownOnly')}</p>
          </>
        )}
        {listed && choices.outcome === 'unreadable' && <p className="st-board-tree-picker-line" role="status">{t('roadmap.treePicker.unreadable')}</p>}
        {listed && !choices.searched && !choices.others && <p className="st-board-tree-picker-line" role="status">{t('roadmap.treePicker.noOthers')}</p>}
        {unmatched && (
          <div className="st-board-picker-empty" role="status">
            <h3>{t('roadmap.treePicker.noMatch', { query: choices.query.trim() })}</h3>
            {choices.chosen !== '' && <p>{PICKER.selectionKept}</p>}
            <Button variant="secondary" onClick={clear}>{PICKER.clearSearch}</Button>
          </div>
        )}
        {mark && !unmatched && choices.outcome !== 'unreadable' && !choices.unresolved && (
          <p className="st-board-tree-picker-line">{t('roadmap.treePicker.markAside', { count: mark.length, shown: formatCount(mark.length) })}</p>
        )}
      </div>
      <footer className="st-board-picker-footer">
        {phone && closing}
        <div className="st-board-picker-actions">
          {phone ? searchField : <>{closing}<button type="button" className="st-board-step-action st-board-step-action--secondary" onClick={onCancel}>{PICKER.cancel}</button></>}
          {commit}
        </div>
      </footer>
      {forking && blocked && (
        <ForkDoor open presentation={phone ? 'sheet' : 'dialog'} treeId={blocked.id} signedIn stepCount={blocked.steps || null}
          onClose={() => setForking(false)}
          onForked={() => {
            setForking(false);
            setListAttempt((count) => count + 1);
            (phone ? region : search).current.focus({ preventScroll: true });
          }} />
      )}
    </div>
  );
  if (!phone) return page;
  return createPortal(<div ref={layer} style={viewport.style} className="st-board-composer-layer is-phone">{page}</div>, document.body);
}
