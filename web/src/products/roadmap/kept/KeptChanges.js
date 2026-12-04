// §6 The one list of what cannot land (flows 49 and 56, Kept on this browser): roadmap's notices as the domain reads them
// (`cannotLand`), the records the carry-over set aside in its ledger (§8.2, `carriedKept`), and the parts of each refused
// carry's notice a ledger keeps (`KeptNotice`), each in the list's words. A kept change names what it changed, holds the
// reason it cannot land and keeps every word the person wrote, which Copy takes. Every other notice is no refusal a
// person is shown: it is handed back as `unexpected`, by its code alone.

import { Id, compareText } from '../../../platform/domain-kit/entities.js';
import { CarriedConversations, KeptNotice, RefusedRoadmap } from '../domain/carry.js';
import { CoachMessage, CoachProposal, CoachThread } from '../domain/conversation.js';
import { cannotLand } from '../domain/landing.js';
import { RoadmapScopes } from '../domain/roadmapRules.js';
import { RoadmapMeta, Roadmap } from '../domain/roadmaps.js';
import { RoadmapStep } from '../domain/steps.js';
import { StepNote, Subtask } from '../domain/workspace.js';
import { t } from '../i18n/index.js';

// What a record's words are, by type: the field that names it, and every field the person writes words in, in reading
// order.
const WORDS = {
  node: { name: 'label', words: ['label', 'description'] },
  kind: { name: 'label', words: ['label', 'description'] },
  meta: { name: 'title', words: ['title', 'guide'] },
  subtask: { name: 'label', words: ['label'] },
  stepLink: { name: 'title', words: ['title', 'url'] },
  stepNote: { name: null, words: ['text'] },
};

// The record a change goes by when it wrote no name of its own: a step, a kind or the roadmap itself, and a step's note,
// mark and pointer their step, whose id they share.
const NAMED_BY = { node: 'node', kind: 'kind', meta: 'meta', stepNote: 'node', progress: 'node', pointer: 'node' };

// The names the device last read of what its roadmaps hold, by roadmap: a step's and a kind's label and the roadmap's
// title. A step's id is its roadmap's own, so the same id in another roadmap is another step.
export class RoadmapNames {
  static NONE = new RoadmapNames(new Map());

  constructor(names) {
    this.names = names;
    Object.freeze(this);
  }

  // Each roadmap's drawn records, `[roadmap id, records]`.
  static read(roadmaps) {
    const names = new Map();
    for (const [roadmap, records] of roadmaps) {
      for (const record of records) {
        const name = record.f?.[record.t === 'meta' ? 'title' : 'label']?.[0];
        if (typeof name === 'string' && name.trim()) names.set(RoadmapNames.key(roadmap, record.t, record.id), name.trim());
      }
    }
    return new RoadmapNames(names);
  }

  static key(roadmap, type, id) {
    return JSON.stringify([roadmap, type, id]);
  }

  // The roadmap a scope stands for: `tree/T` and `self/overlay/T` stand for T, the account's list for none.
  static roadmapOf(scope) {
    const [kind, ...rest] = scope.split('/');
    if (kind === 'tree') return rest.join('/');
    if (kind === 'self' && rest[0] === 'overlay') return rest.slice(1).join('/');
    return null;
  }

  of(scope, subject) {
    const roadmap = RoadmapNames.roadmapOf(scope);
    const by = NAMED_BY[subject?.t];
    if (roadmap === null || !by) return '';
    return this.names.get(RoadmapNames.key(roadmap, by, subject.id)) ?? '';
  }
}

export class KeptChange {
  // `reason` is the domain's for a notice (roadmapDeleted, capFilled, accessEnded or noteTooLong), or for a record the
  // carry-over set aside its ledger's: one of those, or pastBound for one it kept whole rather than cut short (§8.2).
  // `carriedFrom` names the old roadmap whose ledger holds a carried record, null for a notice.
  constructor({ id, reason, title, text, carriedFrom = null }) {
    this.id = id;
    this.reason = reason;
    this.title = title;
    this.text = text;
    this.carriedFrom = carriedFrom;
    Object.freeze(this);
  }

  // One notice the domain lists, in the list's words. Its title is the name the person wrote, else the one the device
  // last read (`named`); its text every word they wrote, the title's own only where it is all of them.
  static of({ id, reason, subject, values }, named, carriedFrom = null) {
    const words = WORDS[subject?.t] ?? { name: null, words: [] };
    const written = (field) => (typeof values[field] === 'string' ? values[field].trim() : '');
    const title = (words.name && written(words.name)) || named;
    const all = words.words.map(written).filter(Boolean);
    const text = (all.length > 1 ? all.filter((each) => each !== title) : all).join('\n\n');
    return new KeptChange({ id, reason, title, text, carriedFrom });
  }

