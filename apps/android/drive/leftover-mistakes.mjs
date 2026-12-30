// A trial: the mistakes that earlier trials let live or could not build, planted once more, and the tests that turn red for each.
import { spawnSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';

const ROOM = 'roadmap/src/main/kotlin/works/windmill/roadmap/';
const SHOWN = `${ROOM}guides/ShownGuide.kt`;
const PAGES = `${ROOM}RoadmapPages.kt`;
const STORE = `${ROOM}kept/RoadmapStore.kt`;
const STORED = 'app/src/main/kotlin/works/windmill/app/StoredRoadmap.kt';
const CRATES = '../../packages/device/crates';
const READING = `${CRATES}/roadmap/src/reading.rs`;
const DELETING = `${CRATES}/roadmap/src/acts/delete_folder.rs`;
const FILING = `${CRATES}/roadmap/src/acts/file_roadmap.rs`;
const BINDING = `${CRATES}/android/src/roadmap_folders.rs`;
const DEVICE = `${CRATES}/app/src/roadmap.rs`;

const gradle = (task, tests) => `timeout 900 ./within-limits.sh ./gradlew ${task} --rerun ${tests} 2>&1`;
const inRoom = gradle(':roadmap:testDebugUnitTest', '--tests "*MoveSheetTest" --tests "*RoadmapWorkTest" --tests "*RoadmapDetailsTest" --tests "*RoadmapRoomTest"');
const inApp = gradle(':app:testProbeUnitTest', '--tests "*RoadmapKeeperTest"');
const inLibrary = 'cd ../../packages/device && timeout 900 cargo test --locked -p device_roadmap -p device_android --lib 2>&1';
const onTwoPhones = 'cd ../../packages/device && timeout 1500 cargo test --locked -p device_testing --test syncing -- roadmap_folders set_aside 2>&1';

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

if (process.argv[2] !== 'places') for (const run of [inRoom, inApp, inLibrary, onTwoPhones]) told(run, 'as it is');

plant(inRoom, 'the sheet comes back with a roadmap that was gone', [PAGES, 'moving?.takeIf { roadmaps.listing(it) != null }', 'moving']);
plant(inRoom, 'the words of steps in it are held on to', [STORE, 'override fun touches(roadmap: String) = roadmap in roadmaps', 'override fun touches(roadmap: String) = false']);
plant(inRoom, 'a roadmap\u2019s guide says that of a folder', [SHOWN, '    override val above get() = about.above\n    override val readers get() = null', '    override val above get() = about.above\n    override val readers get() = R.string.folder_guide_readers']);
plant(inLibrary, 'the steps that open one of several are counted for the first alone', [READING, 'Openers::new(&account, &own, &self.trees)', 'Openers::new(&account, &own, &self.trees[..1])']);
plant(inLibrary, 'a deleted roadmap can be moved', [FILING, 'tree.id() == self.tree && tree.present()', 'tree.id() == self.tree'], [FILING, 'records::{Life, Tree}', 'records::Tree']);
plant(inLibrary, 'the binding does not settle them', [BINDING, 'Some(self.0.settle_folders(roadmaps.held()))', 'Some(self.0.settle_folders(roadmaps.held())).filter(|_| false)']);
plant(onTwoPhones, 'one that was moved away meanwhile goes too', [DELETING, 'roots.filter(is_in_it).map', 'roots.map']);
plant(onTwoPhones, 'one asking is thought enough, and the younger twin is emptied and stays', [DEVICE, 'End::Done(true) => {\n                let ended = settle();', 'End::Done(true) if false => {\n                let ended = settle();'], [DEVICE, 'End::Done(false) | End::Refused(_) | End::NotWritten | End::NotKnown => filed,', 'End::Done(_) | End::Refused(_) | End::NotWritten | End::NotKnown => filed,']);
plant(inApp, 'what the binding tells of them does not reach the keeper', [STORED, 'lane.ask { held.hasTwinsToSettle() }', 'false']);
plant(inRoom, 'one beneath that is gone is still gone back to', [PAGES, 'if (under.shown == roadmap) under.beneath else under.without(roadmap)', 'under.without(roadmap)']);
plant(inRoom, 'the one beneath goes with the roadmap that is seen', [PAGES, 'return left().copy(list = list', 'return visiting(null, null).copy(list = list']);
plant(onTwoPhones, 'late words of what went elsewhere are not kept', [READING, 'view.record(&name).is_some_and(|record| !record.is_alive())', 'view.record(&name).is_none_or(|record| !record.is_alive())']);

// One test of the app was red once where nothing was planted. It runs ten times more, and says why where it is red.
function repeated(run, times) {
  for (let at = 1; at <= times; at += 1) {
    const ran = spawnSync('bash', ['-c', `ulimit -v 40000000; ${run}`], { encoding: 'utf8', maxBuffer: 1 << 26 });
    const why = [...ran.stdout.matchAll(/^(\S+) > (.+) FAILED\n((?: {4}.*\n){0,6})/gm)].map((found) => `${found[2]}\n${found[3]}`);
    console.log(`== the application, run ${at}: ${ran.status === 0 ? 'green' : `red ${ran.status}`}\n${why.join('\n')}`.trimEnd());
  }
}

if (process.argv[2] !== 'places') repeated(gradle(':app:testProbeUnitTest', '--tests "*WindmillApplicationTest"'), 10);
