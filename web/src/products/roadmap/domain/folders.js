// @ts-check
// What a person does with their folders (roadmap-service.md §5.5): make one, rename or re-guide it, file a root in it,
// delete it with its roadmaps, ungroup it, and settle the twins two devices made. The records are `roadmaps.js`'s and what
// they read as is `Folders`'.

import { ActDecision, ActPlan, ScopedPlan } from '../../../platform/domain-kit/acts.js';
import { Id, compareText } from '../../../platform/domain-kit/entities.js';
import { Plan, UndoRecipe } from '../../../platform/domain-kit/plans.js';
import { Reader, Views } from '../../../platform/domain-kit/reading.js';
import { Valid } from '../../../platform/domain-kit/validation.js';
import { Path, Violation } from '../../../platform/domain-kit/values.js';
import { RoadmapAccount } from './account.js';
import { Restore, RoadmapChecks, RoadmapRefusals, RoadmapScopes, full, gone, notARoot, restoring, writeIn } from './roadmapRules.js';
import { Folder, FolderValue, Roadmap, RoadmapRemoval, readFolders, readRoadmap } from './roadmaps.js';

/** @typedef {import('../../../platform/domain-kit/acts.js').ActReader} ActReader */
/** @typedef {import('./records.js').Folders} Folders */

// The folders the device draws, as they are read.
/** @param {Reader} account */
function drawnFolders(account) { return readFolders(account.views.visible('drawn', Folder.type)); }

// A folder and its twins as the records an act writes, the eldest first; none where the device draws no such folder.
/** @param {Reader} account @param {Folders} folders @param {Id<FolderValue>} id */
function drawnGroup(account, folders, id) {
  return folders.group(String(id.record)).map((member) => /** @type {FolderValue} */ (account.repository(Folder).find(new Id(member.id, Folder), 'drawn')));
}

// A name another folder holds is refused where the person writes it; `own` is the folder that may hold it already.
/** @param {string} name @param {Folders} folders @param {string | null} [own] */
function checkNameFree(name, folders, own = null) {
  const holder = folders.named(name);
  if (holder !== null && holder.id !== own) throw new Violation(RoadmapChecks.takenName, new Path('name'), { kind: 'custom', custom: 'taken' });
}

// A new folder under a minted id, its name without the white space around it, never blank and no other folder's. Where a
// root is named, it is filed in the folder in the same write, whatever folder it was in. It answers the folder's id and the
// folder that root was in, null for none. Its Undo deletes the folder again while its own writes are all that changed it,
// which leaves the root in none; filing it back where it was is `FileRoadmap`'s.
export class CreateFolder {
  /**
   * @param {string} name
   * @param {{ guide?: string, roadmap?: string | null }} [options]
   */
  constructor(name, { guide = '', roadmap = null } = {}) {
    this.name = name;
    this.guide = guide;
    this.filed = roadmap === null ? null : new Id(roadmap, Roadmap);
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {ActReader} read */
  load(read) {
    return read.inScope(RoadmapScopes.account, (account) => {
      const folders = drawnFolders(account);
      const roadmap = this.filed === null ? null : account.repository(Roadmap).find(this.filed, 'drawn');
      return { folders, roadmap, was: folders.readAs(roadmap?.folder ?? null)?.id ?? null, capacity: account.repository(Folder).capacity(), moment: account.moment };
    });
  }

  /**
   * @param {ReturnType<CreateFolder['load']>} loaded
   * @param {import('../../../platform/domain-kit/acts.js').ActIDSource} ids
   */
  decide({ folders, roadmap, was, capacity, moment }, ids) {
    const id = ids.mint(Folder, RoadmapScopes.account);
    const folder = String(id.record);
    const valid = new Valid(new FolderValue(id, { name: this.name, guide: this.guide }), moment);
    if (this.filed !== null && roadmap === null) return gone(Roadmap.type, this.filed.record);
    if (roadmap !== null && roadmap.parent !== null) return notARoot(roadmap.id);
    checkNameFree(valid.value.name, folders);
    const refused = full(capacity, 1, id.ref);
    if (refused) return refused;

    const plan = new Plan();
    plan.create(valid);
    if (roadmap !== null) plan.update(new Valid(roadmap.filedIn(folder), moment, ['folder']), { fields: ['folder'] });
    plan.undoBy(UndoRecipe.createdRecord(Restore.account, id));
    return writeIn(RoadmapScopes.account, plan, { folder, was });
  }
}

// A folder's name or guide, as the folder the person sees: with twins, the name is written on every one of them, so they
// stay one folder, and the guide on the eldest, the one read. Each changed field is written alone; a folder the device does
// not draw is gone, and a name another folder holds is refused, while the folder's own in other capitals or spacing is
// not. Its Undo writes back what each field held, on every record it wrote.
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
      const folders = drawnFolders(account);
      return { folders, group: drawnGroup(account, folders, this.id), moment: account.moment };
    });
  }

  /** @param {ReturnType<ChangeFolder['load']>} loaded */
  decide({ folders, group, moment }) {
    const [eldest] = group;
    if (eldest === undefined) return gone(Folder.type, this.id.record);
    const { name, guide } = new Valid(eldest.with(this.changes), moment, Object.keys(this.changes)).value;

    const plan = new Plan();
    for (const member of group) {
      const changed = [
        ...(this.changes.name !== undefined && member.name !== name ? ['name'] : []),
        ...(this.changes.guide !== undefined && member === eldest && member.guide !== guide ? ['guide'] : []),
      ];
      if (changed.length === 0) continue;
      plan.update(new Valid(member.with({ name, guide }), moment, changed), { fields: changed });
      plan.undoBy(restoring(Restore.account, member.id, changed));
    }
    if (plan.operations.length === 0) return ActDecision.unchanged(null);

    if (this.changes.name !== undefined) checkNameFree(name, folders, String(eldest.id.record));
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
    return read.inScope(RoadmapScopes.account, (account) => ({
      folders: drawnFolders(account), roadmap: account.repository(Roadmap).find(this.id, 'drawn'), moment: account.moment,
    }));
  }

  /** @param {ReturnType<FileRoadmap['load']>} loaded */
  decide({ folders, roadmap, moment }) {
    if (roadmap === null) return gone(Roadmap.type, this.id.record);
    if (roadmap.parent !== null) return notARoot(this.id);
    if (this.folder !== null && folders.readAs(this.folder) === null) return gone(Folder.type, this.folder);
    const was = folders.readAs(roadmap.folder)?.id ?? null;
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
    this.id = String(folder);
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {ActReader} read */
  load(read) {
    const { folders, filed, listRead, made } = read.inScope(RoadmapScopes.account, (account) => {
      const folders = drawnFolders(account);
      const roadmaps = account.repository(Roadmap);
      const group = folders.group(this.id).map((member) => member.id);
      return {
        folders,
        filed: roadmaps.all('drawn').filter((roadmap) => roadmap.parent === null && roadmap.folder !== null && group.includes(roadmap.folder))
          .map((roadmap) => /** @type {import('../../../platform/domain-kit/entities.js').ViewRecord} */ (roadmaps.record(roadmap.id.record, 'drawn'))),
        listRead: account.firstPullComplete(),
        made: new Set(Object.keys(account.devices('made:'))),
      };
    });

    const trees = filed.map((listed) => {
      const id = String(listed.id);
      const [tree, overlay] = [RoadmapScopes.tree(id), RoadmapScopes.overlay(id)].map((scope) => read.inScope(scope, (held) => ({
        read: held.firstPullComplete(),
        reader: new Reader(Views.ofRecords(read.registry, { drawn: [...held.views.drawn.values()], stored: [...held.views.stored.values()] }), scope, read.moment),
      })));
      if (tree === undefined || overlay === undefined) throw new TypeError('a roadmap is read through its two scopes');
      return readRoadmap(id, { listed, tree: tree.reader, overlay: overlay.reader, read: listRead && tree.read && overlay.read, made: made.has(RoadmapScopes.made(id)) });
    });
    const shown = new RoadmapAccount(trees, { folders }).filedList().find((folder) => folder.id === folders.readAs(this.id)?.id)?.roadmaps ?? [];

    return read.inScope(RoadmapScopes.account, (account) => ({
      group: folders.group(this.id).map((member) => member.id), removal: RoadmapRemoval.read(account, shown.map((id) => new Id(id, Roadmap)).sort(Id.compare)),
    }));
  }

  /** @param {ReturnType<DeleteFolder['load']>} loaded */
  decide({ group, removal }) {
    if (group.length === 0) return ActDecision.unchanged(null);
    const plan = new Plan();
    for (const folder of group.sort(compareText)) plan.remove(new Id(folder, Folder));
    removal.writeTo(plan);
    return writeIn(RoadmapScopes.account, plan, null);
  }
}

