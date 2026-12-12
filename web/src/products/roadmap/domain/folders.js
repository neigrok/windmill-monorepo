// @ts-check

import { ActDecision, ActPlan, ScopedPlan } from '../../../platform/domain-kit/acts.js';
import { EntityType, Fields, Id, compareText } from '../../../platform/domain-kit/entities.js';
import { Plan, UndoRecipe } from '../../../platform/domain-kit/plans.js';
import { Reader, Views } from '../../../platform/domain-kit/reading.js';
import { Refused } from '../../../platform/domain-kit/refusals.js';
import { Check, Valid } from '../../../platform/domain-kit/validation.js';
import { Path, Violation } from '../../../platform/domain-kit/values.js';
import { Restore, RoadmapChecks, RoadmapRefusals, RoadmapScopes, RoadmapSpecs, folderNameKey, gone, restoring, writeIn } from './roadmapRules.js';
import { RoadmapAccount } from './account.js';
import { RoadmapFolder } from './records.js';
import { Roadmap, RoadmapRemoval, readRoadmap } from './roadmaps.js';

/** @typedef {import('../../../platform/domain-kit/entities.js').ViewRecord} ViewRecord */
/** @typedef {import('../../../platform/domain-kit/acts.js').ActReader} ActReader */

// A folder of the person's roadmaps (roadmap-on-the-engine.md §4): its name, and the guide every roadmap filed in it
// reads before its own. Only a root is filed in one, in its `tree` record; a subtree is where its root is.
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

// A folder's record as the account reads it, present while it is alive.
/** @param {ViewRecord} record */
export function readFolder(record) {
  const { name, guide } = Folder.decode(Fields.record(record));
  return new RoadmapFolder({ id: String(record.id), present: record.life?.[0] === 'alive', born: record.born ?? null, name, guide });
}

// The folders the device draws, read as the account reads them, twins and all, beside `trees`.
/** @param {Reader} account @param {import('./records.js').RoadmapTree[]} [trees] */
function drawnFolders(account, trees = []) {
  return new RoadmapAccount(trees, { folders: account.views.visible('drawn', Folder.type).map(readFolder) });
}

// A name collides with that of another present folder the device draws (R9): refused where the person names it.
/** @param {string} name @param {FolderValue[]} others */
function checkNameFree(name, others) {
  const key = folderNameKey(name);
  if (others.some((other) => folderNameKey(other.name) === key)) {
    throw new Violation(RoadmapChecks.takenName, new Path('name'), { kind: 'custom', custom: 'taken' });
  }
}

