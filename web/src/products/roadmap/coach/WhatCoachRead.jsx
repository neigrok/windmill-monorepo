// What Coach read for one answer, made from the facts its message records of its calls and never from what a call
// answered: the line under the answer (boards 07.1 and 10.1) and the list it opens (the iPhone's 11.8), one row for each
// thing Coach used, in order, a step read twice once.

import React from 'react';
import { t } from '../i18n/index.js';

// The line under an answer: the roadmap Coach was told of and its steps, the person's own progress where it is their
// roadmap, the photo first where the question carried one; null where the turn recorded no context it read.
export function readLine(calls, { title, owner, photo }) {
  const context = calls?.find((call) => call.ability === 'context');
  if (!context || context.outcome !== 'ok') return null;
  const count = context.steps ?? 0;
  if (context.treeId === null) return t('roadmap.coach.read.lineAll', { count });
  if (photo) return t('roadmap.coach.read.linePhoto', { roadmap: title, count });
  if (owner && context.done != null) return t('roadmap.coach.read.lineProgress', { roadmap: title, count });
  return t('roadmap.coach.read.line', { roadmap: title, count });
}

// What Coach asked of a step it read: its fields in words, its line on the Board where it asked for none.
function fieldsRead(fields) {
  const named = { description: () => t('roadmap.coach.read.fieldDescription'), links: () => t('roadmap.coach.read.fieldLinks'),
    subtasks: () => t('roadmap.coach.read.fieldSubtasks'), prerequisites: () => t('roadmap.coach.read.fieldNeeds'), opens: () => t('roadmap.coach.read.fieldOpens') };
  const words = (fields ?? []).flatMap((field) => (named[field] ? [named[field]()] : []));
  return words.length > 0 ? words.join(' · ') : t('roadmap.coach.read.stepLine');
}

// `titleOf(treeId)` names a roadmap; `labelOf(treeId, stepId)` a step the room holds, null for one it does not, which is
// left out.
function rowsRead(calls, { titleOf, labelOf }) {
  const seen = new Set();
  return calls.filter((call) => call.outcome === 'ok').flatMap((call) => {
    const count = call.steps ?? 0;
    if ((call.ability === 'context' && call.treeId === null) || call.ability === 'list_trees') {
      return [{ title: t('roadmap.coach.read.roadmaps'), detail: t('roadmap.coach.read.roadmapsCount', { count }) }];
    }
    if (call.ability === 'context' || call.ability === 'get_tree') {
      return [{ title: titleOf(call.treeId), detail: call.done == null ? t('roadmap.coach.read.steps', { count }) : t('roadmap.coach.read.stepsDone', { count, done: call.done }) }];
    }
    if (call.ability === 'get_progress') return [{ title: t('roadmap.coach.read.progress'), detail: t('roadmap.coach.read.progressDone', { count }) }];
    if (call.ability === 'find_nodes') return [{ title: t('roadmap.coach.read.search'), detail: t('roadmap.coach.read.searchFound', { count }) }];
    if (call.ability === 'get_diagnostics') return [{ title: t('roadmap.coach.read.problems'), detail: t('roadmap.coach.read.problemsDetail') }];
    if (call.ability !== 'get_nodes') return [];
    return (call.nodeIds ?? []).flatMap((id) => {
      const label = labelOf(call.treeId, id);
      if (label === null || seen.has(id)) return [];
      seen.add(id);
      return [{ title: label, detail: fieldsRead(call.fields) }];
    });
  });
}

export function WhatCoachRead({ calls, titleOf, labelOf }) {
  return (
    <div className="st-coach-scroll st-coach-scroll--list">
      <ul className="st-coach-rows">
        {rowsRead(calls, { titleOf, labelOf }).map((row, index) => (
          <li key={index} className="st-coach-row">
            <span className="st-coach-row-words">
              <span className="st-coach-row-title">{row.title}</span>
              <span className="st-coach-row-detail">{row.detail}</span>
            </span>
          </li>
        ))}
      </ul>
      <p className="st-coach-rows-foot">{t('roadmap.coach.read.once')}</p>
    </div>
  );
}
