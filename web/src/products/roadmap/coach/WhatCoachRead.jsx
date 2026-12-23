// What Coach read for one answer, made from the facts its message records of its calls and never from what a call
// answered: the line under the answer (boards 07.1 and 10.1) and the list it opens (the iPhone's 11.8), one row for each
// thing Coach used, in order, a step read twice once.

import React from 'react';
import { t } from '../i18n/index.js';

const READS = new Set(['list_trees', 'get_tree', 'get_nodes', 'find_nodes', 'get_progress', 'get_diagnostics']);

// The line under an answer: the roadmap Coach read and how many of its steps, each counted once and none said where it read
// none; the person's own progress where it is their roadmap and Coach read which steps are done; the photo first where the
// question carried one; and of more than one roadmap, how many. Null where Coach read nothing. A conversation from before
// Coach read for itself says what its turn was told, its first call, `context`.
export function readLine(calls, { titleOf, owner, photo }) {
  const ok = (calls ?? []).filter((call) => call.outcome === 'ok');
  const told = ok.filter((call) => call.ability === 'context');
  const reads = told.length > 0 ? told : ok.filter((call) => READS.has(call.ability));
  if (reads.length === 0) return null;

  const listed = reads.filter((call) => call.treeId === null);
  const named = [...new Set(reads.map((call) => call.treeId).filter((treeId) => treeId !== null))];
  if (listed.length > 0) return t('roadmap.coach.read.lineAll', { count: listed.reduce((sum, call) => sum + (call.steps ?? 0), 0) });
  if (named.length > 1) return t('roadmap.coach.read.lineAll', { count: named.length });

  const roadmap = titleOf(named[0]);
  const count = reads.reduce((sum, call) => sum + ((call.ability === 'context' ? call.steps : call.fresh) ?? 0), 0);
  if (photo) return t('roadmap.coach.read.linePhoto', { roadmap, count });
  if (owner && count > 0 && reads.some((call) => call.done != null)) return t('roadmap.coach.read.lineProgress', { roadmap, count });
  return t('roadmap.coach.read.line', { roadmap, count });
}

// What Coach asked of a step it read: its fields in words, its line on the Board where it asked for none.
function fieldsRead(fields) {
  const named = { description: () => t('roadmap.coach.read.fieldDescription'), links: () => t('roadmap.coach.read.fieldLinks'),
    subtasks: () => t('roadmap.coach.read.fieldSubtasks'), prerequisites: () => t('roadmap.coach.read.fieldNeeds'), opens: () => t('roadmap.coach.read.fieldOpens') };
  const words = (fields ?? []).flatMap((field) => (named[field] ? [named[field]()] : []));
  return words.length > 0 ? words.join(' · ') : t('roadmap.coach.read.stepLine');
}

// What Coach read of a roadmap: its steps, and how many are done where the read says; where it read none of them, what opens
// the roadmap.
function stepsRead(count, done) {
  if (count === 0) return t('roadmap.coach.read.opening');
  return done === null ? t('roadmap.coach.read.steps', { count }) : t('roadmap.coach.read.stepsDone', { count, done });
}

// `titleOf(treeId)` names a roadmap; `labelOf(treeId, stepId)` a step the room holds, null for one it does not, which is
// left out. A roadmap is one row however often it was read: one that comes whole, as its last read gave it; one that opened
// without its steps, by the pages of them read since.
function rowsRead(calls, { titleOf, labelOf }) {
  const seen = new Set();
  const ok = calls.filter((call) => call.outcome === 'ok');
  return ok.flatMap((call) => {
    const count = call.steps ?? 0;
    if ((call.ability === 'context' && call.treeId === null) || call.ability === 'list_trees') {
      return [{ title: t('roadmap.coach.read.roadmaps'), detail: t('roadmap.coach.read.roadmapsCount', { count }) }];
    }
    if (call.ability === 'context' || (call.ability === 'get_tree' && call.fresh == null)) {
      return [{ title: titleOf(call.treeId), detail: stepsRead(count, call.done ?? null) }];
    }
    if (call.ability === 'get_tree') {
      if (seen.has(call.treeId)) return [];
      seen.add(call.treeId);
      const answers = ok.filter((each) => each.ability === call.ability && each.treeId === call.treeId);
      const pages = answers.some((each) => each.steps === 0) ? answers.filter((each) => each.steps !== 0) : answers.slice(-1);
      const done = pages.some((each) => each.done == null) ? null : pages.reduce((sum, each) => sum + each.done, 0);
      return [{ title: titleOf(call.treeId), detail: stepsRead(pages.reduce((sum, each) => sum + each.steps, 0), done) }];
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
