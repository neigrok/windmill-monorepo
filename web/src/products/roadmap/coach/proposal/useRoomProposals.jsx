// Coach's proposals in the roadmap room (§7; boards 07.1, 07.2, 08.1 and 08.2). A message's proposals stand as cards in
// its conversation. Review opens one over its roadmap: beside a docked Coach it is Preview, the proposal drawn on the Board
// or the Graph with the review bar under it; below the docking width it is the review sheet. The person's decisions are
// the domain's acts (`domain/apply.js`) run on the page's Coach's records: the review's opening, Apply, Reject, and the
// Undo of an Apply, which the room's band offers. No turn and no ability decides a proposal.

import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { HostUnavailable } from '../../../../platform/agent/turn.js';
import { Id } from '../../../../platform/domain-kit/entities.js';
import { useSyncRecords } from '../../../../platform/sync/react.js';
import { track } from '../../../../telemetry/beacon.js';
import { AbilityCodes } from '../../domain/abilities/answers.js';
import { ProposalReview } from '../../domain/abilities/review.js';
import { ApplyProposal, ProposalUndone, RejectProposal, ReviewProposal, SettleApplying, undoOutcome } from '../../domain/apply.js';
import { CoachProposal, shownProposal } from '../../domain/conversation.js';
import { RoadmapScopes } from '../../domain/roadmapRules.js';
import { t } from '../../i18n/index.js';
import { reportRoadmapFailure } from '../../reportFailure.js';
import { appliedChanges } from '../changeLine.js';
import { undoneLine } from '../receiptLine.js';
import { NO_STANDING, roomStanding } from '../roomStanding.js';
import { ProposalCard } from './ProposalCard.jsx';
import { ProposalPreview } from './ProposalPreview.js';
import { ReviewBar, ReviewSheet } from './Review.jsx';

// The refusals of an Apply or a review's opening a moment may lift; any other reads as the roadmap gone.
const WAITS = [AbilityCodes.roadmapUnavailable, AbilityCodes.roadmapNotReady];

// What a decided card says of itself, or null while the proposal is pending.
const outcomeOf = ({ proposal, state }) => (state === 'pending' ? null : state === 'applied' && proposal.undone ? 'undone' : state);

