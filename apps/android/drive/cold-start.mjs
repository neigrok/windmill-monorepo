// One start of the app from the icon, with nothing of it running, and how long Android says that it took. `page` is what the icon
// opens, named as Android names it: works.windmill.app/.MainActivity.

import { open, phone, within } from './phone.mjs';

// The milliseconds from the icon to what Android writes down as it happens, or none before that. The first picture of the page
// comes as `Displayed`, and as `Fully drawn` that its room has what is kept there, and not its bar alone, which the app tells it.
function timeTo(event, page, since) {
  const told = phone(`logcat -d -v raw -T ${since} -s ActivityTaskManager:I`).split('\n');
  const line = told.find((each) => each.startsWith(`${event} ${page}`));
  if (line === undefined) return null;

  const [, seconds = 0, milliseconds] = /\+(?:(\d+)s)?(\d+)ms/.exec(line);
  return Number(seconds) * 1_000 + Number(milliseconds);
}

export async function coldStart(page) {
  phone(`am force-stop ${page.split('/')[0]}`);
  const since = phone('date +%s.%N');
  await open(page);

  const room = await within(60_000, () => timeTo('Fully drawn', page, since));
  if (room === null) throw new Error('Android was not told that the room has what is kept there');
  return { picture: timeTo('Displayed', page, since), room };
}
