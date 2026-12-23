// What older bundles kept in this browser and no build reads: the store every product shared before each had its own, and
// what roadmap and journal kept before they synced on an engine. Each page's start drops them; where none is left there
// is nothing to do.

import { captureError } from '../telemetry/sentry.js';

const DATABASES = ['wm-sync', 'windmill-sync'];
const KEYS = ['windmill:device-trees', 'windmill:roadmap:carry-notes'];
const KEY_PREFIXES = ['windmill:workspace:', 'windmill:progress:', 'wm.journal.'];

export function forgetOldStores({ browser = globalThis, report = captureError } = {}) {
  const failed = (error) => report('storage', 'old-stores', error?.stack ?? '', '/app');
  try {
    for (const name of DATABASES) {
      const request = browser.indexedDB.deleteDatabase(name);
      request.onerror = () => failed(request.error);
    }

    const old = (key) => KEYS.includes(key) || KEY_PREFIXES.some((prefix) => key.startsWith(prefix));
    const storage = browser.localStorage;
    for (const key of Object.keys(storage).filter(old)) storage.removeItem(key);
  } catch (error) { failed(error); }
}
