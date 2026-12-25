import React, { useEffect, useState } from 'react';
import { Button } from '../../design-system/index.js';
import { failureReason } from './errors.js';
import { t } from './i18n/index.js';
import { arrivedLabel, nameOfMovement, proposalHref, recordHref, threadHref } from './log.js';
import {
  atomicLine, BELOW_FLOOR_LINE, collapseKept, conversationOf, CONVERSATION_VERB, countedLabel, diffRows,
  isPending, keptRunLabel, MID_WORKOUT_CAVEAT, OUT_OF_DATE_LINE, receiptLine,
  REVIEW_VERB, sourceLabel, stateChip, summaryLine, TURN_DOWN_VERB,
} from './proposals.js';
import { useGymRead } from './useGymRead.js';
import { useGymApi } from './gymRuntime.js';
import './coach/coach.css';

export function ProposalPreview({ routine, onExpand, log }) {
  const api = useGymApi();
  const id = routine.pendingProposal.id;
  const view = useGymRead(() => api.proposal(id), [id], { sync: true, ready: Boolean(api?.ready) });
  const changed = view.data ? diffRows(view.data).filter((row) => row.kind !== 'kept') : [];
  return <section className="gym-routine-review" aria-label={t('gym.proposals.pendingChangeTo', { name: routine.name })}>
    <header><span className="gym-proposal-name">{countedLabel(routine.pendingProposal)}</span><a className="gym-proposal-review" href={proposalHref(id)} onClick={(event) => { event.preventDefault(); onExpand(id); }}>{REVIEW_VERB}</a></header>
    {changed.length ? <ul className="gym-diff">{changed.slice(0, 3).map((row, index) => <li className={`gym-diff-row is-${row.kind}`} key={index}><DiffRow row={row} catalog={log.catalog} /></li>)}</ul> : <p className="gym-proposal-line">{summaryLine(routine.pendingProposal, routine.name)}</p>}
    {changed.length > 3 && <p className="gym-share-meta">{t('gym.proposals.moreChanges', { count: changed.length - 3 })}</p>}
  </section>;
}

