// The old device-tree index (`windmill:device-trees`): the trees roadmap's own sync kept on this device, their titles and
// owners. Nothing plants a row any more; the carry-over reads it and deletes each row once carried (roadmap-on-the-engine.md
// §8.2), and the device owner this document confirmed stamps any row that names none, as the carry-over reads them.

import { localStorageOrNothing } from './browserStorage.js';

const KEY = 'windmill:device-trees';

// The holder authorized for device reads, without granting session authority: this document's server answer or the
// shell's restored bound replica, never a cached face.
export function deviceOwner() {
  return (typeof window === 'undefined' ? null : window.wmDeviceConfirmation?.owner) ?? null;
}

// An authoritative answer about who holds this device; it also attributes anything unstamped.
export function confirmDeviceOwner(userId) {
  const owner = userId ?? null;
  window.wmDeviceConfirmation = { owner };
  new LocalTreeRegistry().stampUnattributed(owner);
  return owner;
}

export class LocalTreeRegistry {
  constructor(storage) {
    this.storage = storage ?? localStorageOrNothing();
    this.suppliedStorage = storage;
  }

  entries() {
    try {
      return JSON.parse(this.storage.getItem(KEY)) ?? {};
    } catch {
      return {};
    }
  }

  // Each row on its own: `rows` those that read as rows, by tree id, and `malformed` the ids of those that do not. Throws
  // where the browser could not read the index or it does not read as one.
  readRows() {
    const storage = this.suppliedStorage ?? window.localStorage;
    const entries = JSON.parse(storage.getItem(KEY) ?? '{}');
    if (!entries || typeof entries !== 'object' || Array.isArray(entries)) throw new Error('Device tree index malformed');
    const readable = ([id, entry]) => id && entry && typeof entry === 'object' && !Array.isArray(entry)
      && (entry.title === undefined || typeof entry.title === 'string')
      && (entry.owner === undefined || entry.owner === null || typeof entry.owner === 'string')
      && (entry.claimed === undefined || typeof entry.claimed === 'boolean');
    return {
      rows: Object.fromEntries(Object.entries(entries).filter(readable)),
      malformed: Object.entries(entries).filter((row) => !readable(row)).map(([id]) => id),
    };
  }

  write(entries) {
    try {
      this.storage.setItem(KEY, JSON.stringify(entries));
    } catch {
    }
  }

  // Unattributed rows take the first device holder confirmed by the server or restored replica, once.
  stampUnattributed(owner) {
    const entries = this.entries();
    let changed = false;
    for (const [id, entry] of Object.entries(entries)) {
      if (entry.owner !== undefined) continue;
      entries[id] = { ...entry, owner };
      changed = true;
    }
    if (changed) this.write(entries);
  }

  // The carry-over's delete (roadmap-on-the-engine.md §8.2): the row goes only while it is still the row `seen`.
  // Answers whether it went.
  removeIfStill(id, seen) {
    const entries = this.entries();
    if (!entries[id] || JSON.stringify(entries[id]) !== JSON.stringify(seen)) return false;
    delete entries[id];
    this.write(entries);
    return JSON.stringify(this.entries()[id]) !== JSON.stringify(seen);
  }
}
