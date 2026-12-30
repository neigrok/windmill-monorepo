// @ts-check

import { ActDecision, ActPlan, ScopedPlan } from '../../../platform/domain-kit/acts.js';
import { compareText } from '../../../platform/domain-kit/core/jcs.js';
import { recordKey } from '../../../platform/domain-kit/core/records.js';
import { Stamp } from '../../../platform/domain-kit/core/stamp.js';
import { DecodeError, EntityType, Fields, Id } from '../../../platform/domain-kit/entities.js';
import { Plan, Prediction, UndoRecipe, UndoTarget } from '../../../platform/domain-kit/plans.js';
import { Refused } from '../../../platform/domain-kit/refusals.js';
import { Check, Valid } from '../../../platform/domain-kit/validation.js';
import { Path, Violation } from '../../../platform/domain-kit/values.js';
import { RoadmapKind, RoadmapKindValue } from './kinds.js';
import { HeldRecord, Restore, RoadmapChecks, RoadmapLimits, RoadmapRefusals, RoadmapScopes, RoadmapSpecs, gone, notARoot, restoring, writeIn } from './roadmapRules.js';
import { RoadmapStep, StepsImport, readNote, readTree } from './steps.js';
import { StepMark, StepPointer } from './progress.js';
import { Folders, RoadmapTree } from './records.js';
import { CoachMessage, CoachProposal, CoachThread, forgetPictures } from './conversation.js';

/** @typedef {{ tree: string, step: string }} RoadmapParent */
/** @typedef {import('../../../platform/domain-kit/reading.js').Reader} Reader */
/** @typedef {import('../../../platform/domain-kit/entities.js').ViewRecord} ViewRecord */
/** @typedef {ViewRecord & { ru?: number }} ReceivedRecord */

// The step of another roadmap that owns a subtree, as its record and its meta both name it: null for a root.
/** @param {Fields} f */
function placeIn(f) {
  const parent = f.json('parent');
  const placed = parent !== null && typeof parent === 'object' && !Array.isArray(parent)
    && typeof parent.tree === 'string' && typeof parent.step === 'string';
  return placed ? { tree: String(parent.tree), step: String(parent.step) } : null;
}

// A roadmap in the person's list: the `tree` record that governs its scope. The client writes its birth,
// the folder a root is filed in and its death; its place under a step is the server's. A birth in no folder writes no
// field, so its folder is the registry's null until a filing writes it.
export class RoadmapValue {
  /**
   * @param {Id<RoadmapValue>} id
   * @param {{ parent?: RoadmapParent | null, folder?: string | null, born?: boolean }} [held]
   */
  constructor(id, { parent = null, folder = null, born = false } = {}) {
    this.id = id;
    this.parent = parent;
    this.folder = folder;
    this.born = born;
    Object.freeze(this);
  }

  /** @param {Id<RoadmapValue>} id @param {string | null} folder */
  static born(id, folder) { return new RoadmapValue(id, { folder, born: true }); }

  /** @param {string | null} folder */
  filedIn(folder) { return new RoadmapValue(this.id, { parent: this.parent, folder }); }

  fields() { return this.born && this.folder === null ? {} : { folder: this.folder }; }
}

/** @type {EntityType<RoadmapValue, string>} */
export const Roadmap = new EntityType({
  type: 'tree', scope: RoadmapScopes.account, heldRemoval: true,
  decode: (f) => new RoadmapValue(new Id(f.id, Roadmap), { parent: placeIn(f), folder: f.optionalString('folder') }),
  checks: [new Check('folder', (roadmap) => roadmap.filedIn(RoadmapSpecs.folder.applyOptional(roadmap.folder, new Path('folder'))))],
});

// A folder of the person's roadmaps (roadmap-service.md §5.5): its name, and the guide every roadmap filed in it reads
// before its own. Its acts are `folders.js`'s.
export class FolderValue {
  /**
   * @param {Id<FolderValue>} id
   * @param {{ name?: string, guide?: string }} [words]
   */
  constructor(id, { name = '', guide = '' } = {}) {
    this.id = id;
    this.name = name;
    this.guide = guide;
    Object.freeze(this);
  }

  /** @param {{ name?: string, guide?: string }} changes */
  with(changes) { return new FolderValue(this.id, { name: this.name, guide: this.guide, ...changes }); }

