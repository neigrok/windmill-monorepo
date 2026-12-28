// The way from a guide to the folder it came from: the person's roadmaps, with that folder in view.

import { requestNavigation } from '../../../shell/navigation.js';
import { track } from '../../../telemetry/beacon.js';
import { YOUR_ROADMAPS } from '../identity/HeldDeletion.js';

const KEY = 'roadmapFolderInView';

export function openFolder(folder) {
  return requestNavigation({ key: `folder:open:${folder}`, run: (transaction) => {
    track('roadmap_folder', { step: 'open', door: 'guide' });
    transaction.navigate(YOUR_ROADMAPS);
    transaction.updateState((state) => ({ ...state, [KEY]: folder }));
  } });
}

export function folderInView(state) {
  return typeof state?.[KEY] === 'string' ? state[KEY] : null;
}
