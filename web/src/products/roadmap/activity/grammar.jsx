import React from 'react';
import { Icon, Avatar } from '../../../design-system';
import { KIND_CSS, DEFAULT_NODE_COLOR } from '../theme.js';
import { STEP_DETAIL } from '../copy.js';
import { t } from '../i18n/index.js';

const VERB_STYLE = {
  started: { icon: 'play', bg: 'var(--kind-gold)', fg: 'var(--text-on-accent)' },
  completed: { icon: 'check', bg: 'var(--kind-terracotta)', fg: 'var(--text-on-accent)' },
  unlocked: { icon: 'unlock', bg: 'var(--kind-olive)', fg: 'var(--text-on-accent)' },
  added: { icon: 'plus', bg: 'var(--color-bark)', fg: 'var(--text-on-accent)' },
  renamed: { icon: 'pencil', bg: 'var(--neutral-400)', fg: '#fff' },
  removed: { icon: 'minus', bg: 'var(--kind-brick)', fg: 'var(--text-on-accent)' },
  // Structural deeds render from the event's own `summary`.
  linked: { icon: 'link', bg: 'var(--color-bark)', fg: 'var(--text-on-accent)' },
  unlinked: { icon: 'unlink', bg: 'var(--kind-brick)', fg: 'var(--text-on-accent)' },
  rerouted: { icon: 'shuffle', bg: 'var(--kind-gold)', fg: 'var(--text-on-accent)' },
  recolored: { icon: 'palette', bg: 'var(--neutral-400)', fg: '#fff' },
  described: { icon: 'pencil', bg: 'var(--neutral-400)', fg: '#fff' },
  'renamed-roadmap': { icon: 'pencil', bg: 'var(--neutral-400)', fg: '#fff' },
  'changed-guide': { icon: 'pencil', bg: 'var(--neutral-400)', fg: '#fff' },
  tidied: { icon: 'sparkles', bg: 'var(--kind-olive)', fg: 'var(--text-on-accent)' },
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

function ObjectLabel({ event, node }) {
  const label = (node ? node.label : event.label) || STEP_DETAIL.unnamed;
  if (!node) return <span className="st-event-obj st-event-obj--dead">{label}</span>;
  const kind = node.color ?? event.kind ?? DEFAULT_NODE_COLOR;
  return (
    <span className="st-event-obj">
      <i style={{ background: KIND_CSS[kind]?.base }} />
      {label}
    </span>
  );
}

export function EventSentence({ event, node }) {
  const object = <ObjectLabel event={event} node={node} />;
  const actor = event.actor ? <b>{event.actor}</b> : '';
  switch (event.verb) {
    case 'completed': return event.actor ? t('roadmap.activity.completed', { actor, object }) : t('roadmap.activity.completedUnknown', { object });
    case 'started': return t('roadmap.activity.started', { actor, object });
    case 'added': return t('roadmap.activity.added', { actor, object });
    case 'renamed': return t('roadmap.activity.renamed', { actor, object });
    case 'removed': return t('roadmap.activity.removed', { actor, object });
    case 'unlocked': return t('roadmap.activity.unlocked', { object });
    default: return event.summary ? <>{actor} {event.summary}</> : object;
  }
}