  fields() { return { name: this.name, guide: this.guide }; }
}

/** @type {EntityType<FolderValue, string>} */
export const Folder = new EntityType({
  type: 'folder', scope: RoadmapScopes.account, heldRemoval: true,
  decode: (f) => new FolderValue(new Id(f.id, Folder), { name: f.string('name', ''), guide: f.string('guide', '') }),
  checks: [
    new Check('name', (folder) => folder.with({ name: RoadmapSpecs.folderName.apply(folder.name, new Path('name')) })),
    new Check('guide', (folder) => folder.with({ guide: RoadmapSpecs.folderGuide.apply(folder.guide, new Path('guide')) })),
  ],
});

// The person's folders as their records hold them, each present while it is alive, as plain data.
/** @param {ViewRecord[]} records */
export function folderInputs(records) {
  return records.map((record) => {
    const { name, guide } = Folder.decode(Fields.record(record));
    return { id: String(record.id), present: record.life?.[0] === 'alive', born: record.born ?? null, name, guide };
  });
}

/** @param {ViewRecord[]} records */
export function readFolders(records) { return new Folders(folderInputs(records)); }

// A roadmap's own words and a root's visibility, the singleton of its tree scope. Its place, its reach, whether its guide
// is inherited and the roadmap a fork was copied from are the server's.
export class RoadmapMetaValue {
  /**
   * @param {Id<RoadmapMetaValue>} id
   * @param {{ title?: string, guide?: string, guideInherited?: boolean, root?: string | null, parent?: RoadmapParent | null, depth?: number,
   *   visibility?: string, reach?: string, forkedFrom?: string | null }} values
   */
  constructor(id, { title = '', guide = '', guideInherited = false, root = null, parent = null, depth = 0, visibility = 'private', reach = 'private',
    forkedFrom = null } = {}) {
    this.id = id;
    this.title = title;
    this.guide = guide;
    this.guideInherited = guideInherited;
    this.root = root;
    this.parent = parent;
    this.depth = depth;
    this.visibility = visibility;
    this.reach = reach;
    this.forkedFrom = forkedFrom;
    Object.freeze(this);
  }

  /** @param {{ title?: string, guide?: string, visibility?: string }} changes */
  with(changes) {
    return new RoadmapMetaValue(this.id, { title: this.title, guide: this.guide, guideInherited: this.guideInherited, root: this.root,
      parent: this.parent, depth: this.depth, visibility: this.visibility, reach: this.reach, forkedFrom: this.forkedFrom, ...changes });
  }

  fields() { return { title: this.title, guide: this.guide, visibility: this.visibility }; }

  static blank() { return new RoadmapMetaValue(new Id('meta', RoadmapMeta)); }
}

/** @type {EntityType<RoadmapMetaValue, null>} */
export const RoadmapMeta = new EntityType({
  type: 'meta', scope: null,
  decode: (f) => new RoadmapMetaValue(new Id(f.id, RoadmapMeta), {
    title: f.string('title', ''), guide: f.string('guide', ''), guideInherited: f.bool('guideInherited', false), root: f.optionalString('root'),
    parent: placeIn(f), depth: f.optionalInt('depth') ?? 0, visibility: f.string('visibility', 'private'), reach: f.string('reach', 'private'),
    forkedFrom: f.optionalString('forkedFrom'),
  }),
  checks: [
    new Check('title', (value) => value.with({ title: RoadmapSpecs.title.apply(value.title, new Path('title')) })),
    new Check('guide', (value) => value.with({ guide: RoadmapSpecs.guide.apply(value.guide, new Path('guide')) })),
    new Check('visibility', (value) => value.with({ visibility: RoadmapSpecs.visibility.apply(value.visibility, new Path('visibility')) })),
  ],
});

