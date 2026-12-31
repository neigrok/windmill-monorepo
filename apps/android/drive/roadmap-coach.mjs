// Asks Roadmap's Coach on a phone as a person does, and says where that goes otherwise than it should: a question is asked
// from the foot of the Board, which says what goes on while its answer comes and leads there once it is ready; a change to
// the roadmap is asked for, looked at on the Graph and in words, and applied; the Board has the new step, and finds it; the
// end of the app takes nothing of it; and the record is read in German and in the largest text.
//
//   node drive/roadmap-coach.mjs [--abi arm64-v8a] [--built]
//
// This machine plays the backend and the AI service at the other end of the cable. It clears what the app has kept.
// Pictures of the whole way lie in build/drive afterwards.

import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';

import { adb, allHolds, APP, installProbe, OPTIONS, phone, say, screen, within } from './phone.mjs';
import { begins, calls, says, Services, SERVICES_PORT } from './services.mjs';
import { openApp, Walk } from './walk.mjs';

const ROADMAP = 'Big plan';
const STEP = 'Small task';
const FIELD = 'Ask or make a change…';
const SEND = 'Ask Coach';

const { values: asked } = parseArgs({ options: OPTIONS });

// Asked for a change, Coach reads the roadmap, proposes another name for its step and one more after it, and says so.
const services = new Services((said) => {
  if (!said.includes('Another way')) return begins('Begin with ');
  if (said.includes('new:last')) return says('Have a look.');

  const [treeId] = /t_[0-9a-f]{16}/.exec(said);
  const step = /\{"id":"([^"]+)"[^{}]*"label":"Small task"/.exec(said)?.[1];
  if (!step) return calls('reads', 'get_tree', { treeId });

  return calls('proposes', 'propose_roadmap_change', {
    changes: [
      { label: 'Bigger task', nodeId: step, op: 'rename' },
      { label: 'Last task', op: 'add_step', prerequisites: [step], ref: 'new:last' },
    ],
    treeId,
  });
});
const walk = new Walk('roadmap-coach');

// A field has the caret as its page opens.
async function write(words) {
  await sleep(2_000);
  phone(`input text ${words.replaceAll(' ', '%s')}`);
  await walk.shows(words);
}

async function makeRoadmap() {
  console.log('\nA roadmap of two steps');
  await openApp();
  await walk.tap('Skip');
  await walk.shows('Where to start?');
  await walk.tap('Roadmap');
  await walk.tap('New roadmap');
  await walk.shows('Name your roadmap');
  await write(ROADMAP);
  await walk.tap('Create');
  await walk.holds('0 of 1 done');
  await walk.tap('New step');
  await walk.shows('Name this step');
  await write(STEP);
  await walk.tap('Create');
  say(await walk.holds('0 of 2 done'), 'the roadmap stands on its Board');
}

async function askFromFoot() {
  console.log('\nA question, and what the foot says of it');
  await walk.tap('Ask Coach');
  say(await walk.shows(FIELD), 'the foot leads to a chat about the roadmap');
  await walk.makesRoomForKeyboard(['Back', 'History', FIELD]);
  await walk.keepPicture('new-chat');
  await write('Big question');
  await walk.tap(SEND);
  await walk.tap('Turn on');
  say(await walk.shows('Stop response'), 'an answer comes once the person has turned Coach on');
  await walk.keepPicture('answering');

  await walk.tap('Back');
  say(await walk.shows(STEP), 'Back leads to the Board while it comes');
  say(await walk.holds('Coach is '), 'whose foot says what Coach does');
  await walk.keepPicture('foot-working');

  await within(20_000, () => services.sent.length > 0);
  services.end(`${STEP}.`, `Begin with ${STEP}.`);
  say(await walk.shows('Answer ready'), 'and that the answer is ready');
  await walk.keepPicture('foot-ready');
  await walk.tap('Answer ready');
  say(await walk.holds(`Begin with ${STEP}.`), 'and leads there');
}

async function review() {
  console.log('\nA change to the roadmap');
  await walk.tap(FIELD);
  await write('Another way');
  await walk.tap(SEND);
  say(await walk.shows('2 suggested changes'), 'Coach proposes a change, and its card stands in the conversation');
  say(await walk.shows('Review'), 'which has the way to its review');
  await walk.keepPicture('card');

  await walk.tap('Review');
  say(await walk.shows('Graph, 2 suggested changes'), 'the review draws the roadmap as it would be');
  await walk.keepPicture('review-graph');
  await walk.tap('Changes');
  say(await walk.holds('Bigger task') && (await walk.holds('New step')), 'and says each change in words');
  await walk.keepPicture('review-changes');

  await walk.tap('Apply');
  say(await walk.shows('Applied'), 'applied, its card says so');
  await walk.keepPicture('applied');
  await walk.tap('Applied');
  say(await walk.holds('2 changes applied'), 'and opens the record of what was done');
  await walk.keepPicture('record');
}

async function board() {
  console.log('\nThe roadmap after it');
  await walk.tap('Back');
  await walk.shows(FIELD);
  await walk.tap('Back');
  say((await walk.shows('Bigger task')) && (await walk.shows('Last task')), 'the Board has the new name and the new step');
  await walk.keepPicture('board');

  phone(`am force-stop ${APP}`);
  await openApp();
  say((await walk.shows('Bigger task')) && (await walk.shows('Last task')), 'and has them after the end of the app');
}

async function findStep() {
  console.log('\nA search on the Board');
  // The first step has the roadmap's name, and stands under the title.
  const [title] = screen().filter(({ said }) => said === ROADMAP).sort((one, other) => one.y - other.y);
  phone(`input tap ${title.x} ${title.y}`);
  await walk.tap('Find a step');
  await write('last');
  await walk.makesRoomForKeyboard(['Show Graph', 'last', 'Close']);
  say(await walk.shows('Last task'), 'the search finds the new step');
  await walk.keepPicture('find');

  await walk.tap('Close');
  say(await walk.shows('Bigger task'), 'and the Board is whole once it is closed');
}

async function otherReaders() {
  // An app has a language of its own from Android 13 on.
  if (Number(phone('getprop ro.build.version.sdk')) < 33) return;

  console.log('\nIn German and in the largest text');
  await walk.tap('Ask Coach');
  await walk.tap('History');
  await walk.tap('Big question');
  await walk.tap('Applied');
  await walk.holds('2 changes applied');

  phone(`cmd locale set-app-locales ${APP} --user 0 --locales de-DE`);
  await sleep(3_000);
  await openApp();
  say(await walk.shows('Änderungen'), 'the record stays open and speaks German');
  await walk.keepPicture('german');

  phone('settings put system font_scale 2.0');
  await sleep(3_000);
  await openApp();
  say(await walk.holds('Bigger task'), 'and holds its changes in the largest text');
  await walk.keepPicture('german-text-200');
}

await installProbe(asked);
await services.listen();
adb('reverse', `tcp:${SERVICES_PORT}`, `tcp:${SERVICES_PORT}`);
phone(`pm clear ${APP}`);

try {
  await walk.run(async () => {
    await makeRoadmap();
    await askFromFoot();
    await review();
    await board();
    await findStep();
    await otherReaders();
  }, () => services.told);
} finally {
  phone('settings put system font_scale 1.0');
  adb('reverse', '--remove', `tcp:${SERVICES_PORT}`);
  services.close();
}

process.exit(allHolds() ? 0 : 1);
