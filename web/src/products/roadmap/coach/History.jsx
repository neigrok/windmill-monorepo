// History (the iPhone's 11.7 and 11.7b, in the panel's parts): one list of every conversation, the open roadmap's first,
// each tagged with its roadmap, All roadmaps or the step it is about and with the proposal it made, and its day by the
// browser's clock. A row opens its conversation; its delete is held, with its Undo in the room's band.

import React, { useRef } from 'react';
import { ChevronRight, Trash2 } from 'lucide-react';
import { Id } from '../../../platform/domain-kit/entities.js';
import { FORMAT_LOCALE, capitalized } from '../../../platform/i18n/index.js';
import { track } from '../../../telemetry/beacon.js';
import { CoachThread } from '../domain/conversation.js';
import { t } from '../i18n/index.js';

const DATE = new Intl.DateTimeFormat(FORMAT_LOCALE, { day: 'numeric', month: 'short' });
const DAY_MS = 86_400_000;

// A conversation's day by the browser's clock: Today, Yesterday, or the day and month.
function dayWords(at, now = new Date()) {
  const midnight = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
  if (at >= midnight) return t('roadmap.coach.history.today');
  if (at >= midnight - DAY_MS) return t('roadmap.coach.history.yesterday');
  return capitalized(DATE.format(at));
}

// A row's tag: what the conversation is about, and the proposal it made, its changes counted and its state where it is
// not pending; one out of date by its state alone, since nothing of it can be applied.
function tagOf(row, about) {
  if (row.proposal === null) return about;
  if (row.proposal.state === 'stale') return t('roadmap.coach.history.proposalStale', { about });
  const outcome = { applied: () => (row.proposal.undone ? t('roadmap.coach.change.undone') : t('roadmap.coach.change.applied')),
    rejected: () => t('roadmap.coach.change.rejected'), replaced: () => t('roadmap.coach.history.replaced') }[row.proposal.state]?.() ?? null;
  if (outcome === null) return t('roadmap.coach.history.proposal', { about, count: row.proposal.changes });
  return t('roadmap.coach.history.proposalDecided', { about, count: row.proposal.changes, outcome });
}

// `history` is `CoachHistory.read`'s `{ current, other }`; `only` the roadmap the title's menu filters by, null for every
// roadmap; `aboutOf(scope)` words what a conversation is about and `titleOf(treeId)` names a roadmap.
export function History({ coach, history, only, aboutOf, titleOf, onOpen }) {
  const kept = (rows) => rows.filter((row) => only === null || row.treeId === only);
  const current = kept(history.current);
  const other = kept(history.other);
  const rows = useRef(null);

  // A row's delete: held nine seconds with its Undo in the band, refused while the conversation still answers, and said
  // where the store failed it, which the page's Coach reports. The row gone, focus stays in the list.
  const remove = async (row) => {
    let outcome;
    try { outcome = await coach.turns.deleteConversation(new Id(row.thread, CoachThread)); }
    catch {
      track('roadmap_coach_conversation_deleted', { outcome: 'failed' });
      coach.showToast(t('roadmap.coach.history.notDeleted'), { act: 'coach' });
      return;
    }
    if (outcome.kind === 'answering') {
      track('roadmap_coach_conversation_deleted', { outcome: 'answering' });
      coach.showToast(t('roadmap.coach.history.stillAnswering'), { act: 'coach' });
    }
    if (outcome.kind !== 'deleted') return;
    track('roadmap_coach_conversation_deleted', { outcome: 'deleted' });
    rows.current?.focus({ preventScroll: true });
    if (coach.chat.thread === row.thread) coach.show(null);
    coach.showToast(t('roadmap.coach.history.deleted'), { act: 'coach', holdMs: 9000, holdsDelete: true, action: { label: t('roadmap.common.undo'), run: () => {
      outcome.undo();
      track('roadmap_coach_conversation_deleted', { outcome: 'undone' });
    } } });
  };

  const list = (rows) => (
    <ul className="st-coach-rows">
      {rows.map((row) => {
        const about = aboutOf(row);
        return (
          <li key={row.thread} className="st-coach-row">
            <button type="button" className="st-coach-row-open" onClick={() => onOpen(row.thread)}>
              <span className="st-coach-row-words">
                <span className="st-coach-row-title">{row.title || about}</span>
                <span className="st-coach-row-detail">{tagOf(row, about)}</span>
              </span>
              {row.at !== null && <span className="st-coach-row-when">{dayWords(row.at)}</span>}
              <ChevronRight size={14} strokeWidth={2} aria-hidden />
            </button>
            <button type="button" className="st-coach-row-delete" aria-label={t('roadmap.coach.history.delete')} onClick={() => remove(row)}>
              <Trash2 size={16} strokeWidth={2} aria-hidden />
            </button>
          </li>
        );
      })}
    </ul>
  );

  return (
    <div ref={rows} className="st-coach-scroll st-coach-scroll--list" tabIndex={-1}>
      {current.length === 0 && other.length === 0 && (
        <p className="st-coach-rows-foot">
          {history.current.length + history.other.length === 0 ? t('roadmap.coach.history.empty') : t('roadmap.coach.history.emptyFor', { roadmap: titleOf(only) })}
        </p>
      )}
      {current.length > 0 && list(current)}
      {other.length > 0 && <h3 className="st-coach-rows-heading">{t('roadmap.coach.history.other')}</h3>}
      {other.length > 0 && list(other)}
    </div>
  );
}
