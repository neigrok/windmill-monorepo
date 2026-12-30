// A trial: the mistakes in Coach that no test found, planted again, and the tests that turn red for each now.
import { spawnSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';

const KEEPER = 'app/src/main/kotlin/works/windmill/app/CoachCallsKeeper.kt';
const TURNS = 'app/src/main/kotlin/works/windmill/app/ai/CoachTurns.kt';
const COACH = 'coach/src/main/kotlin/works/windmill/coach/';
const OPEN = `${COACH}OpenTalk.kt`;
const FOOT = `${COACH}CoachFoot.kt`;
const WORK = `${COACH}TalkWork.kt`;
const OVER = `${COACH}OverTalk.kt`;
const REPORT = `${COACH}ReportDialog.kt`;
const SIGHT = `${COACH}PartsInSight.kt`;
const TYPED = `${COACH}field/TypedQuestion.kt`;
const CRATES = '../../packages/device/crates';
const TURN = `${CRATES}/app/src/coach_turn.rs`;
const DESK = `${CRATES}/account/src/account_desk.rs`;

const gradle = (task, tests) => `timeout 900 ./within-limits.sh ./gradlew ${task} --rerun ${tests} 2>&1`;
const inField = gradle(':coach:testDebugUnitTest', '--tests "*TypedQuestionTest"');
const inGym = gradle(':gym:testDebugUnitTest', '--tests "*CoachTest" --tests "*CoachFieldTest" --tests "*ProposalTest"');
const inApp = gradle(':app:testProbeUnitTest', '--tests "*CoachTurnsTest" --tests "*WindmillApplicationTest"');
const inLibrary = 'cd ../../packages/device && timeout 900 cargo test --locked -p device_testing --test coaching 2>&1';

function told(run, name) {
  const ran = spawnSync('bash', ['-c', `ulimit -v 40000000; ${run}`], { encoding: 'utf8', maxBuffer: 1 << 26 });
  const inKotlin = [...ran.stdout.matchAll(/^(\S+) > (.+) FAILED\n/gm)].map((found) => found[2]);
  const inRust = [...ran.stdout.matchAll(/^test (\S+) \.\.\. FAILED/gm)].map((found) => found[1].split('::').pop());
  const isBuilt = !/Compilation error|could not compile/.test(ran.stdout);
  console.log(`== ${name}: ${ran.status === 0 ? 'green' : `red ${ran.status}`} ${isBuilt ? [...inKotlin, ...inRust].join(' | ') : 'it does not build'}`);
  if (!isBuilt) console.log(ran.stdout.split('\n').filter((line) => /^e:|^error|-->/.test(line)).slice(0, 4).join('\n'));
}

function plant(run, name, ...edits) {
  const before = new Map(edits.map(([file]) => [file, readFileSync(file, 'utf8')]));
  for (const [file, from, to] of edits) {
    const text = readFileSync(file, 'utf8');
    if (text.split(from).length !== 2) throw new Error(`${name}: no such place`);
    writeFileSync(file, text.replace(from, () => to));
  }
  if (process.argv[2] !== 'places') told(run, name);
  for (const [file, text] of before) writeFileSync(file, text);
}

if (process.argv[2] !== 'places') for (const run of [inField, inGym, inApp, inLibrary]) told(run, 'as it is');

plant(inField, 'the next field is not kept', [TYPED, '?: ask()?.also(::take)', '?: ask()']);
plant(inField, 'a photo that is chosen is let go', [TYPED, 'if (photo.asked?.id != opened.picture?.id) {', 'if (photo.asked?.id != opened.picture?.id || true) {']);
plant(inGym, 'what came back is not read into its field', [FOOT, '{ question.readWhereEmpty() }', '{ }']);
plant(inGym, 'a word stands over a question that leaves', [FOOT, 'it != conversation && !isLeaving', 'it != conversation']);
plant(inGym, 'whoever went to another conversation is brought back', [OPEN, 'if (conversation == null) copy(conversation = id, messages = MESSAGES_AT_ONCE) else this', 'copy(conversation = id, messages = MESSAGES_AT_ONCE)']);
plant(inGym, 'a second report goes beside the first', [WORK, '        if (isReporting) return\n', '']);
plant(inGym, 'a trouble is said twice', [OVER, 'stringResource(trouble.words).takeIf { !isOpen }', 'stringResource(trouble.words)']);
plant(inGym, 'a report takes any length', [REPORT, 'maxLengthTrim(MOST_LETTERS * TAKEN_TIMES)', 'maxLengthTrim(MOST_LETTERS * TAKEN_TIMES * 100)']);
plant(inGym, 'its first line is enough', [SIGHT, 'shown.viewportEndOffset - head', 'shown.viewportEndOffset - head / 100']);
plant(inGym, 'the cards of a conversation that is closed stay in sight', [SIGHT, 'onDispose { parts = emptyList() }', 'onDispose { }']);
plant(inApp, 'a report of nothing came through', [KEEPER, 'val call = store.report(report) ?: return ReportTrouble.NotTaken', 'val call = store.report(report) ?: return null']);
plant(inApp, 'an old reason stays over the next question', [KEEPER, '        refused = null\n        if (!isTurnedOn())', '        if (!isTurnedOn())']);
plant(inApp, 'every recorded refusal lasts', [KEEPER, 'refusal?.takeIf { it.why.lasts }', 'refusal']);
plant(inApp, 'the network back leaves the word of no connection', [KEEPER, 'notTaken.refusal.why == CoachAccess.OFFLINE) refused = null', 'notTaken.refusal.why != CoachAccess.OFFLINE) refused = null']);
plant(inApp, 'the reason stays for the next account', [KEEPER, '        consent?.answer(AiChoice.DISMISSED)\n        refused = null', '        consent?.answer(AiChoice.DISMISSED)']);
plant(inApp, 'the question about the AI service stays for the next account', [KEEPER, '        consent?.answer(AiChoice.DISMISSED)\n        refused = null', '        refused = null']);
plant(inApp, 'Coach that is off stands open', [KEEPER, 'notTaken.refusal.why == CoachAccess.SWITCHED_OFF -> CoachStands.Absent', 'notTaken.refusal.why == CoachAccess.SWITCHED_OFF -> CoachStands.Open']);
plant(inApp, 'a turn that ends unplaced holds its field for ever', [TURNS, '            shown.placed.complete(Unit)\n            shown.ended', '            shown.ended']);
plant(inApp, 'a paused account asks', [TURNS, 'is SignedIn.Paused, null -> return null', 'is SignedIn.Paused, null -> null']);
plant(inLibrary, 'every wake loses the request', [TURN, '.filter(|carried| !carried.is_timed)', '.filter(|_| true)']);
plant(inLibrary, 'a written store is not told', [TURN, 'match standing.product.is_kicked() {', 'match false {']);
plant(inLibrary, 'an answered sign-out changes no hands', [DESK, 'KeptSignOut::Answered(_) => return Ok(true),', 'KeptSignOut::Answered(_) => return Ok(false),']);