// One roadmap as a device's replica holds it, as the domain's normalized tree. `tree` reads its tree scope: the steps and
// links as `readTree` reads them, absent ones included, its meta, with the roadmap a fork was copied from, and its kinds. `overlay` reads its owner's overlay for
// the marks and pointers, null where the reader takes none (a roadmap someone else owns); `queued` are the overlay's
// records an entry the device still queues changes. `listed` is its record in the person's own list, null where it is
// not theirs, and says whether it is present, where it sits and the folder it is filed in; without it the meta says where,
// and it is filed in none. Whether it is read is `roadmapIsRead`'s.
// §5 Dates: the server has received a mark once no entry the device queues still changes it, and its time is its
// record's `ru`, the server's; a mark an entry still changes is the device's, timed by its stamp. A roadmap was last
// changed when the server last received a record of it: the newest `ru` among its record, its tree scope's and its
// overlay's; and it was last stamped at the time of the newest engine stamp among them as the device holds them, which
// orders a roadmap no server has received.
// Whether the device reads a roadmap: it holds the server's whole copy of it (`read`: the first pull of every scope it is
// read through has ended), or it holds records of its tree scope (`records`) and the device made it: it notes the roadmaps
// it made (`made`, its `made:<tree>` row), or the server has sent none of the records it holds, nor of its overlay
// (`overlaid`; none carries the server's `ru`). A roadmap the device made reads as read while each of its scopes boots,
// whatever order they boot in; of any other, a pull under way leaves it unread, whatever it has brought. It reads no
// record's fields, so a reading waiting on a pull asks it without reading the roadmap.
/** @param {{ records: ReceivedRecord[], overlaid: ReceivedRecord[], read: boolean, made: boolean }} held */
export function roadmapIsRead({ records, overlaid, read, made }) {
  return read || (records.length > 0 && (made || [...records, ...overlaid].every((record) => typeof record.ru !== 'number')));
}

/**
 * @param {string} id
 * @param {{ listed?: ReceivedRecord | null, tree: Reader, overlay?: Reader | null, queued?: { t: string, id: import('../../../platform/domain-kit/entities.js').RecordID }[], read?: boolean, made?: boolean }} held
 */
export function readRoadmap(id, { listed = null, tree, overlay = null, queued = [], read = true, made = false }) {
  const steps = readTree(id, tree);
  const records = /** @type {ReceivedRecord[]} */ ([...tree.views.drawn.values()]);
  const overlaid = /** @type {ReceivedRecord[]} */ (overlay ? [...overlay.views.drawn.values()] : []);
  const roadmap = listed ? Roadmap.decode(Fields.record(listed)) : null;
  const metaRecord = tree.repository(RoadmapMeta).record('meta', 'drawn');
  const meta = metaRecord ? RoadmapMeta.decode(Fields.record(metaRecord)) : RoadmapMetaValue.blank();
  const alive = (/** @type {ReceivedRecord} */ record) => record.life?.[0] === 'alive';
  const changing = new Set(queued.map((record) => recordKey(record.t, record.id)));
  const updatedAt = [listed, ...records, ...overlaid].reduce((latest, record) => (typeof record?.ru === 'number' && (latest === null || record.ru > latest)
    ? record.ru : latest), /** @type {number | null} */ (null));
  const stampedAt = [listed, ...records, ...overlaid]
    .flatMap((record) => (record === null ? [] : [record.born, record.life?.[1], ...Object.values(record.f ?? {}).map(([, stamp]) => stamp)]))
    .reduce((latest, stamp) => (typeof stamp === 'string' && (latest === null || Stamp.parse(stamp).ms > latest) ? Stamp.parse(stamp).ms : latest),
      /** @type {number | null} */ (null));
  return new RoadmapTree({
    id,
    present: listed === null || alive(listed),
    read: roadmapIsRead({ records, overlaid, read, made }) ? 'loaded' : 'unread',
    own: listed !== null,
    folder: roadmap?.folder ?? null,
    updatedAt,
    stampedAt,
    parent: roadmap ? roadmap.parent : meta.parent,
    meta: metaRecord ? { title: meta.title, guide: meta.guide, guideInherited: meta.guideInherited, root: meta.root ?? id, depth: meta.depth,
      visibility: meta.visibility, reach: meta.reach, forkedFrom: meta.forkedFrom } : null,
    nodes: steps.nodes,
    edges: steps.edges,
    kinds: records.filter((record) => record.t === RoadmapKind.type).map((record) => {
      const kind = RoadmapKind.decode(Fields.record(record));
      return { id: String(record.id), present: alive(record), born: record.born ?? null, hue: kind.hue, label: kind.label,
        description: kind.description, ord: kind.ord ?? '' };
    }),
    marks: overlaid.filter((record) => record.t === StepMark.type).map((record) => {
      const mark = StepMark.decode(Fields.record(record));
      const stamp = record.f?.mark?.[1] ?? null;
      return { node: String(record.id), status: mark.status, outOfOrder: mark.outOfOrder, stamp,
        recordedAt: changing.has(recordKey(record.t, record.id)) ? null : record.ru ?? null, deviceAt: stamp === null ? null : Stamp.parse(stamp).ms };
    }),
    pointers: overlaid.filter((record) => record.t === StepPointer.type).map((record) => ({
      node: String(record.id), present: alive(record), opens: StepPointer.decode(Fields.record(record)).opens, setAt: record.f?.opens?.[1] ?? null,
    })),
  });
}

