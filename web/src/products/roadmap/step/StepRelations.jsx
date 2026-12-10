// The quiet line after the step's text (P.01, P.03): Requires n · Opens n · Branch · History n, each opening in place
// beneath the line, in the line's order, several at once; and Ask Coach at its end where the room has Coach. An item with
// nothing to show is absent; an owner's Requires stays, because it holds Edit requirements.

import React, { useId, useState } from 'react';
import { ChevronDown, ChevronRight, CircleCheck, Circle, Lock, Sparkle } from 'lucide-react';
import { Button } from '../../../design-system';
import { readNavigation } from '../../../shell/navigation.js';
import { ActivityLog } from '../activity/ActivityLog.js';
import { ActorAvatar, EventSentence, relativeTime } from '../activity/grammar.jsx';
import { t } from '../i18n/index.js';
import { COLUMN_TITLES, STATE_WORDS, STEP_DETAIL, formatCount, lockedStatus } from '../copy.js';
import { titleOf } from './StepFacts.js';
import { hashWithStep } from './stepAddress.js';

export const RELATIONS = ['requires', 'opens', 'branch', 'history'];
const HISTORY_SHOWN = 10;
export const STATE_GLYPHS = { done: CircleCheck, upNext: Circle, locked: Lock };

// `open` is the set of relations shown beneath the line and `regionId(name)` the id each region stands under, which the
// meta line's "to go" names too. `requirements` is the owner's Edit requirements: its trigger, and the picker while it
// stands. `onShowOnBoard` is the owner's Branch on a step that is not locked.
export function StepRelations({ facts, history, open, regionId, onToggle, onOpenStep, requirements = null, onShowOnBoard = null, onAskCoach = null, now = Date.now() }) {
  const headingId = useId();
  const nodeId = facts.id;
  const log = new ActivityLog(history);
  const events = log.forNode(nodeId).length;
  const counts = {
    requires: facts.prerequisites.length,
    opens: facts.unlocks.length,
    branch: null,
    history: events,
  };
  const present = {
    requires: facts.prerequisites.length > 0 || requirements !== null,
    opens: facts.unlocks.length > 0,
    branch: onShowOnBoard !== null,
    history: events > 0,
  };
  const labels = { requires: t('roadmap.step.requires'), opens: t('roadmap.step.opens'), branch: t('roadmap.step.branch'), history: STEP_DETAIL.sections.history };
  const shown = RELATIONS.filter((name) => present[name]);
  if (shown.length === 0 && !onAskCoach) return null;
  const regions = {
    requires: () => (
      <>
        {requirements?.editor ?? facts.prerequisites.map((related) => (
          <RelationRow key={related.id} related={related} need={facts.column === 'locked' && related.column !== 'done'} onOpen={onOpenStep} />
        ))}
        {requirements && !requirements.editor && requirements.trigger}
      </>
    ),
    opens: () => (
      <>
        {facts.unlocks.map((related) => <RelationRow key={related.id} related={related} onOpen={onOpenStep} />)}
        {facts.takesMark && facts.column === 'upNext' && facts.opens.length > 0 && (
          <p className="st-step-relation-note">{opensOutcome(facts.opens.length, facts.unlocks.length)}</p>
        )}
      </>
    ),
    branch: () => (
      <div className="st-step-branch">
        <p>{t('roadmap.step.branchLine', { lead: facts.leadHere, leadShown: formatCount(facts.leadHere), follow: facts.followFrom, followShown: formatCount(facts.followFrom) })}</p>
        <Button variant="secondary" size="sm" onClick={onShowOnBoard}>{t('roadmap.step.showOnBoard')}</Button>
      </div>
    ),
    history: () => <History log={log} nodeId={nodeId} now={now} />,
  };
  return (
    <section className="st-step-relations" aria-labelledby={headingId}>
      {/* The relations stand in the outline beside Only you, never under it: their own h3, which the eye reads as the line. */}
      <h3 id={headingId} className="st-step-hidden">{t('roadmap.step.related')}</h3>
      <div className="st-step-relation-line">
        <div className="st-step-relation-items">
          {shown.map((name) => (
            <button key={name} type="button" className="st-step-relation-item" aria-expanded={open.has(name)} aria-controls={regionId(name)}
              onClick={() => onToggle(name)}>
              <strong>{labels[name]}</strong>
              {counts[name] > 0 && <span>{formatCount(counts[name])}</span>}
              <ChevronDown size={16} aria-hidden />
            </button>
          ))}
        </div>
        {onAskCoach && (
          <button type="button" className="st-step-ask-coach" onClick={(event) => onAskCoach(event.currentTarget)}>
            <Sparkle size={16} aria-hidden />{t('roadmap.coach.askAboutStep')}
          </button>
        )}
      </div>
      {shown.filter((name) => open.has(name)).map((name) => (
        <div key={name} id={regionId(name)} role="region" aria-label={labels[name]} className={`st-step-relation st-step-relation--${name}`}>
          <h4 className="st-step-relation-heading">{labels[name]}</h4>
          {regions[name]()}
        </div>
      ))}
    </section>
  );
}

