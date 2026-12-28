// Writes on the journal's page as a person does, over a store of the page's own, and says where the page does
// otherwise than it should: a journal that nobody has written in says how to begin; an earlier page is deleted once it is
// asked for twice, or stays and says so; the keyboard comes with Write and goes with Back; the words outlive a phone turned on its
// side, another app and the end of ours; another phone's words join a person's own; and a paste is taken or refused whole.
//
//   node drive/journal.mjs [--abi arm64-v8a] [--built]
//
// Pictures of what it saw lie in build/drive afterwards.

import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { parseArgs } from 'node:util';

import { allHolds, APP, installProbe, open, OPTIONS, phone, picture, say as tell, within } from './phone.mjs';

const BACK = 4;
const HOME = 3;
const PASTE = 279;
const SENTENCES_STAY = 'accessibility_non_interactive_ui_timeout_ms';
const PAGE = `${APP}/.probe.JournalActivity`;
const HINT = 'Start anywhere.';
const KEPT = 'Couldn’t delete the page. Try again.';
const REFUSED = 'That’s too long for one page, so nothing was added.';

const { values: asked } = parseArgs({ options: OPTIONS });
const pictures = join(import.meta.dirname, '../build/drive');

function nodes() {
  const file = '/sdcard/windmill.xml';
  const written = phone(`rm -f ${file}; uiautomator dump ${file} >/dev/null 2>&1; cat ${file} 2>/dev/null || true`);
  const attribute = (node, name) => new RegExp(`${name}="([^"]*)"`).exec(node)?.[1] ?? '';

  return [...written.matchAll(/<node [^>]*>/g)].map(([node]) => {
    const [left, top, right, bottom] = attribute(node, 'bounds').match(/-?\d+/g).map(Number);
    return {
      text: attribute(node, 'text'),
      says: attribute(node, 'content-desc'),
      field: attribute(node, 'class') === 'android.widget.EditText',
      focused: attribute(node, 'focused') === 'true',
      x: Math.round((left + right) / 2),
      y: Math.round((top + bottom) / 2),
    };
  });
}

const field = () => nodes().find((node) => node.field);
const keyboardIsUp = () => /mInputShown=true/.test(phone('dumpsys input_method'));
const becomes = async (holds) => (await within(10_000, holds)) !== null;
// Android 14's own keyboard hangs for over a minute once a very long text is copied, and drops the letters of the next walk.
const beginKeyboardAnew = () => {
  const [keyboard] = phone('settings get secure default_input_method').split('/');
  if (keyboard && keyboard !== 'null') phone(`am force-stop ${keyboard}`);
};
const press = (key) => phone(`input keyevent ${key}`);
const type = (words) => phone(`input text '${words.replaceAll(' ', '%s')}'`);
const openPage = (extras = '') => open(PAGE, extras);
const reads = (words) => becomes(() => field()?.text === words);

// What went wrong is seen best at once.
async function say(holds, text) {
  tell(holds, text);
  if (!holds) await keepPicture('wrong', 0);
}

let taken = 0;
async function keepPicture(name, afterMs = 1_000) {
  await sleep(afterMs);
  taken += 1;
  writeFileSync(join(pictures, `journal-${taken}-${name}.png`), picture());
}

async function tap(what, holds) {
  const node = await within(10_000, () => nodes().findLast(holds));
  if (node === null) throw new Error(`there is no ${what} on the page`);
  phone(`input tap ${node.x} ${node.y}`);
}

// Android 11 has another name for it.
async function turn(quarters) {
  phone(`cmd window user-rotation lock ${quarters} >/dev/null 2>&1; cmd window set-user-rotation lock ${quarters} >/dev/null 2>&1; true`);
  const isTurned = await becomes(() => {
    const [width, height] = [0, 4].map((byte) => picture().readUInt32BE(16 + byte));
    return width > height === (quarters === 1);
  });
  await sleep(3_000);
  return isTurned;
}