// §5 Create a roadmap: the `tree` record, then its tree scope with the title, its kinds and the first steps, in chunks
// when the steps are many. Its kinds are the genesis kinds, or a legend of its own in its order (a pasted plan's or a
// quest's), each checked as a kind made is and none wearing a hue a kind before it wears. The device notes that it made
// the roadmap in its `made:<tree>` row, which `readRoadmap` reads. It may be born filed in a folder; one the device does not
// draw, deleted or never known, is gone. The engine drops the tree's intents when the record is
// refused. Its Undo is `roadmap.undoCreateRoadmap`, while the record, the tree and the
// owner's overlay of it are as it left them; each tree segment is journaled as that Undo's evidence, so its receipts
// prove the tree unchanged.
export class CreateRoadmap {
  /**
   * @param {string} title
   * @param {import('./steps.js').ImportedSteps} steps
   * @param {(import('./kinds.js').KindWords & { hue: string })[] | null} kinds its own legend, null for the genesis kinds
   * @param {string | null} folder the folder it is born in, null for none
   */
  constructor(title, steps = { steps: [], links: [] }, kinds = null, folder = null) {
    this.title = title;
    this.steps = steps;
    this.kinds = kinds;
    this.folder = folder;
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {import('../../../platform/domain-kit/acts.js').ActReader} read */
  load(read) {
    const folders = read.inScope(RoadmapScopes.account, (account) => readFolders(account.views.visible('drawn', Folder.type)));
    return { folders, moment: read.moment };
  }

  /**
   * @param {ReturnType<CreateRoadmap['load']>} loaded
   * @param {import('../../../platform/domain-kit/acts.js').ActIDSource} ids
   */
  decide({ folders, moment }, ids) {
    const meta = new Valid(RoadmapMetaValue.blank().with({ title: this.title }), moment, ['title']);
    if (this.folder !== null && folders.readAs(this.folder) === null) return gone(Folder.type, this.folder);
    const id = ids.mint(Roadmap, RoadmapScopes.account);
    const scope = RoadmapScopes.tree(String(id.record));
    const kinds = this.kinds === null
      ? RoadmapKindValue.genesis().map((kind) => new Valid(kind, moment))
      : this.kinds.map((_, index) => this.legendKind(index, ids.mint(RoadmapKind, scope), moment));
    const imported = new StepsImport(this.steps, new RoadmapTree({ id: String(id.record) }), null).planned(moment, ids, scope);
    const account = new Plan();
    account.create(new Valid(RoadmapValue.born(id, this.folder), moment));
    account.device(RoadmapScopes.made(String(id.record)), {});
    account.undoBy(UndoRecipe.command('roadmap.undoCreateRoadmap', { tree: String(id.record) },
      { unchangedCreatedRecords: [{ id, scope: null }], unchangedCreatedScopes: [scope] }));
    const opening = new Plan();
    opening.create(meta, { fields: ['title'] });
    for (const kind of kinds) opening.create(kind);
    const chunks = imported.chunks(1 + kinds.length);
    for (const unit of chunks[0] ?? []) unit.writeTo(opening, false);
    const later = chunks.slice(1).map((chunk) => {
      const plan = new Plan();
      for (const unit of chunk) unit.writeTo(plan, false);
      return new ScopedPlan(scope, plan);
    });
    for (const plan of [opening, ...later.map((segment) => segment.plan)]) plan.evidenceForUndo();
    return ActDecision.write(new ActPlan([new ScopedPlan(RoadmapScopes.account, account), new ScopedPlan(scope, opening), ...later]),
      { tree: id.record, steps: imported.ids });
  }

  // The legend's kind at `index` under the id minted for it, refused where a kind before it wears its hue or as a kind
  // made is refused, named by its place in the legend.
  /**
   * @param {number} index
   * @param {Id<RoadmapKindValue>} id
   * @param {import('../../../platform/domain-kit/time.js').Moment} moment
   */
  legendKind(index, id, moment) {
    const legend = this.kinds ?? [];
    const kind = legend[index] ?? { hue: '' };
    if (legend.slice(0, index).some((before) => before.hue === kind.hue)) {
      throw new Violation(RoadmapChecks.wornHue, new Path(`kinds.${index}.hue`), { kind: 'custom', custom: 'worn' });
    }
    try {
      return new Valid(new RoadmapKindValue(id, { hue: kind.hue, label: kind.label ?? '', description: kind.description ?? '', ord: `a${index}` }), moment);
    } catch (error) {
      if (error instanceof Violation) throw new Violation(error.rule, new Path(`kinds.${index}.${error.path.text}`), error.reason);
      throw error;
    }
  }
}

// What deleting the roots `roots` takes with them, as the device draws the account: every subtree under them, which goes
// with the step that owns it. The device's rows of each, its notes (§6) and that it made it, go at once, and an Undo within
// the hold does not bring them back. Roadmap Coach §9: the conversations about any of them and the proposals about them go
// in the same hold, in id order, conversations first; the server's rule takes their messages and write fates. The photos
// those conversations kept on this device go at once, as the notes do. A Coach record this build cannot read names no
// roadmap it can tell, so the delete leaves it to the server's rule (engine A.1) and goes on.
export class RoadmapRemoval {
  /**
   * @param {Reader} account
   * @param {Id<RoadmapValue>[]} roots
   */
  static read(account, roots) {
    const roadmaps = account.repository(Roadmap).all('drawn');
    const under = roots.map((root) => String(root.record));
    for (const id of under) {
      for (const each of roadmaps) {
        const subtree = String(each.id.record);
        if (each.parent?.tree === id && !under.includes(subtree)) under.push(subtree);
      }
    }
    /** @template {{ id: Id<any>, treeId: string | null }} E @param {EntityType<E, string>} type */
    const about = (type) => account.views.visible('drawn', type.type).flatMap((record) => {
      try {
        const value = type.decode(Fields.record(record));
        return value.treeId !== null && under.includes(value.treeId) ? [value.id] : [];
      } catch (error) {
        if (error instanceof DecodeError) return [];
        throw error;
      }
    }).sort(Id.compare);
    const conversations = about(CoachThread);
    return new RoadmapRemoval(roots, {
      rows: under.flatMap((tree) => [RoadmapScopes.landing(tree), RoadmapScopes.made(tree)]).filter((key) => account.device(key) !== null),
      conversations,
      messages: conversations.flatMap((thread) => account.repository(CoachMessage).children(thread, 'threadId', 'stored')),
      proposals: about(CoachProposal),
    });
  }

