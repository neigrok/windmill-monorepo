import React from 'react';
import { Icon, Avatar } from '../../../design-system';
import { KIND_CSS, DEFAULT_NODE_COLOR } from '../theme.js';
import { COMPOSER, STEP_DETAIL, formatCount } from '../copy.js';
import { t } from '../i18n/index.js';
import { FORMAT_LOCALE } from '../../../platform/i18n/index.js';
import { kindName } from '../model/Legend.js';

const VERB_STYLE = {
  completed: { icon: 'check', bg: 'var(--kind-terracotta)', fg: 'var(--text-on-accent)' },
  unlocked: { icon: 'unlock', bg: 'var(--kind-olive)', fg: 'var(--text-on-accent)' },
  added: { icon: 'plus', bg: 'var(--color-bark)', fg: 'var(--text-on-accent)' },
  renamed: { icon: 'pencil', bg: 'var(--neutral-400)', fg: '#fff' },
  removed: { icon: 'minus', bg: 'var(--kind-brick)', fg: 'var(--text-on-accent)' },
  linked: { icon: 'link', bg: 'var(--color-bark)', fg: 'var(--text-on-accent)' },
  unlinked: { icon: 'unlink', bg: 'var(--kind-brick)', fg: 'var(--text-on-accent)' },
  recolored: { icon: 'palette', bg: 'var(--neutral-400)', fg: '#fff' },
  described: { icon: 'pencil', bg: 'var(--neutral-400)', fg: '#fff' },
  'added-kind': { icon: 'plus', bg: 'var(--color-bark)', fg: 'var(--text-on-accent)' },
  'removed-kind': { icon: 'minus', bg: 'var(--kind-brick)', fg: 'var(--text-on-accent)' },
  'renamed-kind': { icon: 'pencil', bg: 'var(--neutral-400)', fg: '#fff' },
  'described-kind': { icon: 'pencil', bg: 'var(--neutral-400)', fg: '#fff' },
  'recolored-kind': { icon: 'palette', bg: 'var(--neutral-400)', fg: '#fff' },
  'changed-guide': { icon: 'pencil', bg: 'var(--neutral-400)', fg: '#fff' },
  'renamed-roadmap': { icon: 'pencil', bg: 'var(--neutral-400)', fg: '#fff' },
};

export function relativeTime(at, now) {
  if (at == null) return '';
  const seconds = Math.max(0, Math.round((now - at) / 1000));
  if (seconds < 45) return t('roadmap.ago.now');
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return t('roadmap.ago.minutesCompact', { count: minutes });
  const hours = Math.round(minutes / 60);
  if (hours < 24) return t('roadmap.ago.hoursCompact', { count: hours });
  const days = Math.round(hours / 24);
  if (days < 7) return t('roadmap.ago.daysCompact', { count: days });
  return t('roadmap.ago.weeksCompact', { count: Math.round(days / 7) });
}

function VerbBadge({ verb, size = 13 }) {
  const style = VERB_STYLE[verb];
  if (!style) return null;
  return (
    <span className="st-event-badge" style={{ width: size, height: size, background: style.bg, color: style.fg }}>
      <Icon name={style.icon} size={Math.round(size * 0.62)} strokeWidth={3} />
    </span>
  );
}

export function ActorAvatar({ event, size = 22 }) {
  if (!event.actor) {
    return (
      <span className="st-event-avatar st-event-avatar--system" style={{ width: size, height: size }}>
        <Icon name={VERB_STYLE[event.verb]?.icon ?? 'sparkles'} size={Math.round(size * 0.52)} />
      </span>
    );
  }
  return (
    <span className="st-event-avatar" style={{ width: size, height: size }}>
      <Avatar name={event.actor} size={size} />
      <VerbBadge verb={event.verb} />
    </span>
  );
}

// A step by the name it stands under now, else by the one it was told with.
function StepLabel({ told, nodesById }) {
  const node = nodesById?.get(told?.nodeId);
  const label = (node ?? told)?.label || STEP_DETAIL.unnamed;
  if (!node) return <span className="st-event-obj st-event-obj--dead">{label}</span>;
  return (
    <span className="st-event-obj">
      <i style={{ background: KIND_CSS[node.color ?? told.kind ?? DEFAULT_NODE_COLOR]?.base }} />
      {label}
    </span>
  );
}

function KindLabel({ told }) {
  return (
    <span className="st-event-obj">
      {told.kind && <i style={{ background: KIND_CSS[told.kind]?.base }} />}
      {told.kind ? kindName({ label: told.label, hue: told.kind }) : told.label || COMPOSER.kind}
    </span>
  );
}

const PARTS = {
  renamed: t('roadmap.activity.partName'),
  described: t('roadmap.activity.partDescription'),
  recolored: t('roadmap.activity.partColor'),
  'renamed-kind': t('roadmap.activity.partName'),
  'described-kind': t('roadmap.activity.partDescription'),
  'recolored-kind': t('roadmap.activity.partColor'),
};
const PART_LIST = new Intl.ListFormat(FORMAT_LOCALE, { type: 'conjunction' });