async function write() {
  await tap('Write', (node) => node.says === 'Write');
  const isUp = await becomes(keyboardIsUp);
  // It says that it is up before it takes letters, in any field.
  await sleep(2_000);
  return isUp;
}

async function paste(letters) {
  await openPage(`--ei copied ${letters}`);
  await sleep(1_500);
  press(PASTE);
}

async function openFirst() {
  console.log('\nA first open');
  await openPage('--ez first true');
  await say(await becomes(() => nodes().some((node) => node.text === HINT)), 'an empty journal says where to start');
  await keepPicture('first-open');

  await write();
  await keepPicture('first-writing');
  type('Big task');
  await say(await reads('Big task'), 'and takes the first words');
  press(BACK);
  await say(await becomes(() => !keyboardIsUp()), 'and the keyboard goes');
  await keepPicture('first-written');
  phone(`am force-stop ${APP}`);
}

async function readBack() {
  console.log('\nReading back');
  const [width, height] = [0, 4].map((byte) => picture().readUInt32BE(16 + byte));
  const swipe = (from, to) => phone(`input swipe ${[width / 2, height * from, width / 2, height * to].map(Math.round).join(' ')} 400`);
  const barStands = () => nodes().some((node) => node.says === 'Journal' && node.y > 0);

  for (let times = 0; times < 3; times += 1) swipe(0.3, 0.8);
  await say(await becomes(barStands), 'the bar stands over the days gone by');
  await keepPicture('reading-back');
  swipe(0.8, 0.3);
  await say(await becomes(() => !barStands()), 'and leaves as one reads on');
  await keepPicture('reading-on');

  await write();
  press(BACK);
  await say(await becomes(() => !keyboardIsUp() && nodes().some((node) => node.text === 'Small task 1')), 'Write goes back to tonight');
}

async function askToDelete() {
  await tap("yesterday's date", (node) => node.says.endsWith(', read only'));
  await sleep(1_000);
  await keepPicture('menu', 0);
  await tap('Delete page', (node) => node.text === 'Delete page');
  await say(await becomes(() => nodes().some((node) => node.text === 'You can’t undo this.')), 'a page is asked for once more');
  await keepPicture('question', 0);
}

async function deletePage() {
  console.log('\nDeleting a page');
  await openPage('--ez keeps true');
  await askToDelete();
  await tap('Delete page', (node) => node.text === 'Delete page');
  await say(await becomes(() => nodes().some((node) => node.text === KEPT)), 'one that could not be deleted is said');
  await say(nodes().some((node) => node.text === 'Small task 1'), 'and stands as it was');
  await keepPicture('not-deleted', 0);
  await tap('Dismiss', (node) => node.says === 'Dismiss');
  await say(await becomes(() => !nodes().some((node) => node.text === KEPT)), 'until it is closed');

  await openPage('--ez keeps false');
  await askToDelete();
  await tap('Cancel', (node) => node.text === 'Cancel');
  await sleep(1_000);
  await say(nodes().some((node) => node.text === 'Small task 1'), 'Cancel leaves the page');
  await askToDelete();
  await tap('Delete page', (node) => node.text === 'Delete page');
  await say(await becomes(() => !nodes().some((node) => node.text === 'Small task 1')), 'and Delete page takes it away');
  await keepPicture('deleted');
}

async function writeTonight() {
  console.log('\nWriting');
  await openPage();
  await say(await becomes(() => nodes().some((node) => node.text === 'Small task 1')), 'the page opens on the last days');
  await say(!keyboardIsUp(), 'without the keyboard');
  await keepPicture('at-rest');

  await say(await write(), 'Write brings the keyboard');
  type('Big task');
  await say(await reads('Big task'), 'and what is typed stands on the page');
  await keepPicture('writing');

  press(BACK);
  await say(await becomes(() => !keyboardIsUp() && !field()?.focused), 'Back lowers the keyboard and ends the writing');
  await say(phone('dumpsys activity activities').includes('JournalActivity'), 'and leaves the page open');
}