  /**
   * @param {Id<RoadmapValue>[]} roots
   * @param {{ rows: string[], conversations: Id<any>[], messages: import('./conversation.js').CoachMessageValue[], proposals: Id<any>[] }} taken
   */
  constructor(roots, { rows, conversations, messages, proposals }) {
    this.roots = roots;
    this.rows = rows;
    this.conversations = conversations;
    this.messages = messages;
    this.proposals = proposals;
    Object.freeze(this);
  }

  // Each root's death, then each conversation's and proposal's, in `plan`; the device's rows and photos let go at once.
  /** @param {Plan} plan */
  writeTo(plan) {
    for (const id of [...this.roots, ...this.conversations, ...this.proposals]) plan.remove(id);
    for (const key of this.rows) plan.device(key, null);
    forgetPictures(plan, this.messages);
  }
}

// §5 Delete a roadmap: held nine seconds, and permanent once the hold ends (R-7). A subtree goes with the step that owns
// it, so only a root's record is deleted here, and with it what `RoadmapRemoval` reads.
export class DeleteRoadmap {
  /** @param {string} tree */
  constructor(tree) {
    this.id = new Id(tree, Roadmap);
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {import('../../../platform/domain-kit/acts.js').ActReader} read */
  load(read) {
    return read.inScope(RoadmapScopes.account, (account) => ({
      roadmap: account.repository(Roadmap).find(this.id, 'drawn'),
      removal: RoadmapRemoval.read(account, [this.id]),
    }));
  }

  /** @param {ReturnType<DeleteRoadmap['load']>} loaded */
  decide({ roadmap, removal }) {
    if (roadmap === null) return ActDecision.unchanged(null);
    if (roadmap.parent !== null) return notARoot(this.id);
    const plan = new Plan();
    removal.writeTo(plan);
    return writeIn(RoadmapScopes.account, plan, null);
  }
}

// A roadmap's title or guide, written in its tree scope.
export class WriteRoadmap {
  /**
   * @param {string} tree
   * @param {{ title?: string, guide?: string }} changes
   */
  constructor(tree, changes) {
    this.scope = RoadmapScopes.tree(tree);
    this.changes = changes;
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {import('../../../platform/domain-kit/acts.js').ActReader} read */
  load(read) {
    return read.inScope(this.scope, (tree) => ({
      meta: tree.repository(RoadmapMeta).find(new Id('meta', RoadmapMeta), 'drawn') ?? RoadmapMetaValue.blank(),
      moment: tree.moment,
    }));
  }

  /** @param {ReturnType<WriteRoadmap['load']>} loaded */
  decide({ meta, moment }) {
    const valid = new Valid(meta.with(this.changes), moment, Object.keys(this.changes));
    const before = /** @type {Record<string, string>} */ (meta.fields());
    const changed = valid.checked.filter((name) => valid.written[name] !== before[name]);
    if (changed.length === 0) return ActDecision.unchanged(null);
    const plan = new Plan();
    plan.update(valid, { fields: changed });
    plan.undoBy(restoring(Restore.tree, META, changed));
    return writeIn(this.scope, plan, null);
  }
}

const META = new Id('meta', RoadmapMeta);

// The roadmaps of the account as the device holds them, and which steps that own a subtree are present: what a
// root's branch is, and which of its subtrees stand (D-3).
class Branches {
  /**
   * @param {import('../../../platform/domain-kit/acts.js').ActReader} read
   * @param {string} root
   */
  constructor(read, root) {
    const roadmaps = read.inScope(RoadmapScopes.account, (account) => account.repository(Roadmap).all('drawn'));
    this.roadmaps = new Map(roadmaps.map((roadmap) => [String(roadmap.id.record), roadmap]));
    this.root = root;
    const members = roadmaps.filter((roadmap) => this.under(roadmap));
    const parents = [...new Set(members.flatMap((roadmap) => roadmap.parent === null ? [] : [roadmap.parent.tree]))];
    /** @type {Set<string>} */
    this.present = new Set(parents.flatMap((tree) => read.inScope(RoadmapScopes.tree(tree), (scope) => members
      .filter((roadmap) => roadmap.parent?.tree === tree && scope.repository(RoadmapStep).find(new Id(roadmap.parent.step, RoadmapStep), 'drawn') !== null)
      .map((roadmap) => String(roadmap.id.record)))));
    this.members = members.map((roadmap) => String(roadmap.id.record));
    Object.freeze(this);
  }

