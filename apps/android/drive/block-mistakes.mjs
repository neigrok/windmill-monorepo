// A trial: each mistake planted in the report of a roadmap and in the block of whoever made one, and the tests that turn red for it.
import { spawnSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';

const ROOM = 'roadmap/src/main/kotlin/works/windmill/roadmap/cover/';
const OBJECTIONS = `${ROOM}Objections.kt`;
const LINKED = `${ROOM}LinkedRoadmap.kt`;
const APP = 'app/src/main/kotlin/works/windmill/app/';
const KEEPER = `${APP}SharedRoadmapsKeeper.kt`;
const PEOPLE = `${APP}BlockedPeopleKeeper.kt`;
const PAGE = `${APP}KeptBlockedPeople.kt`;
const YOU = `${APP}KeptSignIn.kt`;
const WINDMILL = `${APP}Windmill.kt`;
const LIST = 'shell/src/main/kotlin/works/windmill/shell/BlockedPeoplePage.kt';
const BLOCKED = '../../packages/device/crates/roadmap/src/blocked_people.rs';
const REPORT = '../../packages/device/crates/roadmap/src/roadmap_report.rs';

const gradle = (task, tests) => `timeout 900 ./within-limits.sh ./gradlew ${task} --rerun ${tests} 2>&1`;
const inRoom = gradle(':roadmap:testDebugUnitTest', '--tests "*.cover.*"');
const inApp = gradle(':app:testProbeUnitTest', '--tests "*SharedRoadmapsKeeperTest" --tests "*BlockedPeopleTest" --tests "*LinksTest"');
const inLibrary = 'cd ../../packages/device && timeout 900 cargo test --locked -p device_roadmap --lib 2>&1';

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

if (process.argv[2] !== 'places') for (const run of [inRoom, inApp, inLibrary]) told(run, 'as it is');

plant(inLibrary, 'a door that is not there yet has blocked somebody', [BLOCKED, 'Some(204) => BlockEnd::Done,', 'Some(204 | 404) => BlockEnd::Done,']);
plant(inLibrary, 'any refusal of a kind means that there is no room', [BLOCKED, 'answer.is_refused(409, "block-limit")', 'answer.status() == Some(409)']);
plant(inLibrary, 'a block is asked after by the call that ends it', [BLOCKED, 'ServiceCall::new(CallMethod::Get, &self.path())', 'ServiceCall::new(CallMethod::Delete, &self.path())']);
plant(inLibrary, 'a block stands wherever the service says nothing', [BLOCKED, 'answer.done(200)?.get("blocked")?.as_bool()', 'Some(answer.done(200)?.get("blocked").and_then(Json::as_bool).unwrap_or(true))']);
plant(inLibrary, 'one whose roadmap is not public is read as no person', [BLOCKED, 'title: said.get("title").and_then(Json::as_str).map(str::to_owned),', 'title: Some(said.get("title")?.as_str()?.to_owned()),']);
plant(inLibrary, 'one row that is not understood is left out', [BLOCKED, 'said.iter().map(BlockedPerson::parse).collect::<Option<Vec<_>>>()?', 'said.iter().filter_map(BlockedPerson::parse).collect()']);
plant(inLibrary, 'a report counts letters and not what a field counts', [REPORT, 'words.encode_utf16().count()', 'words.chars().count()']);
plant(inLibrary, 'a report is of an answer', [REPORT, '.str("context", "roadmap-report")', '.str("context", "coach-answer")']);
plant(inRoom, 'somebody is blocked without a question', [OBJECTIONS, 'seat.isSignedIn -> isAsked = true', 'seat.isSignedIn -> room.work.block(Block(roadmap, isBlocked = true))']);
plant(inRoom, 'the page stays after a block', [OBJECTIONS, '                    onLeave()\n', '']);
plant(inRoom, 'nobody is told that somebody is blocked', [OBJECTIONS, '                    Toast.makeText(context, isBlocked, Toast.LENGTH_LONG).show()\n', '']);
plant(inRoom, 'an unblocking leaves the page too', [OBJECTIONS, 'stands = asked.isBlocked\n                if (asked.isBlocked) {', 'stands = asked.isBlocked\n                if (true) {']);
plant(inRoom, 'the question is closed before the service has answered', [OBJECTIONS, 'onNo = { if (!blocking.isUnderWay) blocking.onNo() }', 'onNo = blocking.onNo']);
plant(inRoom, 'whoever is signed out is told that they blocked somebody', [LINKED, 'Opening.Gone -> if (seat.isSignedIn) Closed(roadmap, room, onBlocked) else CannotOpen(signIn)', 'Opening.Gone -> Closed(roadmap, room, onBlocked)'], [OBJECTIONS, 'stands = stands && seat.isSignedIn,', 'stands = stands,']);
plant(inRoom, 'one that may be their own can be reported', [LINKED, '.takeIf { room.roadmaps.awaits == null }', '']);
plant(inRoom, 'an unblocking that failed is told of as a block', [OBJECTIONS, 'tell(if (asked.isBlocked) notBlocked else notUnblocked)', 'tell(notBlocked)']);
plant(inRoom, 'a report that did not come through closes its question', [OBJECTIONS, 'if (outcome.trouble == null) onClose()', 'onClose()']);
plant(inApp, 'an unblocking blocks', [KEEPER, 'if (block.isBlocked) blockCall(block.roadmap) else unblockCall(block.roadmap)', 'if (block.isBlocked) blockCall(block.roadmap) else blockCall(block.roadmap)']);
plant(inApp, 'a report says whose it is', [KEEPER, 'doors.report(it, session = null)', 'doors.report(it, account()?.let { whose -> (vault.holding(whose) as? Holding.Kept)?.credential })']);
plant(inApp, 'whoever was not unblocked leaves the list', [PEOPLE, 'if (end == BlockEnd.Done) heard = heard?.without(roadmap)', 'heard = heard?.without(roadmap)']);
plant(inApp, 'the count stays as somebody goes', [PEOPLE, 'BlockedRoadmaps(left, count - (roadmaps.size - left.size).toULong())', 'BlockedRoadmaps(left, count)']);
plant(inApp, 'the same person stands there twice', [PEOPLE, 'said.roadmaps.filterNot { it.id in here }', 'said.roadmaps']);
plant(inApp, 'what was heard goes where nobody answers', [PEOPLE, 'if (said != null) heard = said', 'heard = said']);
plant(inApp, 'an answer for whoever has left is shown', [PEOPLE, '        if (person.account != account) return@withLock\n\n        isUnread', '\n        account = person.account\n        isUnread']);
plant(inApp, 'the next ones are never asked for', [LIST, 'people.size < blocked.count && lastInSight', 'people.size > blocked.count && lastInSight']);
plant(inApp, 'You leads to nobody', [YOU, '.takeIf { blockedCount > 0 }', '']);
plant(inApp, 'whoever could not be unblocked is not told why', [PAGE, 'if (trouble != null) scope.launch { snacks.showSnackbar(trouble) }', '']);
plant(inApp, 'a page that another app opened leads into this one', [WINDMILL, 'if (page.isFromOtherApp) wayToOtherApp(onGone = close) else close', 'close']);
plant(inApp, 'whoever is back before Android has stopped the app still sees the link', [WINDMILL, '    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { endLeaving() }\n', '']);
plant(inApp, 'a page that nobody sees any more stands until somebody is back', [WINDMILL, '    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { endLeaving() }\n', '']);
plant(inApp, 'the next Home closes the link that was opened again', [WINDMILL, '            isLeaving = false\n            onGone()', '            onGone()']);
