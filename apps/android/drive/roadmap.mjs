// Grows a roadmap on a phone as a person does, in the app itself, and says where it stands otherwise than it should: a
// room that nobody has used yet leads to a first roadmap; a step is added to it and looked at on the Graph, which opens its
// page; a note is written there, which the end of the app does not take, and is saved, and the link in it leads to somebody
// else's roadmap and Back to the step; the step is ticked off; after another end of the app the roadmap opens again with all of
// it, and its activity tells of the step; to share it leads to an account; and a step of a second roadmap opens it, and Back
// leads out again after Android has ended the app inside. A link to somebody else's roadmap, pasted where that step chooses,
// shows whose it is, and a copy of it takes an account. The same link in another app opens that roadmap to look at, or one step
// of it, and Back leads to the other app again. There anybody reports the roadmap, and an account blocks the person who made it.
//
//   node drive/roadmap.mjs [--abi arm64-v8a] [--built]
//
// Pictures of what it saw lie in build/drive afterwards. It clears what the app has kept on the phone.

import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';

import {
  adb,
  allHolds,
  APP,
  installProbe,
  keyboardIsUp,
  open,
  OPTIONS,
  phone,
  picture,
  pictures,
  say,
  screen,
  windowInFront,
  within,
} from './phone.mjs';
import { Services, SERVICES_PORT } from './services.mjs';

const ROADMAP = 'Big plan';
const STEP = 'Small task';
// Long enough to stand in the middle of its row, where a tap lands.
const NOTE = 'See how the neighbor did it';
const OUTER = 'Whole house';
const OPENER = 'All of it';

// What the roadmaps' service answers to whoever has no account and asks for a roadmap that somebody shows, as it once did.
const SHARED = JSON.parse(readFileSync(join(import.meta.dirname, 'shared-roadmap.json'), 'utf8'));
const SHARED_ID = SHARED.pages[0].scope.replace('tree/', '');
const SHARED_LINK = `https://windmill.works/t/${SHARED_ID}`;
const WRITTEN_NOTE = `[${NOTE}](${SHARED_LINK})`;
const SHARED_STEPS = new Map(SHARED.pages[0].rows.filter(({ t }) => t === 'node').map(({ id, f }) => [f.label[0], id]));
const PROGRESS = {
  marks: [{ node: SHARED_STEPS.get('Original roadmap'), status: 'complete', at: '1798641799790:0:sharer', markedAt: 1798641799790 }],
  subtrees: [],
};

const { values: asked } = parseArgs({ options: OPTIONS });

const find = (words) => screen().find((part) => part.said === words);
const shows = async (words) => (await within(10_000, () => find(words))) !== null;
const holds = async (words) => (await within(10_000, () => screen().some((part) => part.said.includes(words)))) !== null;
const type = (words) => phone(`input text '${words.replaceAll(' ', '%s')}'`);
const openApp = () => open(`${APP}/.MainActivity`);

// A phone that has just started asks for nothing before the service has said which one it is.
function told(asked, body, headers) {
  if (asked === 'GET /roadmap/v1/sync/hello') {
    const schema = Number(headers['sync-schema']);
    return { as: null, epoch: SHARED.epoch, minSchema: 1, registry: 'roadmap', schema, serverTime: Date.now() };
  }

  if (asked === `GET /v1/trees/${SHARED_ID}/progress`) return PROGRESS;

  return asked === 'POST /roadmap/v1/sync/pull' && body.includes(SHARED_ID) ? SHARED : null;
}

const askedBy = [];
const services = new Services(null, (method, address, body, headers) => {
  const answer = told(`${method} ${address}`, body, headers);
  if (answer === null) return null;

  askedBy.push(headers.authorization ?? 'nobody');
  return { status: 200, told: answer };
});

let taken = 0;
async function keepPicture(name) {
  await sleep(1_000);
  taken += 1;
  writeFileSync(join(pictures, `roadmap-${taken}-${name}.png`), picture());
}

async function tap(words) {
  const part = await within(10_000, () => find(words));
  if (part === null) throw new Error(`no ${words} on the screen, only: ${screen().map(({ said }) => said).join(', ')}`);
  phone(`input tap ${part.x} ${part.y}`);
}

