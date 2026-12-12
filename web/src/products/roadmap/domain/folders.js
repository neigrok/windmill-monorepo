// @ts-check

import { ActDecision } from '../../../platform/domain-kit/acts.js';
import { EntityType, Fields, Id } from '../../../platform/domain-kit/entities.js';
import { Plan, UndoRecipe } from '../../../platform/domain-kit/plans.js';
import { Refused } from '../../../platform/domain-kit/refusals.js';
import { Check, Valid } from '../../../platform/domain-kit/validation.js';
import { Path } from '../../../platform/domain-kit/values.js';
import { Restore, RoadmapRefusals, RoadmapScopes, RoadmapSpecs, gone, restoring, writeIn } from './roadmapRules.js';
import { RoadmapFolder } from './records.js';
import { Roadmap, RoadmapRemoval } from './roadmaps.js';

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
  return new RoadmapFolder({ id: String(record.id), present: record.life?.[0] === 'alive', name, guide });
}

// A new folder under a minted id, its name without the white space around it, never blank. Its Undo deletes it again
// while its own writes are all that changed it.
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
    return read.inScope(RoadmapScopes.account, (account) => ({ moment: account.moment }));
  }

  /**
   * @param {ReturnType<CreateFolder['load']>} loaded
   * @param {import('../../../platform/domain-kit/acts.js').ActIDSource} ids
   */
  decide({ moment }, ids) {
    const id = ids.mint(Folder, RoadmapScopes.account);
    const plan = new Plan();
    plan.create(new Valid(new FolderValue(id, { name: this.name, guide: this.guide }), moment));
    plan.undoBy(UndoRecipe.createdRecord(Restore.account, id));
    return writeIn(RoadmapScopes.account, plan, String(id.record));
  }
}

// A folder's name or guide, each changed field written alone; a folder the device does not draw is gone. Its Undo writes
// back what each field held.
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
    return read.inScope(RoadmapScopes.account, (account) => ({ folder: account.repository(Folder).find(this.id, 'drawn'), moment: account.moment }));
  }

  /** @param {ReturnType<ChangeFolder['load']>} loaded */
  decide({ folder, moment }) {
    if (folder === null) return gone(Folder.type, this.id.record);
    const valid = new Valid(folder.with(this.changes), moment, Object.keys(this.changes));
    const before = /** @type {Record<string, string>} */ (folder.fields());
    const changed = valid.checked.filter((name) => valid.written[name] !== before[name]);
    if (changed.length === 0) return ActDecision.unchanged(null);
    const plan = new Plan();
    plan.update(valid, { fields: changed });
    plan.undoBy(restoring(Restore.account, folder.id, changed));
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
      return { roadmap, into: drawn(this.folder), was: roadmap !== null && drawn(roadmap.folder) ? roadmap.folder : null, moment: account.moment };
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

// Deletes a folder, held nine seconds, an Undo in the hold cancelling it, and permanent once the hold ends. In the same hold
// go the roots the device draws filed in it, in id order, each with what `RoadmapRemoval` reads for it, as `DeleteRoadmap`
// deletes it. A root another device filed there that the device does not yet draw there stays, and reads as in none once
// the folder is gone.
export class DeleteFolder {
  /** @param {string} folder */
  constructor(folder) {
    this.id = new Id(folder, Folder);
    this.refusals = RoadmapRefusals;
    Object.freeze(this);
  }

  /** @param {ActReader} read */
  load(read) {
    return read.inScope(RoadmapScopes.account, (account) => {
      const roots = account.repository(Roadmap).all('drawn').filter((roadmap) => roadmap.parent === null && roadmap.folder === this.id.record)
        .map((roadmap) => roadmap.id).sort(Id.compare);
      return { folder: account.repository(Folder).find(this.id, 'drawn'), removal: RoadmapRemoval.read(account, roots) };
    });
  }

  /** @param {ReturnType<DeleteFolder['load']>} loaded */
  decide({ folder, removal }) {
    if (folder === null) return ActDecision.unchanged(null);
    const plan = new Plan();
    plan.remove(this.id);
    removal.writeTo(plan);
    return writeIn(RoadmapScopes.account, plan, null);
  }
}