// Ungroups a folder: its death and its twins', and nothing else, held nine seconds as a delete is, an Undo in the hold
// cancelling it. Its roadmaps stay, read in no folder once it is gone; the folder's name and guide are what is lost.
export class UngroupFolder {
  /** @param {string} folder */
  constructor(folder) {
    this.id = String(folder);
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {ActReader} read */
  load(read) {
    return read.inScope(RoadmapScopes.account, (account) => ({ group: drawnFolders(account).group(this.id).map((member) => member.id) }));
  }

  /** @param {ReturnType<UngroupFolder['load']>} loaded */
  decide({ group }) {
    if (group.length === 0) return ActDecision.unchanged(null);
    const plan = new Plan();
    for (const folder of group.sort(compareText)) plan.remove(new Id(folder, Folder));
    return writeIn(RoadmapScopes.account, plan, null);
  }
}

// Settles twins: for each folder that has them, files into it every root filed in a younger twin, gives it the guide of the
// eldest twin that has one where its own is empty, and writes each younger twin's death. Two devices that settle at once
// write the same values. The deaths are held as any folder's is, and the hold covers the act; it opts into no Undo.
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
        groups: folders.twins().map(({ folder }) => drawnGroup(account, folders, new Id(folder, Folder))),
        roots: account.repository(Roadmap).all('drawn').filter((roadmap) => roadmap.parent === null).sort((a, b) => Id.compare(a.id, b.id)),
        moment: account.moment,
      };
    });
  }

  /** @param {ReturnType<SettleFolderTwins['load']>} loaded */
  decide({ groups, roots, moment }) {
    const settled = new Plan();
    const deaths = new Plan();
    for (const [eldest, ...younger] of groups) {
      if (eldest === undefined) continue;
      for (const root of roots.filter(({ folder }) => younger.some((twin) => twin.id.record === folder))) {
        settled.update(new Valid(root.filedIn(String(eldest.id.record)), moment, ['folder']), { fields: ['folder'] });
      }
      const guide = younger.find((twin) => twin.guide !== '')?.guide;
      if (eldest.guide === '' && guide !== undefined) settled.update(new Valid(eldest.with({ guide }), moment, ['guide']), { fields: ['guide'] });
      for (const twin of younger) deaths.remove(twin.id);
    }

    if (deaths.operations.length === 0) return ActDecision.unchanged(null);
    const segments = [settled, deaths].filter((plan) => plan.operations.length > 0).map((plan) => new ScopedPlan(RoadmapScopes.account, plan));
    return ActDecision.write(new ActPlan(segments), null);
  }
}
