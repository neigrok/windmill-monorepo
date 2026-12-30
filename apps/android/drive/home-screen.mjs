// The home screen's list of all apps, for the drives that come to our app by its icon, as a person does.

import { setTimeout as sleep } from 'node:timers/promises';

import { phone, screen, within } from './phone.mjs';

const HOME = 3;
const ALL_APPS = 284;

// What still moves stands elsewhere by the time a finger comes, so the icon counts only once it was twice in one place.
function iconAtRest() {
  let last;
  return within(5_000, () => {
    const before = last;
    last = screen().find(({ said, isField }) => said === 'Windmill' && !isField);
    return last && last.x === before?.x && last.y === before?.y ? last : null;
  });
}

// Where our icon stands in the list. The list opens by its key, which closes one that is open, so each try begins at the home
// screen. The swipe goes on down the list, and opens it on Android 11, which does not have the key yet. It begins above where a
// keyboard may stand. A home screen may tell of an icon that it does not show, so none is looked for before the swipe.
export async function findIcon() {
  const [width, height] = phone('wm size').match(/(\d+)x(\d+)/).slice(1).map(Number);

  for (let tries = 0; tries < 3; tries += 1) {
    phone(`input keyevent ${HOME}`);
    await sleep(1_000);
    phone(`input keyevent ${ALL_APPS}`);

    for (let swipes = 0; swipes < 3; swipes += 1) {
      await sleep(2_000);
      phone(`input swipe ${width / 2} ${height * 0.55} ${width / 2} ${height * 0.1} 300`);
      const icon = await iconAtRest();
      if (icon) return icon;
    }
  }
  throw new Error(`no Windmill in the list of all apps, only: ${screen().map(({ said }) => said).join(', ')}`);
}
