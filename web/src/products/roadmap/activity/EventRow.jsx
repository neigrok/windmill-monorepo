import React from 'react';
import { ActorAvatar, EventSentence, relativeTime } from './grammar.jsx';

export function EventRow({ event, nodesById, now, related, isNew, onHover, onLeave, onReveal }) {
  const step = event.standingStep(nodesById);
  return (
    <button
      type="button"
      className={`st-event ${step ? '' : 'st-event--static'} ${event.changes.length > 1 ? 'st-event--several' : ''} ${related ? 'st-event--rel' : ''} ${isNew ? 'st-event--new' : ''}`}
      onMouseEnter={step ? () => onHover?.(step.id) : undefined}
      onMouseLeave={step ? () => onLeave?.() : undefined}
      onClick={step ? () => onReveal?.(step.id) : undefined}
    >
      <ActorAvatar event={event} />
      <span className="st-event-text"><EventSentence event={event} nodesById={nodesById} /></span>
      <span className="st-event-time">{relativeTime(event.at, now)}</span>
    </button>
  );
}
