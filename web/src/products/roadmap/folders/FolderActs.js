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
  // `reading` answers the `ReplicaReading` the acts read and write through, as it stands, `say` shows a toast, and `hold`
  // takes a delete or an ungroup to offer its Undo (`undoOf`), on the page that can ask for one.
  constructor({ reading, say, hold = null }) {
    this.reading = reading;
    this.say = say;
    this.hold = hold;
  }

  // The other folder that holds a name, for the folder `own` or for a new one, or null.
  holderOf(name, own = null) {
    return this.reading()?.folderHolding(name, own) ?? null;
  }

  // A new folder, made at `door`; where a picker standing there made it, `roadmap` is filed in it in the same save. It answers
  // the folder and `reason`, null once written, else `taken` or one of `FOLDER_REASONS`.
  async create({ name, roadmap = null, door }) {
    const { place } = this.reading();
    const made = await this.#written({ operation: 'roadmap-folder-create', write: (folders) => folders.create({ name, roadmap }) });
    if (!made.complete) return { folder: null, reason: reasonOf(made.refusal) };

    const { folder, was } = made.result;
    track('roadmap_folder', { step: 'create', door: roadmap === null ? door : 'picker', guide: 'none', place });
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
    return refusal?.kind === 'gone' ? 'folder-gone' : reason;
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

  // The question before a folder goes, one value for all it says and does: the `folder` with the roadmaps it names, which
  // are the ones its Delete takes; how many roadmaps stand under each (`inside`, in their order); and the steps of the
  // person's others that open any of them (`cost`, as `deleteCost` words it), of which `openers` says `none` or `some`, and
  // `unknown` where the device has not read every roadmap that could hold one.
  question(folder) {
    const reading = this.reading();
    const ids = folder.roadmaps.map((roadmap) => roadmap.id);
    const opening = reading.openersOf(...ids);
    const cost = deleteCost(opening, { untitled: t('roadmap.common.untitled') });
    return { folder, inside: ids.map((id) => reading.subtreesUnder(id)), cost, openers: opening === null ? 'unknown' : cost ? 'some' : 'none' };
  }

  // The question told as it is asked and as it is left.
  asked({ folder, openers }) {
    track('roadmap_folder', { step: 'delete_ask', roadmaps: countBucket(folder.roadmaps.length), openers, place: this.reading().place });
  }

  kept({ folder, openers }) {
    track('roadmap_folder', { step: 'keep', roadmaps: countBucket(folder.roadmaps.length), openers, place: this.reading().place });
  }

  // The folder goes with the roadmaps its question named, held with an Undo; an empty one goes unasked, and takes none.
  delete({ folder, openers = 'none' }) {
    return this.#hold({ folder, act: 'delete', openers });
  }

  // A held act as its toast offers it: its words, what is said where its Undo came too late, and the Undo (`run`), which
  // answers whether the act was taken back.
  undoOf(held) {
    const { act, name, roadmaps: count } = held;
    const run = () => this.#restore(held);
    if (act === 'ungroup') return { act: 'notice', words: t('roadmap.folder.ungrouped', { folder: name }), late: t('roadmap.folder.ungroupLate', { folder: name }), run };

    const words = count === 0 ? t('roadmap.folder.emptyDeleted') : t('roadmap.folder.deleted', { folder: name, count, shown: formatCount(count) });
    return { act: 'delete', words, late: t('roadmap.deletion.late'), run };
  }

  async #hold({ folder: { id, name, roadmaps }, act, openers }) {
    const { place } = this.reading();
    const written = act === 'delete'
      ? await this.#written({ operation: 'roadmap-folder-delete', write: (folders) => folders.delete(id, roadmaps.map((roadmap) => roadmap.id)) })
      : await this.#written({ operation: 'roadmap-folder-ungroup', write: (folders) => folders.ungroup(id) });
    if (written === NOT_WRITTEN) return this.#refused(null);
    if (written === null) return false;

    if (act === 'delete') track('roadmap_folder', { step: 'delete', roadmaps: countBucket(roadmaps.length), openers, place });
    else track('roadmap_folder', { step: 'ungroup', roadmaps: countBucket(roadmaps.length), place });
    this.hold({ folder: id, name, act, roadmaps: roadmaps.length, openers, actId: written.actId });
    return true;
  }

  async #restore(held) {
    const { place } = this.reading();
    const { act, openers } = held;
    const back = await this.#written({ operation: act === 'delete' ? 'roadmap-folder-delete' : 'roadmap-folder-ungroup', write: (folders) => folders.restore(held) });
    if (back === NOT_WRITTEN) return this.#refused(null);
    if (!back) {
      track('roadmap_folder', { step: 'undo_late', roadmaps: countBucket(held.roadmaps), place });
      return false;
    }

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

  // Why an act was not taken, said in the toast, for a surface with no place of its own to say it.
  refuse(reason) {
    this.say(FOLDER_REASONS[reason] ?? FOLDER_REASONS.failed, { act: 'notice' });
  }

  #refused(refusal) {
    this.refuse(reasonOf(refusal));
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