function opensOutcome(opened, total) {
  if (opened === total) return t('roadmap.step.opensAll', { count: opened, shown: formatCount(opened) });
  return t('roadmap.step.opensSome', { count: opened, shown: formatCount(opened) });
}

// A step this one needs or opens: a link to it that opens it in place as a new history entry, which Back returns from. A
// locked step's unmet needs are sunk, since they are the way through.
function RelationRow({ related, need = false, onOpen }) {
  const Glyph = STATE_GLYPHS[related.column];
  const location = readNavigation();
  const state = related.column === 'locked' ? lockedStatus({ toGo: related.toGo }) : COLUMN_TITLES[related.column];
  return (
    <a
      className={`st-step-relation-row${need ? ' is-need' : ''}`}
      href={`${location.pathname}${location.search}${hashWithStep(location.hash, related.id)}`}
      aria-label={t('roadmap.step.relatedLabel', { step: titleOf(related.step), state: STATE_WORDS[related.column] })}
      onClick={(event) => {
        if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey || event.button !== 0) return;
        event.preventDefault();
        onOpen(related.id);
      }}
    >
      <Glyph size={16} aria-hidden />
      <span className="st-step-relation-row-title">{titleOf(related.step)}</span>
      <span className="st-step-relation-row-state">{state}</span>
      <ChevronRight size={16} aria-hidden />
    </a>
  );
}

// The step's history, newest first by day, alike deeds in a row told once; past ten rows, Show all.
function History({ log, nodeId, now }) {
  const [all, setAll] = useState(false);
  const groups = log.groupedForNode(nodeId, now);
  const total = groups.reduce((sum, group) => sum + group.runs.length, 0);
  let left = all ? Infinity : HISTORY_SHOWN;
  const visible = groups.map((group) => {
    const runs = group.runs.slice(0, Math.max(0, left));
    left -= runs.length;
    return { ...group, runs };
  }).filter((group) => group.runs.length > 0);
  return (
    <>
      {visible.map((group) => (
        <div key={group.label} className="st-step-history-day">
          <h5>{group.label}</h5>
          <ul>
            {group.runs.map(({ event, count }) => (
              <li key={event.id} className="st-step-history-row">
                <ActorAvatar event={event} size={20} />
                <span className="st-step-history-sentence">
                  <EventSentence event={event} node={null} />
                  {count > 1 && ' '}
                  {count > 1 && <span>{t('roadmap.step.historyTimes', { count, shown: formatCount(count) })}</span>}
                </span>
                <time dateTime={event.at == null ? undefined : new Date(event.at).toISOString()}>{relativeTime(event.at, now)}</time>
              </li>
            ))}
          </ul>
        </div>
      ))}
      {!all && total > HISTORY_SHOWN && <button type="button" className="st-step-add" onClick={() => setAll(true)}>{t('roadmap.step.showAll')}</button>}
    </>
  );
}