export function ProposalPanel({ id, log, onChanged = null, onSettled = null, inConversation = false }) {
  const api = useGymApi();
  const view = useGymRead(() => api.proposal(id), [id], { sync: true, ready: Boolean(api?.ready) });
  const [settled, setSettled] = useState(null);
  useEffect(() => setSettled(null), [view.data]);
  const [busy, setBusy] = useState(null);
  const [expanded, setExpanded] = useState(() => new Set());
  const [refusal, setRefusal] = useState('');
  const [receiptNode, setReceiptNode] = useState(null);
  const proposal = settled ?? (view.phase === 'ready' ? view.data : null);
  const pending = proposal ? isPending(proposal) : false;
  // Decidable only while the domain reads its Apply as one it would take: out of date, or under a movement's floor, it
  // would be refused.
  const decidable = pending && !proposal.outOfDate && !proposal.underFloor;
  const removal = proposal?.intent === 'remove';
  const waitingRemoval = proposal?.removalOutcome === 'pending';
  const rows = proposal ? collapseKept(diffRows(proposal), expanded) : [];

  useEffect(() => {
    if (!receiptNode || !proposal?.removalOutcome || waitingRemoval) return;
    let visible = false;
    let showing = false;
    const shown = () => {
      if (!visible || document.visibilityState !== 'visible' || showing) return;
      showing = true;
      api.removalReceiptShown(id, proposal.removalOwner, proposal.removalOutcome).catch(() => { showing = false; });
    };
    const observer = new IntersectionObserver(([entry]) => { visible = entry.isIntersecting; shown(); });
    observer.observe(receiptNode);
    document.addEventListener('visibilitychange', shown);
    return () => { observer.disconnect(); document.removeEventListener('visibilitychange', shown); };
  }, [api, id, receiptNode, proposal?.removalOutcome, proposal?.removalOwner, waitingRemoval]);

  const decide = async (verb) => {
    if (busy || !decidable || waitingRemoval) return;
    setBusy(verb);
    setRefusal('');
    try {
      const answer = verb === 'apply' ? await api.applyProposal(id) : await api.dismissProposal(id);
      const stored = answer?.proposal ?? proposal;
      setSettled(stored);
      onSettled?.({ verb, proposal: stored });
      onChanged?.();
    } catch (error) {
      if (['proposal-superseded', 'proposal-settled', 'unknown-record', 'record-dead'].includes(error.code)) {
        view.refresh();
        onChanged?.();
      }
      setRefusal(error.sentence || t('gym.proposals.notDecided', { verb, reason: failureReason(error) }));
    } finally {
      setBusy(null);
    }
  };

  if (!proposal) return <article className="gym-coach-proposal">
    <p>{view.phase === 'loading' ? t('gym.proposals.opening') : view.phase === 'absent' ? t('gym.proposals.absent') : t('gym.proposals.loadFailed')}</p>
    {view.phase === 'failed' && <Button variant="secondary" onClick={view.retry}>{t('gym.common.retry')}</Button>}
    {refusal && <p role="alert">{refusal}</p>}
  </article>;

  return <article className={`gym-coach-proposal gym-proposal-inline is-${proposal.state}`}>
    <p className="gym-proposal-kicker">{proposal.baseName && <span className="gym-proposal-name">{proposal.baseName}</span>}<span>{`${proposal.baseName ? ' · ' : ''}${countedLabel(proposal)}`}</span></p>
    {proposal.source?.door !== 'ask' && <p className="gym-proposal-from">{t('gym.proposals.fromSource', { source: sourceLabel(proposal.source), arrived: arrivedLabel(proposal.createdAt) })}</p>}
    {!inConversation && conversationOf(proposal.source) && <a className="gym-proposal-thread" href={threadHref(conversationOf(proposal.source))}>{CONVERSATION_VERB}</a>}
    {log.session && decidable && !removal && <p className="gym-proposal-caveat">{MID_WORKOUT_CAVEAT}</p>}
    <ul className="gym-diff">{rows.map((row, index) => row.kind === 'kept-run'
      ? <li className="gym-diff-row is-kept-run" key={`run-${row.at}`}><button className="gym-diff-unfold" type="button" onClick={() => setExpanded((held) => new Set([...held, row.at]))}>{keptRunLabel(row.rows.length)} ›</button></li>
      : <li className={`gym-diff-row is-${row.kind}`} key={`${index}-${row.exerciseId ?? row.kind}`}><DiffRow row={row} catalog={log.catalog} unfold /></li>)}</ul>
    {waitingRemoval ? <p className="gym-coach-receipt" role="status">{t('gym.proposals.removalWaiting')}</p> : decidable ? <div className="gym-proposal-band">
      {removal
        ? <Button variant="danger" disabled={Boolean(busy)} onClick={() => decide('apply')}>{busy === 'apply' ? t('gym.coach.proposal.removing') : t('gym.coach.proposal.remove')}</Button>
        : <Button disabled={Boolean(busy)} onClick={() => decide('apply')}>{busy ? t('gym.proposals.saving') : t('gym.common.apply')}</Button>}
      <p className="gym-proposal-atomic">{proposal.intent === 'revise' ? t('gym.proposals.loggedSetsUnchanged') : atomicLine(proposal)}</p>
      <button type="button" className="gym-proposal-turn-down" disabled={Boolean(busy)} onClick={() => decide('dismiss')}>{TURN_DOWN_VERB}</button>
    </div> : pending ? <p className="gym-coach-receipt" role="status">{proposal.outOfDate ? OUT_OF_DATE_LINE : BELOW_FLOOR_LINE}</p>
      : <p className="gym-coach-receipt" role="status" ref={setReceiptNode}>{proposal.state === 'applied'
      ? receiptLine({ verb: 'apply', proposal }) : proposal.state === 'dismissed'
        ? receiptLine({ verb: 'dismiss', proposal }) : t('gym.proposals.stateNothingApplied', { state: stateChip(proposal) })}</p>}
    {(refusal || proposal.removalRefusal) && <p className="gym-proposal-refusal" role="alert"
      ref={proposal.removalOutcome === 'refused' ? setReceiptNode : null}>{refusal || proposal.removalRefusal}</p>}
  </article>;
}

