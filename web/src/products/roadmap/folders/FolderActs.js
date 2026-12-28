// What the person does to their folders, from the page of their roadmaps and from a roadmap's room: each act is written on
// the device's copy (`ReplicaFolders`), told as one `roadmap_folder` step, and said in a toast with its Undo where it has
// one. An act that was not taken says why in the same toast, but for those a form or a note says in its own place, which
// answer the reason instead: `create`, `rename` and `saveGuide`.

import { track } from '../../../telemetry/beacon.js';
import { countBucket } from '../../../telemetry/countBucket.js';
import { LABELS, formatCount } from '../copy.js';
import { guideLengthBucket } from '../guide/GuideDraft.js';
import { t } from '../i18n/index.js';
import { deleteCost } from '../model/deleteCost.js';
import { reportUnexpectedFailure } from '../reportFailure.js';
import { HeldFolder } from './HeldFolder.js';

// Why an act was not taken, in words; a taken name is said beside the name, with the folder that holds it.
export const FOLDER_REASONS = {
  full: t('roadmap.folder.full'),
  folderGone: t('roadmap.folder.folderGone'),
  roadmapGone: t('roadmap.folder.roadmapGone'),
  failed: t('roadmap.folder.failed'),
};

function reasonOf(refusal) {
  if (refusal?.kind === 'full') return 'full';
  if (refusal?.kind === 'gone') return refusal.subject.t === 'folder' ? 'folderGone' : 'roadmapGone';
  return refusal?.kind === 'invalid' && refusal.violation.rule === 'folder.name.taken' ? 'taken' : 'failed';
}

const NOT_WRITTEN = Object.freeze({ complete: false, result: null, refusal: null });

export class FolderActs {
  // `reading` answers the `ReplicaReading` the acts read and write through, as it stands, and `say` shows a toast.
  constructor({ reading, say }) {
    this.reading = reading;
    this.say = say;
  }

  // The folder that holds a name, however its letters are cased, or null.
  named(name) {
    return this.reading()?.folderNamed(name) ?? null;
  }

  // A new folder, `roadmap` filed in it in the same save where a picker, standing at `door`, made it. It answers the folder
  // and `reason`, null once written, else `taken` or one of `FOLDER_REASONS`.
  async create({ name, roadmap = null, door = null }) {
    const { place } = this.reading();
    const made = await this.#written({ operation: 'roadmap-folder-create', write: (folders) => folders.create({ name, roadmap }) });
    if (!made.complete) return { folder: null, reason: reasonOf(made.refusal) };

    const { folder, was } = made.result;
    track('roadmap_folder', { step: 'create', door: roadmap === null ? 'page' : 'picker', guide: 'none', place });
    if (roadmap !== null) this.#moved({ roadmap, was, to: { id: folder, name: name.trim() }, door, place });
    return { folder, reason: null };
  }

  // Null once written, else `taken` or one of `FOLDER_REASONS`.
  async rename(folder, name) {
    const renamed = await this.#written({ operation: 'roadmap-folder-rename', write: (folders) => folders.change(folder, { name }) });
    if (!renamed.complete) return reasonOf(renamed.refusal);

    track('roadmap_folder', { step: 'rename', door: 'page' });
    return null;
  }

  // The folder's guide, answered as a room's guide save is (`useRoomGuide`): null once written, else the reason its note
  // says.
  async saveGuide(folder, draft) {
    const guide = draft.saved;
    const length = guideLengthBucket(guide ? draft.length : 0);
    const { complete, refusal } = await this.#written({ operation: 'roadmap-folder-guide', write: (folders) => folders.change(folder, { guide }) });
    if (complete) {
      track('roadmap_guide', { step: 'save', outcome: guide ? 'saved' : 'cleared', length, scope: 'folder' });
      return null;
    }

    const reason = refusal === null ? 'device' : 'refused';
    track('roadmap_guide', { step: 'save', outcome: 'failed', length, reason, scope: 'folder' });
    return reason;
  }

  // A roadmap moved into a folder, `{ id, name }`, or into none (null), with an Undo that moves it back; answers whether it
  // moved.
  async move({ roadmap, to, door }) {
    const { place } = this.reading();
    const filed = await this.#written({ operation: 'roadmap-folder-move', write: (folders) => folders.file(roadmap, to?.id ?? null) });
    if (!filed.complete) return this.#refused(filed.refusal);

    this.#moved({ roadmap, was: filed.result, to, door, place });
    return true;
  }

  // The folder alone goes and its roadmaps stay, held with an Undo; answers whether it is held.
  ungroup(folder) {
    return this.#hold({ folder, act: 'ungroup' });
  }

