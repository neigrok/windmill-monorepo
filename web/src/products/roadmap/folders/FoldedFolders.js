// Which of the person's folders stand folded on this device: a look of this browser's, never synced, that a sign-out
// forgets. Only folders the list still holds are kept.

import { localStorageOrNothing } from '../persistence/browserStorage.js';

const KEY = 'windmill:roadmap:folded';

export class FoldedFolders {
  constructor(storage = localStorageOrNothing()) {
    this.storage = storage;
  }

  load() {
    try {
      const folded = JSON.parse(this.storage.getItem(KEY) ?? '[]');
      return new Set(Array.isArray(folded) ? folded.filter((id) => typeof id === 'string') : []);
    } catch {
      return new Set();
    }
  }

  save(folded, listed) {
    try {
      this.storage.setItem(KEY, JSON.stringify([...folded].filter((id) => listed.includes(id))));
    } catch { /* storage refused: the folders open again next time */ }
  }

  forget() {
    try {
      this.storage.removeItem(KEY);
    } catch { /* storage refused holds nothing */ }
  }
}