// What a row says, a phrase each: every change, but one step changed in several ways once, with its parts, and so the kinds.
function phrases(changes) {
  const editsOf = (verbs) => changes.filter((change) => verbs.includes(change.verb));
  const stepEdits = editsOf(['renamed', 'described', 'recolored']);
  const kindEdits = editsOf(['renamed-kind', 'described-kind', 'recolored-kind']);
  const steps = new Set(stepEdits.flatMap((change) => change.named.map((told) => told.nodeId)));
  const kinds = new Set(kindEdits.flatMap((change) => change.named.map((told) => told.kindId)));
  const oneStep = stepEdits.length > 1 && steps.size === 1;

  return changes.flatMap((change) => {
    if (change === kindEdits[0]) return [{ verb: 'changed-kind', count: kinds.size, named: change.named, parts: partsOf(kindEdits) }];
    if (oneStep && change === stepEdits[0]) return [{ verb: 'changed', count: 1, named: change.named, parts: partsOf(stepEdits) }];
    if (kindEdits.includes(change) || (oneStep && stepEdits.includes(change))) return [];
    return [change];
  });
}

const partsOf = (edits) => PART_LIST.format(edits.map((change) => PARTS[change.verb]));

// One phrase: a sentence with its actor, or, with none, the plain words a row of several strings together too.
function phraseText({ verb, count, named, parts }, actor, nodesById) {
  const [told] = named;
  const shown = formatCount(count);
  const object = <StepLabel told={told} nodesById={nodesById} />;
  const from = <StepLabel told={told.from} nodesById={nodesById} />;
  const kind = <KindLabel told={told} />;
  switch (verb) {
    case 'completed': return actor ? t('roadmap.activity.completed', { actor, object }) : t('roadmap.activity.completedPlain', { object });
    case 'unlocked': return t('roadmap.activity.unlocked', { object });
    case 'added': return actor ? t('roadmap.activity.added', { actor, count, shown, object }) : t('roadmap.activity.addedPlain', { count, shown, object });
    case 'removed': return actor ? t('roadmap.activity.removed', { actor, count, shown, object }) : t('roadmap.activity.removedPlain', { count, shown, object });
    case 'renamed': return actor ? t('roadmap.activity.renamed', { actor, count, shown, object }) : t('roadmap.activity.renamedPlain', { count, shown, object });
    case 'described': return actor ? t('roadmap.activity.described', { actor, count, shown, object }) : t('roadmap.activity.describedPlain', { count, shown, object });
    case 'recolored': return actor ? t('roadmap.activity.recolored', { actor, count, shown, object }) : t('roadmap.activity.recoloredPlain', { count, shown, object });
    case 'changed': return actor ? t('roadmap.activity.changed', { actor, object, parts }) : t('roadmap.activity.changedPlain', { object, parts });
    case 'linked': return actor ? t('roadmap.activity.linked', { actor, count, shown, from, object }) : t('roadmap.activity.linkedPlain', { count, shown, from, object });
    case 'unlinked': return actor ? t('roadmap.activity.unlinked', { actor, count, shown, from, object }) : t('roadmap.activity.unlinkedPlain', { count, shown, from, object });
    case 'added-kind': return actor ? t('roadmap.activity.addedKind', { actor, count, shown, object: kind }) : t('roadmap.activity.addedKindPlain', { count, shown, object: kind });
    case 'removed-kind': return actor ? t('roadmap.activity.removedKind', { actor, count, shown, object: kind }) : t('roadmap.activity.removedKindPlain', { count, shown, object: kind });
    case 'changed-kind': return actor ? t('roadmap.activity.changedKind', { actor, count, shown, object: kind, parts }) : t('roadmap.activity.changedKindPlain', { count, shown, object: kind, parts });
    case 'changed-guide': return actor ? t('roadmap.activity.changedGuide', { actor }) : t('roadmap.activity.changedGuidePlain');
    case 'renamed-roadmap': {
      const title = <span className="st-event-obj">{told.label || t('roadmap.common.untitled')}</span>;
      return actor ? t('roadmap.activity.renamedRoadmap', { actor, object: title }) : t('roadmap.activity.renamedRoadmapPlain', { object: title });
    }
    // A verb this page does not know yet: what it was done to.
    default: return object;
  }
}

// What an act did: one phrase as a sentence, several one after another behind their actor.
export function EventSentence({ event, nodesById = null }) {
  const actor = event.actor && <b>{event.actor}</b>;
  if (event.summary) return <>{actor} {event.summary}</>;

  const said = phrases(event.changes);
  if (said.length === 1) return phraseText(said[0], actor, nodesById);

  const changes = said.map((phrase, index) => (
    <React.Fragment key={phrase.verb}>
      {index > 0 && ' · '}
      {phraseText(phrase, null, nodesById)}
    </React.Fragment>
  ));
  return actor ? t('roadmap.activity.several', { actor, changes }) : changes;
}
