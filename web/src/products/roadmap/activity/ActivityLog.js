import { t } from '../i18n/index.js';
import { FORMAT_LOCALE, capitalized } from '../../../platform/i18n/index.js';

// One act and its `changes`: by each verb, how many steps, links or kinds, the first of them `{ nodeId, from, kindId, label, kind }`.
// An event of the room's own names the one step it is about. Only a service older than `changes` leaves its `summary` to show.
export class ActivityEvent {
  constructor({ id, actor, at, changes, summary, verb, nodeId, label, kind }) {
    this.id = id;
    this.actor = actor || null; // A progress snapshot, an unlock and an edit made in an app name no actor.
    this.at = at ?? null; // epoch ms; null = no stamp
    this.changes = changes ?? [{ verb, count: 1, named: [{ nodeId, label: label ?? '', kind }] }];
    this.summary = changes ? null : summary ?? null;
  }

  get verb() {
    return this.changes[0].verb;
  }

  names(nodeId) {
    return this.changes.some((change) => change.named.some((told) => isAbout(told, nodeId)));
  }

  // The first step the act changed that still stands, which its row opens; null where none does.
  standingStep(nodesById) {
    const ids = this.changes.flatMap((change) => change.named.map((told) => told.nodeId));
    return nodesById.get(ids.find((id) => nodesById.has(id))) ?? null;
  }

  // The act as one step's history tells it: what it did to that step, and nothing of the others.
  aboutStep(nodeId) {
    if (this.summary) return this;
    const changes = this.changes.flatMap(({ verb, named }) => {
      const own = named.filter((told) => isAbout(told, nodeId));
      return own.length > 0 ? [{ verb, count: own.length, named: own }] : [];
    });
    return new ActivityEvent({ id: this.id, actor: this.actor, at: this.at, changes });
  }
}

const isAbout = (told, nodeId) => told.nodeId === nodeId || told.from?.nodeId === nodeId;

const DAY_MS = 86400000;

const alike = (a, b) => a.actor === b.actor && a.summary === b.summary && JSON.stringify(a.changes) === JSON.stringify(b.changes);

// Undated deeds first, then real instants ascending.
function chronological(a, b) {
  if (a.at == null && b.at == null) return 0;
  if (a.at == null) return -1;
  if (b.at == null) return 1;
  return a.at - b.at;
}

export class ActivityLog {
  constructor(events = []) {
    this.events = [...events].sort(chronological);
  }

  record(event) {
    this.events.push(event);
    return event;
  }

  get size() {
    return this.events.length;
  }

  recent(limit = Infinity) {
    const start = Math.max(0, this.events.length - limit);
    return this.events.slice(start).reverse();
  }

  // One step's history, newest first, each act told of that step alone.
  forNode(nodeId) {
    return this.events.filter((event) => event.names(nodeId)).map((event) => event.aboutStep(nodeId)).reverse();
  }

  // One step's history by day, newest first, each day's alike deeds that follow one another told once with how many
  // times: `{ label, runs: [{ event, count }] }`, the latest of each run standing for it.
  groupedForNode(nodeId, now) {
    return this.groupedByDay(now, this.forNode(nodeId)).map(({ label, events }) => ({
      label,
      runs: events.reduce((runs, event) => {
        const last = runs.at(-1);
        if (last && alike(last.event, event)) last.count += 1;
        else runs.push({ event, count: 1 });
        return runs;
      }, []),
    }));
  }

  groupedByDay(now, events = this.recent()) {
    const groups = [];
    let current = null;
    for (const event of events) {
      const label = dayLabel(event.at, now);
      if (!current || current.label !== label) {
        current = { label, events: [] };
        groups.push(current);
      }
      current.events.push(event);
    }
    return groups;
  }

  static fromTree(tree, states, completedAt = {}) {
    const completed = tree.topoOrder().filter((id) => states.get(id) === 'complete');
    return new ActivityLog(completed.map((id) => {
      const node = tree.nodesById.get(id);
      return new ActivityEvent({
        id: `seed-${id}`,
        verb: 'completed',
        nodeId: id,
        label: node.label,
        kind: node.color,
        at: completedAt[id] ?? null,
      });
    }));
  }
}

const MONTH_DAY = new Intl.DateTimeFormat(FORMAT_LOCALE, { month: 'short', day: 'numeric' });

function dayLabel(at, now) {
  if (at == null) return t('roadmap.activity.earlier');
  const startOfDay = (ms) => {
    const date = new Date(ms);
    date.setHours(0, 0, 0, 0);
    return date.getTime();
  };
  const days = Math.round((startOfDay(now) - startOfDay(at)) / DAY_MS);
  if (days <= 0) return t('roadmap.activity.today');
  if (days === 1) return t('roadmap.activity.yesterday');
  return capitalized(MONTH_DAY.format(at));
}
