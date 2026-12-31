// One start of the app from the icon, with nothing of it running, and how long Android says that it took; and how fast the machine
// is that an emulator runs on, which such a figure depends on more than on the app (android.md §11.5).

import { cpus } from 'node:os';

import { open, phone, within } from './phone.mjs';

// What Android writes down as it happens: the first picture of the page, and later that its room has what is kept there, and not
// its bar alone. The app tells Android of the second, since fa5046b473.
const WRITTEN = { picture: 'Displayed', room: 'Fully drawn' };

function timeTo(event, page, since) {
  const told = phone(`logcat -d -v raw -T ${since} -s ActivityTaskManager:I`).split('\n');
  const line = told.find((each) => each.startsWith(`${WRITTEN[event]} ${page}`));
  if (line === undefined) return null;

  const [, seconds = 0, milliseconds] = /\+(?:(\d+)s)?(\d+)ms/.exec(line);
  return Number(seconds) * 1_000 + Number(milliseconds);
}

// The milliseconds from the icon to each of the two, for a start that is waited for until the later one, or until the picture where
// the version tells no more. `page` is what the icon opens, named as Android names it: works.windmill.app/.MainActivity.
export async function coldStart(page, until = 'room') {
  phone(`am force-stop ${page.split('/')[0]}`);
  const since = phone('date +%s.%N');
  await open(page);

  const end = await within(60_000, () => timeTo(until, page, since));
  if (end === null) throw new Error(`Android has not written down that ${page} came as far as its ${until}`);
  return { picture: timeTo('picture', page, since), room: timeTo('room', page, since) };
}

export const inOrder = (times) => times.toSorted((one, other) => one - other);
export const middle = (times) => inOrder(times)[Math.floor(times.length / 2)];

const COUNT = 'i=0; while [ $i -lt 300000 ]; do i=$((i + 1)); done';

// The quickest of five counts, since whatever else the phone does can only hold one up.
export function tellMachine() {
  const counts = Array.from({ length: 5 }, () => {
    const [began, ended] = phone(`date +%s%N; ${COUNT}; date +%s%N`).split('\n').map(BigInt);
    return Number((ended - began) / 1_000_000n);
  });

  const [{ model }] = cpus();
  console.log(`         the machine: ${model}, ${cpus().length} cores of it; the phone counts to 300,000 in ${inOrder(counts)[0]} ms there`);
}