  // A record the carry-over set aside (§8.2), as its ledger holds it: by the record it would have been, the values it
  // held and its reason. Its id is the ledger's, apart from every notice's.
  static carried({ old, id, reason, subject, values, named }) {
    return KeptChange.of({ id: `carry:${id}`, reason, subject, values }, named, old);
  }

  // The ledger's id of a carried record.
  get ledgerId() {
    return this.id.slice('carry:'.length);
  }

  // A change that carries words of its own, which the list shows and Copy takes; a mark, a pointer or a link carries none.
  get worded() {
    return this.text !== '';
  }
}

// Roadmap's notices read by the domain, then the records the carry-over set aside (`carried`, the domain's
// `carriedKept`): the kept changes, the notices in the order the engine wrote them, and each other notice's id and code.
export function keptChanges(notices, registry, names = RoadmapNames.NONE, carried = []) {
  const scopes = new Map(notices.map((notice) => [notice.id, notice.scope]));
  const { listed, unexpected } = cannotLand(notices, registry);
  return { kept: [...listed.map((each) => KeptChange.of(each, names.of(scopes.get(each.id), each.subject))), ...carried.map(KeptChange.carried)], unexpected };
}

// One part of a refused carry's notice the list keeps (flow 56): a sub-roadmap made signed out, a Coach chat about a
// roadmap the account does not hold, or what the carry could not apply (`kind` `subroadmap`, `coachChat`, `edits` or
// `coach`), with the row the domain reads of it (`row`, `KeptNotice.rows`), what it is called, how many of what it holds
// its row counts (steps, messages, or the edits its words list) and the words the list shows of it, each `{name, text}`,
// which Copy takes. `about` names the roadmap a chat is about, the one a sub-roadmap was made under or the one the carry
// could not apply to, '' where the device knows no name; `chat` says a Coach chat goes wherever the sub-roadmap goes.
export class KeptPart {
  constructor({ notice, row, kind, title, about = '', count, chat = false, words }) {
    this.id = `${notice.id}|${row.id}`;
    this.notice = notice;
    this.row = row;
    this.kind = kind;
    this.title = title;
    this.about = about;
    this.count = count;
    this.chat = chat;
    this.words = Object.freeze(words.map((each) => Object.freeze({ name: each.name, text: each.text })));
    Object.freeze(this);
  }

  // One kept notice's parts, none where no carry ledger keeps it, read over the engine's current views (`read`, a reader
  // of every scope).
  static read(read, notice) {
    const kept = KeptNotice.read(read, notice);
    if (kept === null) return [];
    const refused = String((notice.content?.d ?? []).find((delta) => delta.t === Roadmap.type)?.id ?? '');
    const placed = kept.ledger.to;
    const labelOf = (step) => (placed === null ? '' : read.inScope(RoadmapScopes.tree(placed),
      (scope) => scope.repository(RoadmapStep).find(new Id(step, RoadmapStep), 'drawn')?.label ?? ''));
    const roadmapTitle = placed === null ? '' : read.inScope(RoadmapScopes.tree(placed), (scope) => scope.repository(RoadmapMeta).find(new Id('meta', RoadmapMeta), 'drawn')?.title ?? '');
    const coach = CarriedConversations.of(notice, refused);
    const meta = (tree) => [...RefusedRoadmap.of(notice, tree, []).tree].find((record) => record.type === RoadmapMeta);
    const title = roadmapTitle || said(meta(refused), 'title');
    return kept.rows.map((row) => {
      if (row.part === 'subroadmap') {
        const part = kept.subroadmap(row.id);
        return new KeptPart({ notice, row, kind: 'subroadmap', title: row.title, about: row.parent, count: row.steps,
          chat: part.conversations.records.some((record) => record.type === CoachThread), words: stepWords(part.records) });
      }
      if (row.part === 'coachChat') {
        const thread = (record) => (record.type === CoachThread ? record.id : String(record.registers.threadId?.[0] ?? ''));
        const records = coach.others.filter((record) => thread(record) === row.id);
        return new KeptPart({ notice, row, kind: 'coachChat', title: chatTitle(records), about: said(meta(row.about), 'title'), count: row.messages,
          words: chatWords(records) });
      }
      if (row.id === 'coach') {
        return new KeptPart({ notice, row, kind: 'coach', title: chatTitle(coach.records), about: title,
          count: coach.records.filter((record) => record.type === CoachMessage).length, words: chatWords(coach.records) });
      }
      const words = editWords(RefusedRoadmap.of(notice, refused, []), labelOf);
      return new KeptPart({ notice, row, kind: 'edits', title, count: words.length || row.count, words });
    });
  }

