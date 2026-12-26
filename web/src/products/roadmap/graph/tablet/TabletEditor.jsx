import React, { useId } from 'react';
import { Icon, Card } from '../../../../design-system';
import { NodeAnnotation, ReadOnlyStateChip, SheetStateFruit, SheetRelations } from '../StepPanel.jsx';
import { KindChoice } from '../../board/BoardControls.jsx';
import { KIND_CSS, DEFAULT_NODE_COLOR } from '../../theme.js';
import { COMPOSER, STEP_DETAIL, deleteCostLine, openTreeLabel } from '../../copy.js';
import { OpeningGlyph } from '../../OpeningMarks.jsx';
import { useTreeDoor } from '../../room/useTreeVisit.js';
import { useStepName } from '../useStepName.js';
import { t } from '../../i18n/index.js';
import { kindChoices } from '../../model/Legend.js';

// A verb is as wide as its words and shares what is left of its row; one that finds no room there takes the next.
const verbBase = {
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
  gap: 'var(--space-2)',
  flex: '1 0 auto',
  minHeight: 44,
  padding: '0 var(--space-3)',
  borderRadius: 'var(--radius-pill)',
  fontFamily: 'var(--font-text)',
  fontSize: 'var(--text-sm)',
  fontWeight: 700,
  whiteSpace: 'nowrap',
  cursor: 'pointer',
};

const barkVerb = {
  ...verbBase,
  background: 'var(--surface-card)',
  border: '1.5px solid var(--color-bark)',
  color: 'var(--color-bark)',
};

// A locked step offers nothing; a completed one offers the reversal; everything else marks done.
// The root is included: blocking root completion would freeze all progress.
export function progressVerb(state) {
  if (state === 'complete') return 'uncomplete';
  if (state === 'locked') return null;
  return 'complete';
}

export function TabletEditor({ node, state, prerequisites = [], unlocks = [], completedAt, legend = [], deletable = true, onRename, onLeave, onAddStep, onConnect, onSetKind, onMarkDone, onUnmarkDone, onDelete, onJump }) {
  const name = useStepName({ node, onRename, onLeave });
  const openTree = useTreeDoor(node, 'panel');

  const currentKind = node.color ?? DEFAULT_NODE_COLOR;
  const hue = KIND_CSS[currentKind] ?? KIND_CSS[DEFAULT_NODE_COLOR];
  // A step that opens a tree is never marked here: its verb goes into the tree.
  const progress = node.opening ? null : progressVerb(state);
  const blocker = state === 'locked' ? prerequisites.find((prerequisite) => !prerequisite.complete)?.label : null;
  const showChip = state === 'complete' || state === 'locked';
  const hasDag = prerequisites.length > 0 || unlocks.length > 0;
  // What a delete takes or changes besides the step itself, null where that is nothing.
  const ownsSubtree = Boolean(node.opening?.owned);
  const deleteCost = ownsSubtree || unlocks.length > 0 ? deleteCostLine(unlocks.length, { subtree: ownsSubtree }) : null;
  const deleteCostId = useId();

  return (
    <div {...name.panel}>
    <Card style={{ maxHeight: '70vh', overflowY: 'auto' }}>
    <div style={{ display: 'flex', flexDirection: 'column', gap: 'var(--space-3)' }}>
      <div style={{ display: 'flex', alignItems: 'center', gap: 'var(--space-2)', minHeight: 34 }}>
        <SheetStateFruit state={state} hue={hue} />
        <label style={{ display: 'flex', alignItems: 'center', gap: 'var(--space-2)', flex: 1, minWidth: 0 }}>
          <textarea {...name.field} />
          <Icon name="pencil" size={15} />
        </label>
      </div>
      {showChip && (
        <div style={{ display: 'flex' }}>
          <ReadOnlyStateChip state={state} hue={hue} completedAt={completedAt} />
        </div>
      )}

      <NodeAnnotation description={node.description} links={node.links} />

      {blocker && (
        <div style={{ display: 'flex', alignItems: 'center', gap: 'var(--space-2)', padding: 'var(--space-3)', borderRadius: 'var(--radius-surface)', background: 'var(--surface-sunken)', fontSize: 'var(--text-sm)', color: 'var(--text-tertiary)' }}>
          <Icon name="lock" size={13} color="var(--text-tertiary)" />
          <span>{t('roadmap.step.finishToUnlock', { step: <strong style={{ color: 'var(--text-secondary)' }}>{blocker}</strong> })}</span>
        </div>
      )}

      <div style={{ display: 'flex', flexWrap: 'wrap', gap: 'var(--space-2)' }}>
        {progress && (
          <button
            type="button"
            style={progress === 'complete' ? { ...verbBase, background: hue.base, border: `1.5px solid ${hue.ring}`, color: 'var(--text-on-accent)' } : barkVerb}
            onClick={() => {
              if (progress === 'complete') return onMarkDone(node.id);
              onUnmarkDone(node.id);
            }}
          >
            <Icon name={progress === 'complete' ? 'check' : 'rotate-ccw'} size={16} />
            {progress === 'complete' ? t('roadmap.tablet.markDone') : t('roadmap.tablet.markNotDone')}
          </button>
        )}
        {openTree && (
          <button type="button" style={barkVerb} onClick={openTree}>
            <OpeningGlyph face={node.opening.face} size={16} />
            {openTreeLabel(node.opening)}
          </button>
        )}
        <button type="button" style={barkVerb} onClick={() => onAddStep(node.id)}>
          <Icon name="plus" size={16} />
          {t('roadmap.tablet.addStep')}
        </button>
        <button type="button" style={barkVerb} onClick={() => onConnect(node.id)}>
          <Icon name="git-branch-plus" size={16} />
          {t('roadmap.tablet.connect')}
        </button>
      </div>

      <div className="st-step-kind">
        <KindChoice
          kinds={kindChoices(legend)}
          value={currentKind}
          label={COMPOSER.kind}
          follow={false}
          onChoose={(choice) => { if (choice !== currentKind) onSetKind(node.id, choice); }}
        />
      </div>

      {deletable && (
        <div>
          <button
            type="button"
            aria-describedby={deleteCost ? deleteCostId : undefined}
            style={{ display: 'flex', alignItems: 'center', justifyContent: 'center', gap: 'var(--space-2)', width: '100%', minHeight: 44, padding: '0 var(--space-3)', border: 0, borderRadius: 'var(--radius-pill)', background: 'none', fontFamily: 'var(--font-text)', fontSize: 'var(--text-sm)', fontWeight: 700, color: 'var(--color-bark)', cursor: 'pointer' }}
            onClick={() => onDelete(node.id)}
          >
            <Icon name="trash-2" size={16} color="var(--color-bark)" />
            {STEP_DETAIL.deleteStep}
          </button>
          {deleteCost && (
            <p id={deleteCostId} style={{ margin: 0, textAlign: 'center', fontSize: 'var(--text-sm)', color: 'var(--text-tertiary)' }}>{deleteCost}</p>
          )}
        </div>
      )}

      {hasDag && <div style={{ height: 1, background: 'var(--border-subtle)', margin: 'var(--space-1) 0' }} />}
      <SheetRelations title={t('roadmap.step.needs')} items={prerequisites} onJump={onJump} />
      <SheetRelations title={STEP_DETAIL.unlocks} items={unlocks} onJump={onJump} />
    </div>
    </Card>
    </div>
  );
}