// A field has the caret as its page opens, and the keyboard says that it is up before it takes letters.
async function name(words) {
  await sleep(2_000);
  type(words);
  await shows(words);
}

async function makeRoadmap() {
  console.log('\nA first roadmap');
  await openApp();
  await tap('Skip');
  await shows('Where to start?');
  await tap('Roadmap');
  say(await shows('No roadmaps yet'), 'a room that nobody has used says so');
  await keepPicture('no-roadmaps');

  await tap('New roadmap');
  await shows('Name your roadmap');
  await name(ROADMAP);
  await keepPicture('new-roadmap');
  await tap('Create');
  say(await holds('0 of 1 done'), 'a roadmap opens on its Board once it is made, with a first step');
  await keepPicture('board');
}

async function addStep() {
  console.log('\nA step');
  await tap('New step');
  await shows('Name this step');
  await name(STEP);
  await keepPicture('new-step');
  await tap('Create');
  say((await holds('0 of 2 done')) && (await shows(STEP)), 'a step stands on the Board once it is made');
  await keepPicture('step-made');
}

// On the map a step says its name, how it stands and its kind, and so does the foot while the step is selected.
async function lookAtGraph() {
  console.log('\nThe Graph');
  const said = () => screen().filter((part) => part.said.startsWith(`${STEP}, Up next, `)).length;

  await tap('Graph');
  say((await holds('Graph, 0 of 2 done.')) && (await within(10_000, () => said() === 1)) !== null, 'the Graph shows the steps of the Board');
  await keepPicture('graph');

  const step = screen().find((part) => part.said.startsWith(`${STEP}, `));
  phone(`input tap ${step.x} ${step.y}`);
  say((await within(10_000, () => said() === 2)) !== null, 'a step is selected at a tap, and stands at the foot');
  await keepPicture('graph-selected');

  const foot = screen().filter((part) => part.said.startsWith(`${STEP}, `)).sort((one, other) => other.y - one.y)[0];
  phone(`input tap ${foot.x} ${foot.y}`);
  say(await shows('Complete'), 'the foot opens the page of the step');
  phone('input keyevent BACK');
  say((await within(10_000, () => said() === 2)) !== null, 'and Back leads to the Graph, where it is still selected');

  phone('input keyevent BACK');
  say((await within(10_000, () => said() === 1)) !== null && (await shows('Show Board')), 'Back lets go of it and stays on the Graph');

  phone(`input swipe ${step.x} ${step.y} ${step.x} ${step.y + 200} 100`);
  await keepPicture('graph-moved');
  await tap('Show Board');
  say(await shows(STEP), 'and the Board is a tap away');
}

// Android ends the app without a word to it, so the note is only there again if it was kept while it was written.
async function writeNote() {
  console.log('\nA note, and the end of the app');
  await tap(STEP);
  say(await shows('Complete'), 'a tap on a step opens its page');
  await keepPicture('step');

  await tap('New subtask');
  await name(WRITTEN_NOTE);
  say(keyboardIsUp() && (await shows('Back')), 'the bar of the page stays while the keyboard is up');
  await tap('Make this a note');
  say((await shows(WRITTEN_NOTE)) && (await shows('Save')), 'what is written becomes the note of the step');
  await sleep(3_000);
  phone(`am force-stop ${APP}`);
  await openApp();
  await tap(STEP);
  say((await shows(WRITTEN_NOTE)) && (await shows('Save')), 'and is there after the end of the app, still to be saved');
  await keepPicture('note-unsaved');

  await tap('Save');
  say((await shows('Complete')) && (await shows(NOTE)), 'and stands on the page once it is saved');
  await keepPicture('note-saved');

  await tap(NOTE);
  say((await shows('Original roadmap')) && (await shows('Show Board')), 'a link in it opens somebody else\'s roadmap');
  phone('input keyevent BACK');
  say((await shows('Complete')) && (await shows(NOTE)), 'from where Back leads to the step again');
}

async function completeStep() {
  console.log('\nDone');
  await tap('Complete');
  say(await shows('Reset'), 'a step that is ticked off can be taken back at once');
  await sleep(3_000);
  phone('input keyevent KEYCODE_BACK');
  say(await holds('1 of 2 done'), 'and is counted on the Board');
  say((await within(10_000, () => !find(STEP))) !== null, 'and goes from what can be done next');
  await keepPicture('step-done');
}