  // What deleting a folder takes, as its question says it: how many roadmaps stand under each of its own (`inside`, in
  // their order), and the steps of the person's others that open any of them (`cost`, as `deleteCost` words it), of which
  // `openers` says `none` or `some`, and `unknown` where the device has not read every roadmap that could hold one.
  taking({ roadmaps }) {
    const reading = this.reading();
    const ids = roadmaps.map((roadmap) => roadmap.id);
    const opening = reading.openersOf(...ids);
    const cost = deleteCost(opening, { untitled: t('roadmap.common.untitled') });
    return { inside: ids.map((id) => reading.subtreesUnder(id)), cost, openers: opening === null ? 'unknown' : cost ? 'some' : 'none' };
  }

  // The question a folder's delete asks, told as it opens and as it is left.
  asked(folder) {
    const { openers } = this.taking(folder);
    track('roadmap_folder', { step: 'delete_ask', roadmaps: countBucket(folder.roadmaps.length), openers, place: this.reading().place });
  }

  kept(folder, openers) {
    track('roadmap_folder', { step: 'keep', roadmaps: countBucket(folder.roadmaps.length), openers, place: this.reading().place });
  }

  // The folder goes with the roadmaps in it, held with an Undo; `openers` is what its question said of the steps elsewhere
  // that open them (`none`, `some`, `unknown`).
  delete(folder, openers = 'none') {
    return this.#hold({ folder, act: 'delete', openers });
  }

  // A hold's toast with its Undo, for what is left of the hold.
  sayHeld(held) {
    const { act, name, roadmaps: count } = held;
    const words = act === 'ungroup' ? t('roadmap.folder.ungrouped', { folder: name })
      : count === 0 ? t('roadmap.folder.emptyDeleted') : t('roadmap.folder.deleted', { folder: name, count, shown: formatCount(count) });
    this.say(words, { act: act === 'delete' ? 'delete' : 'notice', holdMs: held.remainingAt(Date.now()),
      action: { label: LABELS.undo, run: () => this.#restore(held) } });
  }

  async #hold({ folder: { id, name, roadmaps }, act, openers }) {
    const { place } = this.reading();
    const written = await this.#written({ operation: act === 'delete' ? 'roadmap-folder-delete' : 'roadmap-folder-ungroup', write: (folders) => folders[act](id) });
    if (written === NOT_WRITTEN) return this.#refused(null);
    if (written === null) return false;

    const held = new HeldFolder({ folder: id, name, act, roadmaps: roadmaps.length, openers, actId: written.actId, releaseAt: written.releaseAt });
    if (act === 'delete') track('roadmap_folder', { step: 'delete', roadmaps: countBucket(held.roadmaps), openers, place });
    else track('roadmap_folder', { step: 'ungroup', roadmaps: countBucket(held.roadmaps), place });
    held.keep();
    this.sayHeld(held);
    return true;
  }

  async #restore(held) {
    const { place } = this.reading();
    const { act, openers } = held;
    const back = await this.#written({ operation: act === 'delete' ? 'roadmap-folder-delete' : 'roadmap-folder-ungroup', write: (folders) => folders.restore(held) });
    if (back === NOT_WRITTEN) return this.#refused(null);
    if (!back) return false;

    HeldFolder.clear();
    if (act === 'ungroup') track('roadmap_folder', { step: 'ungroup_undo', roadmaps: countBucket(held.roadmaps), place });
    else {
      track('roadmap_folder', { step: 'undo', roadmaps: countBucket(held.roadmaps), openers, place });
      this.say(t('roadmap.deletion.undone'), { act: 'notice' });
    }
    return true;
  }

  #moved({ roadmap, was, to, door, place }) {
    track('roadmap_folder', { step: 'move', door, to: to === null ? 'none' : 'folder', place });
    this.say(to === null ? t('roadmap.folder.movedOut') : t('roadmap.folder.moved', { folder: to.name }), {
      act: 'notice', action: { label: LABELS.undo, run: () => this.#moveBack({ roadmap, was, door }) },
    });
  }

  async #moveBack({ roadmap, was, door }) {
    const { place } = this.reading();
    const filed = await this.#written({ operation: 'roadmap-folder-move', write: (folders) => folders.file(roadmap, was) });
    if (!filed.complete) return this.#refused(filed.refusal);

    track('roadmap_folder', { step: 'move_undo', door, to: was === null ? 'none' : 'folder', place });
    return true;
  }

  #refused(refusal) {
    this.say(FOLDER_REASONS[reasonOf(refusal)], { act: 'notice' });
    return false;
  }

  async #written({ operation, write }) {
    try {
      return await write(this.reading().writes.folders);
    } catch (error) {
      reportUnexpectedFailure(operation, error);
      return NOT_WRITTEN;
    }
  }
}
