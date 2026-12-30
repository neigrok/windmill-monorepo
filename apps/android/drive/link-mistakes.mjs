// A trial: each mistake planted in the link by which a workout is read, and the tests that turn red for it.
import { spawnSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';

const GYM = 'gym/src/main/kotlin/works/windmill/gym/';
const LINKS = `${GYM}sharing/WorkoutLinks.kt`;
const SHEET = `${GYM}sharing/WorkoutLinkSheet.kt`;
const LOG = `${GYM}log/LogRoom.kt`;
const APP = 'app/src/main/kotlin/works/windmill/app/';
const KEEPER = `${APP}WorkoutLinksKeeper.kt`;
const SEAT = `${APP}WindmillApplication.kt`;
const COPY = 'design/src/main/kotlin/works/windmill/design/over/WaysOut.kt';
const LINK = '../../packages/device/crates/gym/src/workout_link.rs';

const gradle = (task, tests) => `timeout 900 ./within-limits.sh ./gradlew ${task} --rerun ${tests} 2>&1`;
const inRoom = gradle(':gym:testDebugUnitTest', '--tests "*WorkoutLinkSheetTest"');
const inApp = gradle(':app:testProbeUnitTest', '--tests "*WorkoutLinksKeeperTest" --tests "*WindmillApplicationTest"');
const inLibrary = 'cd ../../packages/device && timeout 900 cargo test --locked -p device_gym --lib workout_link 2>&1';
const onTheServicesWords = 'cd ../../packages/device && timeout 1500 cargo test --locked -p device_testing --test syncing -- sharing 2>&1';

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
    if (text.split(from).length !== 2) throw new Error(`${name}: ${text.split(from).length - 1} such places`);
    writeFileSync(file, text.replace(from, () => to));
  }
  if (process.argv[2] !== 'places') told(run, name);
  for (const [file, text] of before) writeFileSync(file, text);
}

if (process.argv[2] !== 'places') for (const run of [inRoom, inApp, inLibrary, onTheServicesWords]) told(run, 'as it is');

plant(inLibrary, 'a link is ended by the call that makes it', [LINK, 'ServiceCall::new(CallMethod::Delete,', 'ServiceCall::new(CallMethod::Post,']);
plant(inLibrary, 'an address of no letters is a link', [LINK, '.filter(|url| !url.is_empty())', '']);
plant(inLibrary, 'any address that is not there means a workout that is not', [LINK, 'answer.is_refused(404, "unknown-record")', 'answer.status() == Some(404)']);
plant(inLibrary, 'a session that ended is a failure like others', [LINK, '        if answer.status() == Some(401) {\n            return LinkTrouble::SignedOut;\n        }\n', '']);
plant(inLibrary, 'any good answer ends a link', [LINK, 'Some(204) => Ok(()),', 'Some(200..=299) => Ok(()),']);
plant(onTheServicesWords, 'its end is read by another name than the service gives it', [LINK, 'answered.get("expiresAt")', 'answered.get("endsAt")']);
plant(inRoom, 'what is copied is not said', [LINKS, 'shared = shared?.copy(link = live.copy(isCopied = true))', 'shared = shared?.copy(link = live)']);
plant(inRoom, 'an answer finds whichever sheet is open', [LINKS, '            if (shared !== asked) return@launch\n', '']);
plant(inRoom, 'one account sees what another was told', [LINKS, 'if (this.account == account) this else SharedWorkout(id, account)', 'copy(account = account)']);
plant(inRoom, 'a trouble stays after it is over', [LINKS, 'copy(isUnderWay = true, trouble = null)', 'copy(isUnderWay = true)']);
plant(inRoom, 'a link that was ended is live still', [LINKS, 'LinkEnd.Revoked -> told.copy(link = LinkStands.Revoked)', 'LinkEnd.Revoked -> told']);
plant(inRoom, 'a session that ended leads nowhere', [SHEET, '        work.forgetTrouble()\n        seat.onSignIn()\n', '        work.forgetTrouble()\n']);
plant(inRoom, 'the sheet lies over the sign-in', [SHEET, 'isOpen = open != null && !seat.isCovered', 'isOpen = open != null']);
plant(inRoom, 'another app is told more than the link', [SHEET, 'context.handOn(address)', 'context.handOn(address, copied)']);
plant(inRoom, 'a live link that could not be ended is said not to be made', [SHEET, 'if (isLive) R.string.link_live_offline else', 'if (!isLive) R.string.link_live_offline else']);
plant(inRoom, 'a row shares the newest workout', [LOG, 'place.sharing.work.share(it.id)', 'place.sharing.work.share("legs")']);
plant(inRoom, 'a clipboard that holds the link is told nothing of', [COPY, '                done()\n', '']);
plant(inApp, 'a link is asked for with no session', [KEEPER, 'calls.carry(it, session)', 'calls.carry(it, session = null)']);
plant(inApp, 'whoever has no session is told that it failed', [KEEPER, 'Holding.Nothing -> return LinkEnd.NotDone(LinkTrouble.SignedOut)', 'Holding.Nothing -> return LinkEnd.NotDone(LinkTrouble.Failed)']);
plant(inApp, 'what is ended is asked for instead', [KEEPER, 'revokeWorkoutLinkCall(workout), ::hearWorkoutLinkRevoked', 'workoutLinkCall(workout), ::hearWorkoutLink']);
plant(inApp, 'the sheet waits for whoever came out elsewhere', [SEAT, 'signIn.offer(offer) { if (it == OfferTurn.Strayed) workoutLinks.close() }', 'signIn.offer(offer) { }']);
plant(inApp, 'whoever signed in is still asked to', [SEAT, 'person?.takeUnless { it.isPaused }?.account', 'person?.takeIf { it.isPaused }?.account']);