export function DiffRow({ row, catalog, unfold = false }) {
  if (row.kind === 'renamed') {
    return (
      <>
        <span className="gym-diff-name">{t('gym.proposals.diffName')}</span>
        <span className="gym-diff-moves">
          <Move from={row.from} to={row.to} />
        </span>
      </>
    );
  }

  if (row.kind === 'reordered') {
    return (
      <>
        <span className="gym-diff-name">{t('gym.proposals.diffOrder')}</span>
        <span className="gym-diff-note">{t('gym.proposals.reorderedNote')}</span>
      </>
    );
  }

  const name = (
    <a className="gym-diff-name gym-movement-door" href={recordHref(row.exerciseId)}>
      {nameOfMovement(catalog, row.exerciseId)}
    </a>
  );

  if (row.kind === 'kept') {
    return (
      <>
        {name}
        <span className="gym-diff-note">{row.targets}</span>
      </>
    );
  }

  if (row.kind === 'added') {
    return (
      <>
        <span className="gym-diff-mark" aria-hidden="true">+</span>
        {name}
        <span className="gym-diff-note">
          {row.rest
            ? t('gym.proposals.addedWithRest', { targets: row.targets, rest: row.rest, place: row.follows ? 'after' : 'first', movement: row.follows ? nameOfMovement(catalog, row.follows) : '' })
            : t('gym.proposals.added', { targets: row.targets, place: row.follows ? 'after' : 'first', movement: row.follows ? nameOfMovement(catalog, row.follows) : '' })}
        </span>
      </>
    );
  }

  if (row.kind === 'removed') {
    return (
      <>
        <span className="gym-diff-mark" aria-hidden="true">−</span>
        {name}
        <span className="gym-diff-note">
          {row.kept ? t('gym.proposals.removedKept', { kept: row.kept }) : t('gym.proposals.removed')}
        </span>
      </>
    );
  }

  return (
    <>
      {name}
      <span className="gym-diff-moves">
        {row.moves.map((move) => (
          <span className="gym-diff-move" key={move.field}>
            <span className="gym-diff-field">{move.field === 'sets' ? '' : move.field}</span>
            <Move from={move.from} to={move.to} compact={move.field === 'sets'} />
          </span>
        ))}
      </span>
      {unfold && row.moves.filter((move) => move.ladder && (new Set(move.ladder.from).size > 1 || new Set(move.ladder.to).size > 1)).map((move) => (
        <SchemeUnfold key={move.field} ladder={move.ladder} />
      ))}
    </>
  );
}

export const UNFOLD_LADDER = t('gym.proposals.unfoldLadder');

function SchemeUnfold({ ladder }) {
  const [unfolded, setUnfolded] = useState(false);
  const count = Math.max(ladder.from.length, ladder.to.length);
  return (
    <>
      <button type="button" className="gym-diff-unfold" aria-expanded={unfolded} onClick={() => setUnfolded((held) => !held)}>
        {UNFOLD_LADDER}
      </button>
      {unfolded && (
        <ul className="gym-diff-ladder">
          {Array.from({ length: count }, (_, index) => (
            <li className="gym-diff-ladder-row" key={index}>
              <span className="gym-diff-ladder-ordinal">{index + 1}</span>
              <Move from={ladder.from[index] ?? '—'} to={ladder.to[index] ?? '—'} />
            </li>
          ))}
        </ul>
      )}
    </>
  );
}

function Move({ from, to, compact = false }) {
  const prefix = from.lastIndexOf(' · ');
  const after = compact && prefix > 0 && from.slice(0, prefix) === to.slice(0, prefix) ? to.slice(prefix + 3) : to;
  return (
    <>
      <span className="gym-diff-was">{from}</span>
      <span className="gym-diff-arrow" aria-hidden="true">→</span>
      <span className="gym-diff-is">{after}</span>
    </>
  );
}
