// A trial: each mistake planted in what follows somebody else's roadmap and copies it, and the tests that turn red for it.
import { spawnSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';

const ROOM = 'roadmap/src/main/kotlin/works/windmill/roadmap/';
const PASTED = `${ROOM}sharing/PastedLink.kt`;
const ATTACH = `${ROOM}steps/AttachRoadmap.kt`;
const WORK = `${ROOM}kept/RoadmapWork.kt`;
const APP = 'app/src/main/kotlin/works/windmill/app/';
const KEEPER = `${APP}SharedRoadmapsKeeper.kt`;
const SEAT = `${APP}WindmillApplication.kt`;
const DRIVER = `${APP}syncing/Driver.kt`;
const CALLS = `${APP}ServiceCalls.kt`;
const CRATES = '../../packages/device/crates';
const SYNC = `${CRATES}/kit/src/syncing/store_sync.rs`;
const ANSWER = `${CRATES}/kit/src/service_call.rs`;
const SHARED = `${CRATES}/roadmap/src/shared_roadmap.rs`;
const READING = `${CRATES}/roadmap/src/reading.rs`;
const BINDING = `${CRATES}/android/src/roadmap_shared.rs`;
const ADDRESSES = '../../packages/products/crates/roadmap/src/addresses.rs';
const STORE = `${CRATES}/kit/src/store.rs`;
const DUE = '../../packages/sync/crates/replica/src/queries/due.rs';

const gradle = (task, tests) => `timeout 900 ./within-limits.sh ./gradlew ${task} --rerun ${tests} 2>&1`;
const inRoom = gradle(':roadmap:testDebugUnitTest', '--tests "*PastedLinkTest" --tests "*LargestTextTest"');
const inApp = gradle(':app:testProbeUnitTest', '--tests "*SharedRoadmapsKeeperTest" --tests "*RoadmapKeeperTest" --tests "*DriverTest" --tests "*WindmillApplicationTest"');
const inCore = gradle(':core:testProbeUnitTest', '--tests "*DeviceTest"');
const inLibrary = 'cd ../../packages/device && timeout 900 cargo test --locked -p device_kit -p device_roadmap -p device_android --lib 2>&1';
const inProduct = 'cd ../../packages/products && timeout 900 cargo test --locked -p product_roadmap 2>&1';
const inSync = 'cd ../../packages/sync && timeout 1500 cargo test --locked -p sync_conformance 2>&1';
const onTwoPhones = 'cd ../../packages/device && timeout 1500 cargo test --locked -p device_testing --test syncing -- following waiting arriving kills signing 2>&1';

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

if (process.argv[2] !== 'places') for (const run of [inRoom, inApp, inCore, inLibrary, inProduct, inSync, onTwoPhones]) told(run, 'as it is');

plant(inCore, 'a phone over new stores asks for one more turn', [SYNC, '        Ok(has_dropped)\n', '        Ok(true)\n']);
plant(onTwoPhones, 'what a killed process left open is never dropped', [SYNC, '        let reconciled = engine.decide(AskedRequest::Reconcile)?;\n        let dropped = Stepped::default().with_turn(reconciled.decided());\n', '        let dropped = Stepped::default();\n']);
plant(onTwoPhones, 'whoever is signed out hears of nothing', [SYNC, 'due.asks_for().or(reads_for)', 'due.asks_for().or(reads_for.filter(|_| false))']);
plant(onTwoPhones, 'a phone where nobody is signed in asks without a reason', [SYNC, 'due.reads_for().filter(|_| !self.followed.is_empty())', 'due.reads_for()']);
plant(onTwoPhones, 'an engine of a new opening is told of nothing that is followed', [SYNC, '        for scope in &self.followed {\n', '        for scope in self.followed.iter().take(0) {\n']);
plant(onTwoPhones, 'whoever signs in follows nothing any more', [SYNC, '    pub fn change_account(&mut self) {\n', '    pub fn change_account(&mut self) {\n        self.followed.clear();\n']);
plant(onTwoPhones, 'what is let go of stays in the store', [SYNC, '        engine.decide(AskedRequest::Unsubscribe(scope.clone()))?;\n', '']);
plant(onTwoPhones, 'a build that the server refused still asks signed out', [DUE, 'is_served && !meta.is_paused() && meta.binding().account().is_none()', '!meta.is_paused() && meta.binding().account().is_none()']);
plant(onTwoPhones, 'whoever is signed out is not told that the build is refused', [DUE, 'asking.is_none() && reading.is_none()', 'asking.is_none() && reading.is_none()).filter(|meta| meta.binding().account().is_some()']);
plant(onTwoPhones, 'whoever is signed out needs a newer app though they look at nothing', [SYNC, 'Silence::ReaderRefused => !self.followed.is_empty(),', 'Silence::ReaderRefused => true,']);
plant(inSync, 'a pause of nobody\'s asks for a newer app', [DUE, '(None, true) => None,', '(None, true) => Some(Silence::ReaderRefused),']);
plant(inSync, 'a pause of nobody\'s asks to sign in', [DUE, '(None, true) => None,', '(None, true) => Some(Silence::CredentialFails),']);
plant(onTwoPhones, 'what is owed to nobody counts as held back', [STORE, 'Some(Silence::ReaderRefused) => false,', 'Some(Silence::ReaderRefused) => true,']);
plant(inLibrary, 'one that nobody shows is on its way for ever', [SHARED, 'None if is_pulled => SharedRoadmap::Missing,', 'None if is_pulled && false => SharedRoadmap::Missing,']);
plant(inLibrary, 'one that is not here yet is said to be missing', [SHARED, 'None if is_pulled => SharedRoadmap::Missing,', 'None if is_pulled || true => SharedRoadmap::Missing,']);
plant(inLibrary, 'a name that is refused is sent again', [SHARED, 'Some(400..=499) => ForkEnd::Refused,', 'Some(400..=499) => ForkEnd::Unknown,']);
plant(inLibrary, 'one that has to wait is taken for refused', [SHARED, 'Some(408 | 429) => ForkEnd::Unknown,', 'Some(408) => ForkEnd::Unknown,']);
plant(inLibrary, 'the call goes by no name of its own', [SHARED, '.str("id", &copy).str("requestId", &copy)', '.str("requestId", &copy)']);
plant(inProduct, 'an address without encryption opens too', [ADDRESSES, 'text.strip_prefix(origin.text())?', 'text.strip_prefix(origin.text()).or_else(|| text.strip_prefix("http://app.example"))?']);
plant(inProduct, 'a site whose name begins like ours counts as ours', [ADDRESSES, 'if !path.is_empty() && !path.starts_with(\'/\') {', 'if false {']);
plant(inProduct, 'a step that no roadmap could hold closes its roadmap', [ADDRESSES, '            step: RoadmapAddress::parsed_step(query),\n', '            step: Some(RoadmapAddress::parsed_step(query)?),\n']);
plant(inApp, 'a look that ends keeps following', [KEEPER, 'withContext(NonCancellable) { tell { it.letGoOfRoadmap(roadmap) } }', 'if (roadmap.isEmpty()) tell { it.letGoOfRoadmap(roadmap) }']);
plant(inApp, 'the store tells nobody of a change', [SEAT, '                sharedRoadmaps.readAgain()\n', '']);
plant(inApp, 'whoever is signed out asks as nobody at all', [DRIVER, 'Speaker.Nobody -> null', 'Speaker.Nobody -> return null']);
plant(inApp, 'whoever has no session copies all the same', [KEEPER, 'Holding.Nothing, null -> return ForkEnd.SignedOut', 'Holding.Nothing, null -> null']);
plant(inApp, 'a session that cannot be read now counts as none', [KEEPER, 'Holding.Unknown -> return ForkEnd.Unknown', 'Holding.Unknown -> return ForkEnd.SignedOut']);
plant(inApp, 'what is wrong with an answer is told to nobody', [CALLS, 'failure?.let { tell(', 'failure?.takeIf { false }?.let { tell(']);
plant(inRoom, 'after a refusal the same name is asked for again', [PASTED, 'link.copyId.takeUnless { fork?.end == ForkEnd.Refused }', 'link.copyId']);
plant(inRoom, 'after no answer a new name is asked for', [PASTED, 'link.copyId.takeUnless { fork?.end == ForkEnd.Refused }', 'link.copyId.takeIf { fork?.end == ForkEnd.Refused }']);
plant(inRoom, 'without the network it is asked for all the same', [PASTED, '        if (seat.isOffline) {\n            wasAskedOffline = true\n            return\n        }\n', '']);
plant(inRoom, 'a session that has ended says nothing', [PASTED, '                work.leaveFork()\n                seat.onSignIn(SharingWish.Fork)\n', '                work.leaveFork()\n']);
plant(inRoom, 'what is said of a link stays out of sight', [PASTED, 'if (trouble != null || isSyncing) place.bringIntoView()', 'if (trouble != null && isSyncing) place.bringIntoView()']);
plant(inRoom, 'a private roadmap is said to need a connection', [PASTED, 'null -> if (seen == SharedRoadmap.Missing) stringResource(R.string.no_roadmap_at_address) else null', 'null -> if (seen == SharedRoadmap.Missing) stringResource(R.string.needs_a_connection) else null']);
plant(inRoom, 'a copy that does not come is waited for without end', [ATTACH, '            delay(LONGEST_ARRIVAL)\n            link = null\n', '            delay(LONGEST_ARRIVAL)\n']);
plant(inRoom, 'the row stays once the copy is here', [ATTACH, 'if (coming != null && offered?.roadmaps?.row(coming) != null) link = null', 'if (coming != null && offered?.roadmaps?.row(coming) != null) link = link']);
plant(inRoom, 'a link that leads back is chosen', [ATTACH, 'if (pasted.leadsBack == null) return@launch choose(pasted.roadmap)', 'return@launch choose(pasted.roadmap)']);
plant(inRoom, 'a link is lost with the process', [ATTACH, 'rememberSaveable(stateSaver = PastedLink.Saver) { mutableStateOf(null) }', 'androidx.compose.runtime.remember { mutableStateOf<PastedLink?>(null) }']);
plant(inRoom, 'an end that comes late counts for the next copy', [WORK, 'if (fork == asked) fork = asked.copy(end = end)', 'fork = asked.copy(end = end)']);