async function openAgain() {
  console.log('\nOpened again');
  phone(`am force-stop ${APP}`);
  await openApp();
  say((await holds(ROADMAP)) && (await holds('1 of 2 done')), 'the app opens on the roadmap, as far as it was');
  await keepPicture('opened-again');

  await tap('Done');
  say(await shows(STEP), 'and the step is among those that are done');
  await keepPicture('done');
}

// Its first step has the roadmap's name, and stands under the title.
function tapTitle() {
  const title = screen().filter((part) => part.said === ROADMAP).sort((one, other) => one.y - other.y)[0];
  phone(`input tap ${title.x} ${title.y}`);
}

async function lookBack() {
  console.log('\nWhat happened');
  phone('input keyevent BACK');
  await holds('1 of 2 done');
  tapTitle();
  await tap('Roadmap details');
  await tap('Activity');
  say((await shows('Completed')) && (await shows(STEP)), 'the activity tells that the step was done');
  await keepPicture('activity');

  await tap(STEP);
  say(await shows('New subtask'), 'and leads to its page');
  phone('input keyevent BACK');
  say(await holds('1 of 2 done'), 'from where Back leads to the Board');
}

// Nobody is signed in on this phone.
async function askToShare() {
  console.log('\nSharing');
  tapTitle();
  await tap('Share');
  say((await shows('Public link')) && (await shows('Sign in to share a roadmap.')), 'sharing says that it takes an account');
  await keepPicture('share');

  await tap('Sign in');
  say(await shows('Sign in to share this roadmap.'), 'and leads to one');
  phone('input keyevent BACK');
  say(await shows('Public link'), 'from where Back leads to the sheet again');
  phone('input keyevent BACK');
  say(await holds('1 of 2 done'), 'and then to the Board');
}

// Nobody is signed in on this phone. The page of the journal's own drive has the clipboard, and goes to it as it is opened again.
async function pasteLink() {
  const copy = () => open(`${APP}/.probe.JournalActivity`, `--es copies https://windmill.works/t/${SHARED_ID}`);
  await copy();
  await copy();
  phone('input keyevent BACK');

  await tap('A copied link');
  say((await holds('Original roadmap')) && (await holds('Someone else’s')), 'a pasted link shows somebody else\'s roadmap');
  say(askedBy.length > 0 && askedBy.every((who) => who === 'nobody'), 'which was asked for with no credential');
  await keepPicture('pasted-link');

  await tap('Sign in to fork');
  say(await shows('Sign in to fork this roadmap.'), 'and a copy of it takes an account');
  phone('input keyevent BACK');
  say(await holds('Original roadmap'), 'from where Back leads to it again');
}

// The roadmap that is opened knows nothing of it. The step that opens it is done once it is, and says how far it has come.
async function goInside() {
  console.log('\nA roadmap inside another');
  tapTitle();
  await tap('All roadmaps…');
  await tap('New roadmap');
  await shows('Name your roadmap');
  await name(OUTER);
  await tap('Create');
  await holds('0 of 1 done');
  await tap('New step');
  await shows('Name this step');
  await name(OPENER);
  await tap('Create');
  await holds('0 of 2 done');

  await tap(OPENER);
  await tap('Open the menu');
  await tap('Edit details');
  await tap('Roadmap');
  say((await shows(OUTER)) && (await shows('This roadmap')), 'the roadmaps that a step may open are listed, and its own says why it is not one');
  await keepPicture('attach');
  await pasteLink();
  await tap(ROADMAP);
  await shows('Details');
  phone('input keyevent BACK');
  say((await shows('Open roadmap')) && (await shows('1 of 2 done')), 'the step says how far the roadmap has come that it opens');
  await keepPicture('opens-a-roadmap');

  await tap('Open roadmap');
  say((await shows(ROADMAP)) && (await shows('Graph')), 'and leads into it');
  await keepPicture('inside');

  phone('input keyevent HOME');
  const ended = await within(20_000, () => {
    phone(`am kill ${APP}`);
    return !phone(`pidof ${APP} || true`);
  });
  await openApp();
  say(ended !== null && (await shows(ROADMAP)) && (await shows('Graph')), 'where the app stands again after Android has ended it');

  phone('input keyevent BACK');
  say((await shows('Open roadmap')) && (await shows(OPENER)), 'Back leads to the page of the step');
  phone('input keyevent BACK');
  say((await shows(OUTER)) && (await shows('Graph')), 'and then to the roadmap it stands in');
  await keepPicture('outside-again');
}

