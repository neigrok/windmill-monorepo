// The person's folders written on the device's copy (roadmap-service.md §5.5), from any surface that lists their roadmaps:
// each write one of the domain's acts through the session, out of the Undo stack. Making, changing and filing answer
// `{ complete, result, refusal }`: whether it was taken, what the act answered, and the domain's refusal where it refused,
// which the surface says beside its own field; neither where the store did not take it, which the session has reported. A
// delete and an ungroup are held nine seconds, and `restore` within the hold takes one back. A guide is written as its
// draft saves it, so one with no words is none.

import { GuideDraft } from '../guide/GuideDraft.js';
import { BoundaryFailure } from '../reportFailure.js';
import { ChangeFolder, CreateFolder, DeleteFolder, FileRoadmap, SettleFolderTwins, UngroupFolder } from '../domain/folders.js';

export class ReplicaFolders {
  #settling = false;

  constructor(session) {
    this.session = session;
  }

  // A new folder, with the root `roadmap` filed in it in the same write where one is named; its result is `{ folder, was }`,
  // `was` the folder that roadmap was in.
  create({ name, guide = '', roadmap = null }) {
    return this.#write(new CreateFolder(name, { guide: new GuideDraft('', guide).saved, roadmap }), 'createFolder');
  }

  change(folder, { guide, ...changes }) {
    const written = guide === undefined ? changes : { ...changes, guide: new GuideDraft('', guide).saved };
    return this.#write(new ChangeFolder(folder, written), 'changeFolder');
  }

  // A root filed in a folder, or in none (null); its result is the folder it was in, and filing it back there is the Undo.
  file(roadmap, folder) {
    return this.#write(new FileRoadmap(roadmap, folder), 'fileRoadmap');
  }

  // The folder deleted with those of `roadmaps`, the ones the person was asked about, that are in it still; and the folder
  // alone, its roadmaps staying in none. Each answers the held act, `{ folder, actId, releaseAt }`, null where the folder
  // was gone already; where it was not written, throws what the session has already reported.
  delete(folder, roadmaps) {
    return this.#hold(new DeleteFolder(folder, roadmaps), folder, 'deleteFolder');
  }

  ungroup(folder) {
    return this.#hold(new UngroupFolder(folder), folder, 'ungroupFolder');
  }

  // Answers whether a delete or an ungroup was taken back: only while every entry of it is still held.
  restore(held) {
    return this.session.cancelHeld(held.actId, 'restoreFolder');
  }

  // Folders two devices made under one name read as one already; the younger go once the device has read the whole list, as
  // a roadmap still arriving may be filed in one. One settle at a time, and none after one that was not taken.
  async settleTwins() {
    const { listRead, account } = this.session.roadmap();
    if (this.#settling || !listRead || account.folders.twins().length === 0) return;
    this.#settling = true;
    const { complete } = await this.session.settle([new SettleFolderTwins()], 'settleFolders');
    this.#settling = !complete;
  }

  async #write(act, what) {
    const { complete, results, refusal } = await this.session.settle([act], what);
    return { complete, result: results[0] ?? null, refusal };
  }

  async #hold(act, folder, what) {
    const { receipt, complete } = await this.session.write([act], what);
    if (!complete) throw new BoundaryFailure('The folder was not removed');
    return receipt ? Object.freeze({ folder, actId: receipt.gestureId, releaseAt: receipt.releaseAt }) : null;
  }
}