// A new folder under a minted id, its name without the white space around it, never blank and no other folder's. Its Undo
// deletes it again while its own writes are all that changed it.
export class CreateFolder {
  /**
   * @param {string} name
   * @param {string} [guide]
   */
  constructor(name, guide = '') {
    this.name = name;
    this.guide = guide;
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {ActReader} read */
  load(read) {
    return read.inScope(RoadmapScopes.account, (account) => ({ folders: account.repository(Folder).all('drawn'), moment: account.moment }));
  }

  /**
   * @param {ReturnType<CreateFolder['load']>} loaded
   * @param {import('../../../platform/domain-kit/acts.js').ActIDSource} ids
   */
  decide({ folders, moment }, ids) {
    const id = ids.mint(Folder, RoadmapScopes.account);
    const valid = new Valid(new FolderValue(id, { name: this.name, guide: this.guide }), moment);
    checkNameFree(valid.value.name, folders);
    const plan = new Plan();
    plan.create(valid);
    plan.undoBy(UndoRecipe.createdRecord(Restore.account, id));
    return writeIn(RoadmapScopes.account, plan, String(id.record));
  }
}

// A folder's name or guide, as the folder the person sees: with twins, the name is written on every one of them, so they stay
// one folder, and the guide on the eldest, the one read. Each changed field is written alone; a folder the device does not
// draw is gone, and a name another folder holds is refused, while the folder's own in other capitals or spacing is not.
// Its Undo writes back what each field held, on every record it wrote.
export class ChangeFolder {
  /**
   * @param {string} folder
   * @param {{ name?: string, guide?: string }} changes
   */
  constructor(folder, changes) {
    this.id = new Id(folder, Folder);
    this.changes = changes;
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {ActReader} read */
  load(read) {
    return read.inScope(RoadmapScopes.account, (account) => {
      const folders = account.repository(Folder);
      const group = drawnFolders(account).sameFolder(String(this.id.record)).map((id) => /** @type {FolderValue} */ (folders.find(new Id(id, Folder), 'drawn')));
      return { folder: folders.find(this.id, 'drawn'), group, folders: folders.all('drawn'), moment: account.moment };
    });
  }

  /** @param {ReturnType<ChangeFolder['load']>} loaded */
  decide({ folder, group, folders, moment }) {
    if (folder === null) return gone(Folder.type, this.id.record);
    const { name, guide } = new Valid(folder.with(this.changes), moment, Object.keys(this.changes)).value;
    const [eldest] = group;
    const plan = new Plan();
    for (const member of group) {
      const changes = { ...(this.changes.name === undefined ? {} : { name }), ...(this.changes.guide === undefined || member !== eldest ? {} : { guide }) };
      const before = /** @type {Record<string, string>} */ (member.fields());
      const changed = /** @type {('name' | 'guide')[]} */ (Object.keys(changes)).filter((field) => changes[field] !== before[field]);
      if (changed.length === 0) continue;
      plan.update(new Valid(member.with(changes), moment, changed), { fields: changed });
      plan.undoBy(restoring(Restore.account, member.id, changed));
    }
    if (plan.operations.length === 0) return ActDecision.unchanged(null);
    const named = group.map((member) => member.id.record);
    if (this.changes.name !== undefined) checkNameFree(name, folders.filter((other) => !named.includes(other.id.record)));
    return writeIn(RoadmapScopes.account, plan, null);
  }
}

// Files a root in a folder, or takes it out of the one it is in (`folder` null). A subtree is where its root is, so only a
// root is filed. A folder the device does not draw, deleted or never known, is gone; one deleted elsewhere that the device
// still draws takes the root, which reads as in none once that delete arrives. It answers the folder the root was in as
// the account reads it, null for none: the `tree` record governs its roadmap, so no restore reaches its folder, and the
// filing back there is the Undo.
export class FileRoadmap {
  /**
   * @param {string} roadmap
   * @param {string | null} folder
   */
  constructor(roadmap, folder) {
    this.id = new Id(roadmap, Roadmap);
    this.folder = folder;
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {ActReader} read */
  load(read) {
    return read.inScope(RoadmapScopes.account, (account) => {
      const roadmap = account.repository(Roadmap).find(this.id, 'drawn');
      const drawn = (/** @type {string | null} */ folder) => folder !== null && account.repository(Folder).find(new Id(folder, Folder), 'drawn') !== null;
      const was = roadmap?.folder != null && drawn(roadmap.folder) ? drawnFolders(account).sameFolder(roadmap.folder)[0] ?? null : null;
      return { roadmap, into: drawn(this.folder), was, moment: account.moment };
    });
  }

  /** @param {ReturnType<FileRoadmap['load']>} loaded */
  decide({ roadmap, into, was, moment }) {
    if (roadmap === null) return gone(Roadmap.type, this.id.record);
    if (roadmap.parent !== null) return ActDecision.refuse(RoadmapRefusals.ofRefused(new Refused('not-a-root', this.id.ref, null, 'predicted')));
    if (this.folder !== null && !into) return gone(Folder.type, this.folder);
    if (roadmap.folder === this.folder) return ActDecision.unchanged(was);
    const plan = new Plan();
    plan.update(new Valid(roadmap.filedIn(this.folder), moment, ['folder']), { fields: ['folder'] });
    return writeIn(RoadmapScopes.account, plan, was);
  }
}

// Deletes a folder with its twins, held nine seconds, an Undo in the hold cancelling it, and permanent once the hold ends.
// In the same hold go exactly the roots the person's list shows in it, read with their tree scopes as the account reads
// them, in id order, each with what `RoadmapRemoval` reads for it, as `DeleteRoadmap` deletes it. A root the list does not
// show there, one that does not stand or one another device filed there that the device does not yet draw there, stays,
// and reads as in none once the folder is gone.
export class DeleteFolder {
  /** @param {string} folder */
  constructor(folder) {
    this.id = new Id(folder, Folder);
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {ActReader} read */
  load(read) {
    const { folders, filed, listRead, made } = read.inScope(RoadmapScopes.account, (account) => {
      const folders = drawnFolders(account).sameFolder(String(this.id.record));
      return {
        folders,
        filed: account.repository(Roadmap).all('drawn').filter((roadmap) => roadmap.parent === null && folders.includes(roadmap.folder ?? ''))
          .map((roadmap) => /** @type {import('../../../platform/domain-kit/entities.js').ViewRecord} */ (account.repository(Roadmap).record(roadmap.id.record, 'drawn'))),
        listRead: account.firstPullComplete(),
        made: new Set(Object.keys(account.devices('made:')).map((key) => key.slice('made:'.length))),
      };
    });
    const trees = filed.map((listed) => {
      const id = String(listed.id);
      const tree = read.inScope(RoadmapScopes.tree(id), (scope) => ({ drawn: [...scope.views.drawn.values()], stored: [...scope.views.stored.values()],
        read: scope.firstPullComplete() }));
      const overlay = read.inScope(RoadmapScopes.overlay(id), (scope) => ({ drawn: [...scope.views.drawn.values()], read: scope.firstPullComplete() }));
      return readRoadmap(id, { listed, read: listRead && tree.read && overlay.read, made: made.has(id),
        tree: new Reader(Views.ofRecords(read.registry, { drawn: tree.drawn, stored: tree.stored }), RoadmapScopes.tree(id), read.moment),
        overlay: new Reader(Views.ofRecords(read.registry, { drawn: overlay.drawn, stored: overlay.drawn }), RoadmapScopes.overlay(id), read.moment) });
    });
    return read.inScope(RoadmapScopes.account, (account) => {
      const shown = drawnFolders(account, trees).folders().find((listing) => listing.id === folders[0])?.roadmaps ?? [];
      const roots = shown.map((id) => new Id(id, Roadmap)).sort(Id.compare);
      return { drawn: account.repository(Folder).find(this.id, 'drawn') !== null, folders, removal: RoadmapRemoval.read(account, roots) };
    });
  }

  /** @param {ReturnType<DeleteFolder['load']>} loaded */
  decide({ drawn, folders, removal }) {
    if (!drawn) return ActDecision.unchanged(null);
    const plan = new Plan();
    for (const folder of [...folders].sort(compareText)) plan.remove(new Id(folder, Folder));
    removal.writeTo(plan);
    return writeIn(RoadmapScopes.account, plan, null);
  }
}

// Ungroups a folder: its death and its twins', and nothing else, held nine seconds as a delete is, an Undo in the hold
// cancelling it. Its roadmaps stay, read in no folder once it is gone; the folder's name and guide are what is lost.
export class UngroupFolder {
  /** @param {string} folder */
  constructor(folder) {
    this.id = new Id(folder, Folder);
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {ActReader} read */
  load(read) {
    return read.inScope(RoadmapScopes.account, (account) => ({
      drawn: account.repository(Folder).find(this.id, 'drawn') !== null, folders: drawnFolders(account).sameFolder(String(this.id.record)),
    }));
  }

  /** @param {ReturnType<UngroupFolder['load']>} loaded */
  decide({ drawn, folders }) {
    if (!drawn) return ActDecision.unchanged(null);
    const plan = new Plan();
    for (const folder of [...folders].sort(compareText)) plan.remove(new Id(folder, Folder));
    return writeIn(RoadmapScopes.account, plan, null);
  }
}

// Settles twins (R10): for each folder that has them, files into it every root filed in a younger twin, gives it the
// guide of the eldest twin that has one where its own is empty, and writes each younger twin's death. Two devices that
// settle at once write the same values. The deaths are held as any folder's is, and the hold covers the act; it opts into
// no Undo.
export class SettleFolderTwins {
  constructor() {
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {ActReader} read */
  load(read) {
    return read.inScope(RoadmapScopes.account, (account) => {
      const folders = drawnFolders(account);
      return {
        twins: folders.twins().map(({ folder, twins }) => ({
          folder: /** @type {FolderValue} */ (account.repository(Folder).find(new Id(folder, Folder), 'drawn')),
          twins: twins.map((twin) => /** @type {FolderValue} */ (account.repository(Folder).find(new Id(twin, Folder), 'drawn'))),
        })),
        roots: account.repository(Roadmap).all('drawn').filter((roadmap) => roadmap.parent === null).sort((a, b) => Id.compare(a.id, b.id)),
        moment: account.moment,
      };
    });
  }

  /** @param {ReturnType<SettleFolderTwins['load']>} loaded */
  decide({ twins, roots, moment }) {
    if (twins.length === 0) return ActDecision.unchanged(null);
    const settled = new Plan();
    const deaths = new Plan();
    for (const { folder, twins: younger } of twins) {
      const named = younger.map((twin) => twin.id.record);
      for (const root of roots.filter((roadmap) => named.includes(roadmap.folder ?? ''))) {
        settled.update(new Valid(root.filedIn(String(folder.id.record)), moment, ['folder']), { fields: ['folder'] });
      }
      const guide = younger.find((twin) => twin.guide !== '')?.guide;
      if (folder.guide === '' && guide !== undefined) settled.update(new Valid(folder.with({ guide }), moment, ['guide']), { fields: ['guide'] });
      for (const twin of younger) deaths.remove(twin.id);
    }
    const segments = [...(settled.operations.length === 0 ? [] : [settled]), deaths].map((plan) => new ScopedPlan(RoadmapScopes.account, plan));
    return ActDecision.write(new ActPlan(segments), null);
  }
}