// Android asks the site which app its links belong to, and this phone is told it instead.
function letLinksOpenTheApp() {
  const hasLinksByAddress = Number(phone('getprop ro.build.version.sdk')) >= 31;
  phone(hasLinksByAddress ? `pm set-app-links --package ${APP} 1 windmill.works` : `pm set-app-link --user 0 ${APP} always`);
}

function tapLinkElsewhere(link) {
  phone('input keyevent HOME');
  phone(`am start -W -a android.intent.action.VIEW -c android.intent.category.BROWSABLE -d '${link}'`);
}

// Nobody is signed in on this phone.
async function followLinks() {
  console.log('\nA link in another app');
  askedBy.length = 0;
  tapLinkElsewhere(SHARED_LINK);
  say((await shows('Original roadmap')) && (await shows('Show Board')), 'a link in another app opens somebody else\'s roadmap');
  say(await holds('1 of 3 done'), 'and says how far they are');
  say(askedBy.length > 0 && askedBy.every((who) => who === 'nobody'), 'which was asked for with no credential');
  await keepPicture('by-link');
  await object();
  phone('input keyevent BACK');
  say((await within(10_000, () => !windowInFront().includes(APP))) !== null, 'Back leads to where the link was');
  await openApp();
  say((await shows(OUTER)) && (await shows('Graph')), 'and the app stands where it was left');

  tapLinkElsewhere(`${SHARED_LINK}#?step=${SHARED_STEPS.get('Big task')}`);
  const isOnStep = () => find('Big task') && find('Fork roadmap') && !find('Show Board');
  say((await within(10_000, isOnStep)) !== null, 'a link to one step opens that step');
  await keepPicture('step-by-link');

  await tap('Fork roadmap');
  say(await shows('Sign in to fork this roadmap.'), 'of which a copy takes an account');
  phone('input keyevent BACK');
  say((await within(10_000, isOnStep)) !== null, 'from where Back leads to the step again');
}

// The line that thanks for the report passes, so the service is asked what it got.
async function object() {
  await tap('Original roadmap');
  await tap('Report roadmap');
  say(await holds('Windmill gets this roadmap'), 'a report says what it sends');
  await tap('Send');
  const isReported = () => services.reports.length === 1 && !find('Report this roadmap');
  say((await within(10_000, isReported)) !== null, 'and leaves without an account');
  const [{ context, message }] = services.reports;
  say(`${context} ${message}` === `roadmap-report Roadmap:\n${SHARED_ID}`, 'with the roadmap and nothing else');

  await tap('Original roadmap');
  await tap('Block this person');
  say(await shows('Sign in to block this person.'), 'to block whoever made it takes an account');
  say(await holds('you agree to the Terms'), 'and the way in names the terms');
  await keepPicture('sign-in-to-block');
  phone('input keyevent BACK');
  say(await shows('Show Board'), 'from where Back leads to the roadmap again');
}

mkdirSync(pictures, { recursive: true });
await installProbe(asked);
await services.listen();
adb('reverse', `tcp:${SERVICES_PORT}`, `tcp:${SERVICES_PORT}`);
phone(`pm clear ${APP}`);
phone('logcat -b crash -c');
letLinksOpenTheApp();

try {
  await makeRoadmap();
  await addStep();
  await lookAtGraph();
  await writeNote();
  await completeStep();
  await openAgain();
  await lookBack();
  await askToShare();
  await goInside();
  await followLinks();
} catch (error) {
  say(false, error.message);
} finally {
  adb('reverse', '--remove', `tcp:${SERVICES_PORT}`);
  services.close();
}

const crashes = phone('logcat -b crash -d -v raw');
const whole = !crashes.includes(APP);
say(whole, `the app has not crashed on the way${whole ? '' : `:\n${crashes}`}`);
process.exit(allHolds() ? 0 : 1);