  // A subtree whose places lead up to the root.
  /** @param {RoadmapValue} roadmap */
  under(roadmap) {
    const seen = new Set();
    let parent = roadmap.parent;
    while (parent !== null && !seen.has(parent.tree)) {
      if (parent.tree === this.root) return true;
      seen.add(parent.tree);
      parent = this.roadmaps.get(parent.tree)?.parent ?? null;
    }
    return false;
  }

  // The subtrees of the branch that stand: each step that owns one on the way down is present.
  standing() {
    /** @param {string} id @returns {boolean} */
    const stands = (id) => {
      const parent = this.roadmaps.get(id)?.parent ?? null;
      if (parent === null || !this.present.has(id)) return false;
      return parent.tree === this.root || stands(parent.tree);
    };
    return this.members.filter(stands).sort(compareText);
  }
}

// §4 a root's visibility: the owner's field, written under the gesture's stamp, so the newest choice stands. The
// server writes the reach of the root and of every standing subtree of its branch, predicted here under the tree's
// capture command.
export class SetVisibility {
  /**
   * @param {string} tree
   * @param {string} visibility
   */
  constructor(tree, visibility) {
    this.tree = tree;
    this.visibility = visibility;
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {import('../../../platform/domain-kit/acts.js').ActReader} read */
  load(read) {
    const branches = new Branches(read, this.tree);
    const meta = read.inScope(RoadmapScopes.tree(this.tree), (tree) => tree.repository(RoadmapMeta).find(META, 'drawn') ?? RoadmapMetaValue.blank());
    return { roadmap: branches.roadmaps.get(this.tree) ?? null, subtrees: branches.standing(), meta, moment: read.moment };
  }

  /** @param {ReturnType<SetVisibility['load']>} loaded */
  decide({ roadmap, subtrees, meta, moment }) {
    if (roadmap === null) return gone(Roadmap.type, this.tree);
    if (roadmap.parent !== null) return notARoot(roadmap.id);
    const valid = new Valid(meta.with({ visibility: this.visibility }), moment, ['visibility']);
    const { visibility } = valid.value;
    if (meta.visibility === visibility) return ActDecision.unchanged(null);
    const plan = Plan.running({ name: 'roadmap.captureTree', specs: [], args: {} }, [
      Prediction.write(META, { reach: visibility }),
      ...subtrees.map((subtree) => Prediction.write(META, { reach: visibility }, {}, RoadmapScopes.tree(subtree))),
    ]);
    plan.update(valid, { fields: ['visibility'] });
    plan.undoBy(restoring(Restore.tree, META, ['visibility']));
    return writeIn(RoadmapScopes.tree(this.tree), plan, null);
  }
}

// Where a subtree is planted: under the step `step` of the roadmap `tree`, as the device holds them, with its parent's
// meta and the step's pointer. `planting` is `roadmap.createSubtree`, predicted: the subtree's record, its meta and
// genesis kinds, and the step's `branch`; the device notes that it made the subtree, as it notes a roadmap.
export class SubtreePlace {
  /**
   * @param {{ inScope<T>(scope: string, body: (read: Reader) => T): T }} read
   * @param {string} tree
   * @param {string} step
   */
  static read(read, tree, step) {
    const roadmap = read.inScope(RoadmapScopes.account, (account) => account.repository(Roadmap).find(new Id(tree, Roadmap), 'drawn'));
    const { meta, held } = read.inScope(RoadmapScopes.tree(tree), (scope) => ({
      meta: scope.repository(RoadmapMeta).find(META, 'drawn') ?? RoadmapMetaValue.blank(), held: HeldRecord.read(scope.repository(RoadmapStep), new Id(step, RoadmapStep)),
    }));
    const pointer = read.inScope(RoadmapScopes.overlay(tree), (overlay) => overlay.repository(StepPointer).find(new Id(step, StepPointer), 'drawn'));
    return new SubtreePlace(tree, step, { roadmap, meta, held, pointer });
  }