  // The words block as Copy takes it: each name over its words, a blank line between them.
  get text() {
    return this.words.map(({ name, text }) => [name, text].filter(Boolean).join('\n')).join('\n\n');
  }
}

// A record's value as a notice holds it, a text one where it holds the field as text.
const said = (record, name) => {
  const value = record?.registers[name]?.[0] ?? record?.texts[name];
  return typeof value === 'string' ? value.trim() : '';
};
const born = (record) => record.life?.[1] ?? '';
const ordered = (a, b) => compareText(said(a, 'ord'), said(b, 'ord')) || compareText(a.id, b.id);
const CHAT_TITLE = 40;

// A sub-roadmap's steps in their order, each by its label over its description, its note and its subtasks, so Copy takes
// everything a Discard would take.
function stepWords(records) {
  const steps = records.tree.filter((record) => record.type === RoadmapStep && record.life?.[0] === 'alive').sort(ordered);
  return steps.map((step) => {
    const note = records.overlay.find((record) => record.type === StepNote && record.id === step.id);
    const subtasks = records.overlay.filter((record) => record.type === Subtask && record.life?.[0] !== 'dead'
      && String(record.registers.step?.[0] ?? '') === step.id && said(record, 'label')).sort(ordered)
      .map((subtask) => `${subtask.registers.done?.[0] === true ? '☑' : '☐'} ${said(subtask, 'label')}`);
    return { name: said(step, 'label') || t('roadmap.step.untitled'), text: [said(step, 'description'), said(note, 'text'), ...subtasks].filter(Boolean).join('\n') };
  });
}

// A conversation's title: its own, else its first question cut to forty characters.
function chatTitle(records) {
  const own = said(records.find((each) => each.type === CoachThread), 'title');
  if (own) return own;
  const first = records.filter((each) => each.type === CoachMessage && said(each, 'role') === 'person' && said(each, 'text'))
    .sort((a, b) => compareText(born(a), born(b)) || compareText(a.id, b.id))[0];
  const question = [...said(first, 'text')];
  return question.length > CHAT_TITLE ? `${question.slice(0, CHAT_TITLE).join('').trimEnd()}…` : question.join('');
}

// A conversation's words: each message by who said it, in the order they were made, a proposal a Coach message carried
// after it, as not applied.
function chatWords(records) {
  const messages = records.filter((record) => record.type === CoachMessage).sort((a, b) => compareText(born(a), born(b)) || compareText(a.id, b.id));
  return messages.flatMap((message) => {
    const own = { name: said(message, 'role') === 'coach' ? t('roadmap.kept.coach') : t('roadmap.kept.you'), text: said(message, 'text') };
    const proposal = records.find((record) => record.type === CoachProposal && String(record.registers.messageId?.[0] ?? '') === message.id);
    const changes = Array.isArray(proposal?.registers.changes?.[0]) ? proposal.registers.changes[0].length : 0;
    return proposal === undefined ? [own] : [own, { name: t('roadmap.kept.coach'), text: t('roadmap.kept.proposal', { count: changes, shown: String(changes) }) }];
  }).filter((each) => each.text !== '');
}

// The roadmap's own records the carry could not apply, each worded one by the name it took and what it says: a step made
// or renamed or described, a note, a subtask. Marks, pointers and links carry no words and are not listed.
function editWords(refused, labelOf) {
  const noticed = new Map(refused.tree.filter((record) => record.type === RoadmapStep).map((record) => [record.id, said(record, 'label')]));
  const label = (step) => noticed.get(step) || labelOf(step) || t('roadmap.step.untitled');
  return [...refused.tree, ...refused.overlay].flatMap((record) => {
    if (record.type === RoadmapStep && record.life?.[0] !== 'dead') {
      const named = said(record, 'label') || label(record.id);
      const described = said(record, 'description');
      if (record.made) return [{ name: t('roadmap.kept.newStep', { step: named }), text: described }];
      const before = labelOf(record.id);
      if (said(record, 'label') && before && before !== named) return [{ name: named, text: t('roadmap.kept.renamedFrom', { name: before }) }];
      return described ? [{ name: named, text: described }] : [];
    }
    if (record.type === StepNote && said(record, 'text')) return [{ name: t('roadmap.kept.stepNote', { step: label(record.id) }), text: said(record, 'text') }];
    if (record.type === Subtask && said(record, 'label')) return [{ name: t('roadmap.kept.subtask', { step: label(String(record.registers.step?.[0] ?? '')) }), text: said(record, 'label') }];
    return [];
  });
}