// `coach` is `useRoomCoach`'s, null where the room has none. `scene` is the room's Graph scene, `engine` its layout
// engine and `leaveStep` closes a step open over the room. It answers `slot`, what `RoomCoach` draws a message's
// proposals with; `board`, what the Board draws while Preview stands, `{ tree, completed, marks }`, else null;
// `previewing`, while the room is a picture of a suggestion and takes no edit; and `chrome`, the review bar or the review
// sheet.
export function useRoomProposals(coach, { scene, engine, leaveStep }) {
  const records = useSyncRecords('roadmap', RoadmapScopes.account);
  const [reviewing, setReviewing] = useState(null);
  const turns = coach?.turns ?? null;
  const latest = useRef(null);
  latest.current = { coach, leaveStep };

  // The roadmap as the room shows it now, as a turn's abilities read it, read when a card first asks.
  const standing = useMemo(() => {
    let read = null;
    return () => {
      if (!coach?.reading) return NO_STANDING;
      read ??= roomStanding(coach.reading, { held: coach.held, marks: coach.owner ? null : coach.progress });
      return read;
    };
  }, [coach?.reading, coach?.tree, coach?.progress, coach?.held, coach?.owner]);

  // A proposal as its card and its review read it over that roadmap: the review where its changes fold, with its
  // picture, else the record's own rows, the steps deleted since and the roadmap unmarked. A picture that cannot be built
  // reads as a proposal that no longer folds, with nothing drawn, and reports once. `released` reads it with the person's
  // held deletes gone, which is how it folds once they end.
  const reads = useMemo(() => new Map(), [standing, engine]);
  const unpictured = useRef(new Set());
  const readOf = (proposal, released = false) => {
    const key = `${proposal.id.record}:${released}`;
    if (reads.has(key)) return reads.get(key);
    const here = coach?.reading && engine && proposal.treeId === coach.treeId;
    const copy = released ? { ...standing(), held: [] } : standing();
    const changes = [...proposal.changes];
    const over = here ? ProposalReview.over(copy, proposal.treeId, changes) : null;
    let review = over !== null && 'review' in over ? over.review : null;
    let preview = null;
    if (here) {
      try { preview = new ProposalPreview({ review, tree: coach.tree, completed: coach.progress.completed, engine }); }
      catch (error) {
        if (!unpictured.current.has(proposal.id.record)) reportRoadmapFailure('roadmap-coach-apply', error);
        unpictured.current.add(proposal.id.record);
        review = null;
      }
    }
    const read = {
      rows: review?.rows ?? ProposalReview.recorded(copy, proposal.treeId, changes).rows,
      after: review?.after ?? null,
      deleted: review || !here ? [] : ProposalReview.deleted(copy, proposal.treeId, changes).deleted,
      preview,
    };
    reads.set(key, read);
    return read;
  };

  // A proposal as the device shows it now, `{ proposal, state }`: null where it draws none, or while the seat changes
  // under the page.
  const shownOf = useCallback((id) => turns.drawn((read) => {
    const proposal = read.repository(CoachProposal).find(new Id(id, CoachProposal), 'drawn');
    return proposal === null ? null : shownProposal(read, proposal);
  }), [turns]);
  // The proposal under review, and how its review reads it: with the person's held deletes gone where they alone keep
  // it from folding, as it folds once they end.
  const shown = useMemo(() => (reviewing === null || turns === null ? null : shownOf(reviewing.id)), [shownOf, reviewing?.id, records]);
  const view = shown === null ? null : readOf(shown.proposal, reviewing.refused === AbilityCodes.roadmapNotReady);

  // One of the domain's acts on the person's records. A seat that changed under it wrote nothing; any other failure
  // reports once.
  const act = useCallback(async (action) => {
    try { return await turns.records().act(action); }
    catch (error) {
      if (!(error instanceof HostUnavailable)) reportRoadmapFailure('roadmap-coach-apply', error);
      return null;
    }
  }, [turns]);
  const decided = (state, door) => { if (state !== 'pending') track('roadmap_proposal_decided', { decision: state, door }); };
  const refusedBy = (refusal) => (refusal.kind === 'other' && WAITS.includes(refusal.refused.code) ? refusal.refused.code : 'gone');

  // The review's opening on the copy: a proposal whose changes no longer fold is out of date at once, and one the domain
  // cannot open yet keeps the reason for the review to say.
  const opening = useCallback(async (id) => {
    const outcome = await act(new ReviewProposal(new Id(id, CoachProposal)));
    if (outcome === null) return;
    if (outcome.kind === 'committed') decided(outcome.result, 'review');
    setReviewing((now) => (now?.id === id ? { id, refused: outcome.kind === 'refused' ? refusedBy(outcome.refusal) : null } : now));
  }, [act]);

  // Review, on a card: over the proposal's roadmap, which the room brings up first where it shows another (§10).
  const review = useCallback((proposal) => {
    const now = latest.current;
    if (proposal.treeId !== now.coach.treeId) {
      now.coach.openRoadmap(proposal.treeId, { review: proposal.id.record, thread: proposal.threadId.record });
      return;
    }
    now.leaveStep();
    setReviewing({ id: proposal.id.record, refused: null });
    track('roadmap_proposal_review_opened');
    opening(proposal.id.record);
  }, [opening]);

  // A review carried here from the room of another roadmap opens once this room has read its own.
  const carried = useRef(coach?.carried?.review ?? null);
  useEffect(() => {
    if (carried.current === null || !coach?.reading || turns === null) return;
    const handed = shownOf(carried.current);
    carried.current = null;
    if (handed?.proposal.treeId === coach.treeId) review(handed.proposal);
  }, [coach?.reading, turns]);

  // The copy changed under an open review: where its pending proposal stops folding, the opening runs again.
  useEffect(() => {
    if (shown?.state === 'pending' && view.after === null && reviewing.refused === null) opening(reviewing.id);
  }, [standing]);

  // Coach closed, or the proposal gone from the device: the review goes with it.
  const open = coach?.open === true;
  useEffect(() => { if (reviewing !== null && (!open || shown === null)) setReviewing(null); }, [open, shown]);

  // The band's Undo of an Apply: the kit's Undo of the act takes the roadmap back, and the band says whether it did, once
  // the engine has settled it (`SeatRecords.undo`): on an account's copy as its server settled it, so a later write
  // another device made still stands; on the signed-out browser's own copy as the device draws it. Where it did, the
  // record says Undone: settled `applied` first where this device still holds its `applying` row, as an Undo pressed
  // before the Apply's own settle finds it, then marked; a mark that failed is tried once more, then reported.
  // `roadmap_proposal_undone` tells `undone` only where the record now says so.
  const undo = async (proposal, receipt) => {
    const band = (undone) => latest.current.coach.showToast(undoneLine(undone ? 1 : 0, 1), { act: 'coach', waits: true });
    let result;
    try { result = await turns.records().undo(receipt.undo); }
    catch (error) {
      if (error instanceof HostUnavailable) return;
      reportRoadmapFailure('roadmap-coach-apply-undo', error);
      band(false);
      return;
    }
    const outcome = undoOutcome(result);
    band(outcome === 'undone');
    if (outcome !== 'undone') {
      track('roadmap_proposal_undone', { outcome });
      return;
    }
    const mark = async () => {
      const records = turns.records();
      await records.act(new SettleApplying());
      await records.act(new ProposalUndone(proposal, result));
    };
    try { await mark(); }
    catch (first) {
      if (first instanceof HostUnavailable) return;
      try { await mark(); }
      catch (error) {
        if (!(error instanceof HostUnavailable)) reportRoadmapFailure('roadmap-coach-apply-undo', error);
        return;
      }
    }
    const shown = shownOf(proposal.record);
    if (shown !== null && outcomeOf(shown) === 'undone') track('roadmap_proposal_undone', { outcome });
  };

  // Apply, in the review alone. The act lands whole and the band offers its Undo; out of date, replaced or decided
  // elsewhere, the card says so; refused, nothing was written and the review says why.
  const apply = async () => {
    const proposal = shown.proposal.id;
    const count = view.rows.length;
    const outcome = await act(new ApplyProposal(proposal));
    if (outcome === null) return;
    if (outcome.kind === 'refused') {
      const code = refusedBy(outcome.refusal);
      setReviewing({ id: proposal.record, refused: code });
      track('roadmap_proposal_decided', { door: 'review', code });
      return;
    }
    setReviewing(null);
    if (outcome.kind === 'unchanged') {
      track('roadmap_proposal_decided', { door: 'review', code: 'already-decided' });
      return;
    }
    decided(outcome.result, 'review');
    if (outcome.result !== 'applied') return;
    // One Undo an Apply: a second press of the band's Undo asks nothing.
    let asked = false;
    const undoOnce = () => {
      if (asked) return;
      asked = true;
      undo(proposal, outcome.receipt);
    };
    latest.current.coach.showToast(appliedChanges(count), { act: 'coach', waits: true, action: { label: t('roadmap.common.undo'), run: undoOnce } });
    await act(new SettleApplying());
  };

  const reject = async (proposal, door) => {
    const outcome = await act(new RejectProposal(proposal));
    if (outcome?.kind === 'committed') decided(outcome.result, door);
    setReviewing((now) => (now?.id === proposal.record ? null : now));
  };

  // Preview draws on the room only what still folds, beside a docked Coach; the Graph's scene draws it while it stands
  // and gives the room's picture back when it ends.
  const drawn = view !== null && coach.frame === 'docked' && view.after !== null && shown.state === 'pending' ? view.preview : null;
  useEffect(() => {
    if (!scene) return;
    if (drawn) scene.showPreview(drawn.scene);
    else scene.clearPreview();
  }, [scene, drawn]);

  if (coach === null) return { slot: undefined, board: null, previewing: false, chrome: null };

  const facts = view === null ? null : { rows: view.rows, after: view.after, deleted: view.deleted, outcome: outcomeOf(shown), refused: reviewing.refused,
    onReject: () => reject(shown.proposal.id, 'review'), onApply: apply };
  return {
    board: drawn?.board ?? null,
    previewing: drawn !== null,
    slot: ({ proposals, titleOf }) => proposals.map((each) => {
      const read = readOf(each.proposal);
      const here = each.proposal.treeId === coach.treeId;
      return (
        <ProposalCard key={each.proposal.id.record} title={titleOf(each.proposal.treeId)} rows={read.rows} after={read.after} preview={read.preview}
          outcome={outcomeOf(each)} offered={!here || coach.owner} reviewing={reviewing?.id === each.proposal.id.record} docked={coach.frame === 'docked'}
          onReject={() => reject(each.proposal.id, 'card')} onReview={() => review(each.proposal)} onExit={() => setReviewing(null)} />
      );
    }),
    chrome: view === null ? null : coach.frame === 'docked'
      ? createPortal(<div className="st-coach-review-seat"><ReviewBar {...facts} onExit={() => setReviewing(null)} /></div>, coach.rootRef.current)
      : <ReviewSheet {...facts} title={coach.tree.title} preview={view.preview} onClose={() => setReviewing(null)} />,
  };
}