  /**
   * @param {string} tree
   * @param {string} step
   * @param {{ roadmap: RoadmapValue | null, meta: RoadmapMetaValue, held: HeldRecord<import('./steps.js').RoadmapStepValue>,
   *   pointer: import('./progress.js').StepPointerValue | null }} held
   */
  constructor(tree, step, { roadmap, meta, held, pointer }) {
    this.tree = tree;
    this.step = step;
    this.roadmap = roadmap;
    this.meta = meta;
    this.held = held;
    this.pointer = pointer;
    Object.freeze(this);
  }

  get root() { return this.meta.root ?? this.tree; }

  /** @param {string} subtree */
  planting(subtree) {
    const scope = RoadmapScopes.tree(subtree);
    const parent = { tree: this.tree, step: this.step };
    const command = Plan.running({ name: 'roadmap.createSubtree', specs: [], args: { tree: this.tree, root: this.root, step: this.step, subtree } }, [
      Prediction.create(new Id(subtree, Roadmap), { parent }),
      Prediction.write(META, { root: this.root, parent, depth: this.meta.depth + 1, reach: this.meta.reach }, {}, scope),
      ...RoadmapKindValue.genesis().map((kind) => Prediction.create(kind.id, kind.fields(), scope)),
      Prediction.update(this.held.value.id, { branch: subtree }, RoadmapScopes.tree(this.tree)),
    ]);
    command.device(RoadmapScopes.made(subtree), {});
    return command;
  }
}

// §4 `roadmap.createSubtree`, planted where `SubtreePlace` says, so a subtree is made with no connection. A step this
// device holds as deleted, or knows only by its spent id, is revived first, and noted (§6); of the latter the device knows
// no subtree, so the server answers any it owns.
export class CreateSubtree {
  /**
   * @param {string} tree
   * @param {string} step
   */
  constructor(tree, step) {
    this.tree = tree;
    this.step = step;
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {import('../../../platform/domain-kit/acts.js').ActReader} read */
  load(read) {
    const place = SubtreePlace.read(read, this.tree, this.step);
    const note = place.held.absent ? read.inScope(RoadmapScopes.tree(this.tree), (scope) => readNote(this.tree, scope)) : null;
    return { place, note, moment: read.moment };
  }

  /**
   * @param {ReturnType<CreateSubtree['load']>} loaded
   * @param {import('../../../platform/domain-kit/acts.js').ActIDSource} ids
   */
  decide({ place, note, moment }, ids) {
    const { roadmap, held, pointer, meta } = place;
    if (roadmap === null) return gone(Roadmap.type, this.tree);
    if (!held.known) return gone(RoadmapStep.type, this.step);
    const step = held.value;
    if (step.branch !== null) return ActDecision.unchanged({ subtree: step.branch });
    const refused = (/** @type {string} */ code, /** @type {import('../../../platform/domain-kit/entities.js').RecordRef} */ subject) =>
      ActDecision.refuse(RoadmapRefusals.ofRefused(new Refused(code, subject, null, 'predicted')));
    if (pointer !== null) return refused('step-opens-a-tree', step.id.ref);
    if (meta.depth + 1 > RoadmapLimits.maxDepth) return refused('depth-limit', roadmap.id.ref);
    const subtree = String(ids.mint(Roadmap, RoadmapScopes.account).record);
    const command = place.planting(subtree);
    command.undoBy(UndoRecipe.command('roadmap.undoCreateSubtree', { tree: this.tree, step: this.step, subtree }, {
      ownedFields: [UndoTarget.field(step.id, 'branch', RoadmapScopes.tree(this.tree))],
      unchangedCreatedRecords: [{ id: new Id(subtree, Roadmap), scope: null }],
      unchangedCreatedScopes: [RoadmapScopes.tree(subtree)],
    }));
    const connected = new ScopedPlan(RoadmapScopes.account, command);
    const created = { subtree, root: place.root, revived: held.absent };
    if (note === null) return ActDecision.write(new ActPlan([connected]), created);
    const revival = held.reviving(new Valid(step, moment, []), []);
    revival.device(RoadmapScopes.landing(this.tree), note.adding({ revived: [this.step] }).json);
    return ActDecision.write(new ActPlan([new ScopedPlan(RoadmapScopes.tree(this.tree), revival), connected]), created);
  }
}

// R-8 Redo of creating a subtree: the Undo's inverse act, its sources by ordinal, given recipes of the product's own.
// `roadmap.redoCreateSubtree` plants a new subtree under `fresh` while the step's `branch` is still the one the Undo
// cleared, and the device notes that it made `fresh`, so it reads as read while its scopes boot; a step the creation
// revived is revived again. The Undo's sources walk the creation backwards: the command's inverse first, then the
// revival's restore.
/**
 * @param {{ tree: string, step: string, root: string, revived: boolean }} creation the creation's input and result
 * @param {string} fresh
 * @returns {{ index: number, scope: string, plan: Plan }[]}
 */
export function redoCreateSubtree({ tree, step, root, revived }, fresh) {
  const planted = new Plan();
  planted.undoBy(UndoRecipe.command('roadmap.redoCreateSubtree', { tree, root, step, subtree: fresh },
    { ownedFields: [UndoTarget.field(new Id(step, RoadmapStep), 'branch', RoadmapScopes.tree(tree))] }));
  planted.device(RoadmapScopes.made(fresh), {});
  if (!revived) return [{ index: 0, scope: RoadmapScopes.account, plan: planted }];
  const alive = new Plan();
  alive.undoBy(restoring(Restore.tree, new Id(step, RoadmapStep), [], { life: true }));
  return [{ index: 0, scope: RoadmapScopes.account, plan: planted }, { index: 1, scope: RoadmapScopes.tree(tree), plan: alive }];
}