async function goElsewhere() {
  console.log('\nTurned, and left for a while');
  await write();
  await say(await turn(1), 'the phone is turned');
  await say(await reads('Big task'), 'the words are there on a phone turned on its side');
  await say(await becomes(() => keyboardIsUp() && field()?.focused), 'and the writing goes on');
  await keepPicture('on-its-side');
  await turn(0);
  await say(await becomes(() => keyboardIsUp() && field()?.focused), 'and once more when it is turned back');
  await keepPicture('turned-back');

  press(HOME);
  await sleep(1_500);
  await openPage();
  await say(await reads('Big task'), 'the words are there after another app');
  await say(await becomes(() => field()?.focused), 'and the caret is where it was');
  await keepPicture('after-another-app');
}

// What was typed is on the disk 600 ms after the last letter, whatever ends the app then.
async function endTheApp() {
  console.log('\nEnded while writing');
  // Write lies under the keyboard while it is up, and a tap there would be one on its keys.
  if (!keyboardIsUp()) await write();
  type(' kept');
  await sleep(3_000);
  phone(`am force-stop ${APP}`);
  await openPage('--ez stays true');
  await say(await reads('Big task kept'), 'the words are there when the app is opened again');
  await say(nodes().some((node) => node.text === 'Small task 2'), 'and so are the days before');
  await keepPicture('opened-again');

  await say(await write(), 'and Write goes on from there');
}

async function meetAnotherPhone() {
  console.log('\nAnother phone');
  await openPage("--es elsewhere 'done'");
  type(' too');
  await say(await becomes(() => field()?.text.includes('too')), 'its words take nothing from under the caret');

  // They wait for as long as the keyboard holds a word.
  press(BACK);
  const joined = await becomes(() => ['done', 'too'].every((word) => field()?.text.includes(word)));
  await say(joined, "and join tonight's once the writing ends");
  await keepPicture('joined');
}

// The long one last, for Android 11 on an emulator takes nothing onto the clipboard after it, and on a page begun anew,
// for one of 20,000 letters takes longer to read out than the sentence stays.
async function pasteLongTexts() {
  console.log('\nPastes');
  if (!keyboardIsUp()) await write();
  await paste(20_000);
  await say(await becomes(() => (field()?.text.length ?? 0) > 20_000), '20,000 letters are taken');

  phone(`am force-stop ${APP}`);
  await openPage();
  await write();
  // A sentence stays for as long as a person has asked Android for, and a slow phone is read out slowly.
  phone(`settings put secure ${SENTENCES_STAY} 60000`);
  await paste(200_000);
  await say(await becomes(() => nodes().some((node) => node.text === REFUSED)), '200,000 are refused, and the page says so');
  await say(keyboardIsUp(), 'above the keyboard');
  await keepPicture('too-long', 0);
  // A journal with pages in it has no hint left to be read out.
  await say(field()?.text === '', 'whole');
}

mkdirSync(pictures, { recursive: true });
installProbe(asked);
phone(`am force-stop ${APP}`);
phone('logcat -b crash -c');
const turns = phone('settings get system accelerometer_rotation');

try {
  await turn(0);

  await openFirst();
  await writeTonight();
  await readBack();
  await deletePage();
  await goElsewhere();
  await endTheApp();
  await meetAnotherPhone();
  await pasteLongTexts();
} catch (error) {
  await keepPicture('where-it-ended');
  await say(false, error.message);
} finally {
  await turn(0);
  phone(`settings put system accelerometer_rotation ${turns}`);
  phone(`settings delete secure ${SENTENCES_STAY}`);
  beginKeyboardAnew();
}

const crashes = phone('logcat -b crash -d -v raw');
const whole = !crashes.includes(APP);
await say(whole, `the app has not crashed on the way${whole ? '' : `:\n${crashes}`}`);
process.exit(allHolds() ? 0 : 1);
