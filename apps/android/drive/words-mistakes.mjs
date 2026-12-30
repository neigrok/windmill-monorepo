// A trial: each mistake planted in keeping words whose roadmap goes elsewhere, and the tests that turn red for it.
import { spawnSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';

const ROOM = 'roadmap/src/main/kotlin/works/windmill/roadmap/';
const RULES = `${ROOM}RoadmapRoom.kt`;
const PAGES = `${ROOM}RoadmapPages.kt`;
const GUIDE = `${ROOM}guides/GuidePage.kt`;
const SHOWN = `${ROOM}guides/ShownGuide.kt`;
const EDIT = `${ROOM}kept/StepEdit.kt`;
const BOARD = `${ROOM}board/BoardReading.kt`;
const KEEPER = 'app/src/main/kotlin/works/windmill/app/RoadmapKeeper.kt';
const STORED = 'app/src/main/kotlin/works/windmill/app/StoredRoadmap.kt';
const COPY = 'design/src/main/kotlin/works/windmill/design/over/Copy.kt';
const CRATES = '../../packages/device/crates';
const READING = `${CRATES}/roadmap/src/reading.rs`;
const KEEPING = `${CRATES}/roadmap/src/acts/keep_draft.rs`;
const DRAFT = `${CRATES}/roadmap/src/step/draft.rs`;
const FORM = `${CRATES}/roadmap/src/step/new_step.rs`;
const ASIDE = `${CRATES}/roadmap/src/set_aside/changes.rs`;
const DEVICE = `${CRATES}/app/src/roadmap_step.rs`;

const gradle = (task, tests) => `timeout 900 ./within-limits.sh ./gradlew ${task} --rerun ${tests} 2>&1`;
const inRoom = gradle(':roadmap:testDebugUnitTest', '--tests "*RoadmapRoomTest" --tests "*RoadmapDetailsTest" --tests "*FolderGuideTest" --tests "*StepScreenTest" --tests "*RoadmapsInsideTest"');
const inApp = gradle(':app:testProbeUnitTest', '--tests "*RoadmapKeeperTest" --tests "*StepKeeperTest" --tests "*RoadmapsInsideKeeperTest"');
const inGallery = gradle(':gallery:testDebugUnitTest', '--tests "*CopyTest"');
const inLibrary = 'cd ../../packages/device && timeout 900 cargo test --locked -p device_roadmap --lib 2>&1';
const onTwoPhones = 'cd ../../packages/device && timeout 900 cargo test --locked -p device_testing --test syncing set_aside 2>&1';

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

if (process.argv[2] !== 'places') for (const run of [inRoom, inApp, inGallery, inLibrary, onTwoPhones]) told(run, 'as it is');

plant(inRoom, 'the form goes with its roadmap', [RULES, 'if (form != null && last != null) roadmap.work.setAside(form.step, last)', 'Unit']);
plant(inRoom, 'the roadmap is not known any more once it is gone', [BOARD, 'if (opened is Opening.Read) last = opened.roadmap', 'last = (opened as? Opening.Read)?.roadmap']);
plant(inRoom, 'what is open closes with a roadmap beneath it', [PAGES, 'return copy(beneath = if (under.shown == roadmap) under.beneath else under.without(roadmap))', 'return under.without(roadmap)']);
plant(inRoom, 'one beneath that is gone is still gone back to', [PAGES, 'if (under.shown == roadmap) under.beneath else under.without(roadmap)', 'under.without(roadmap)']);
plant(inRoom, 'the one beneath goes with the roadmap that is seen', [PAGES, 'return left().copy(list = list', 'return visiting(null, null).copy(list = list']);
plant(inRoom, 'the words over the guide go with the roadmap', [PAGES, 'about?.guide?.takeIf(Typed::isChange) ?: lostGuide', 'lostGuide']);
plant(inRoom, 'a guide that nobody changed stays', [PAGES, 'about?.guide?.takeIf(Typed::isChange) ?: lostGuide', 'about?.guide ?: lostGuide']);
plant(inRoom, 'what is typed after the roadmap went is not kept', [GUIDE, 'collect { written.write(it) }', 'collect { guide.write(it) }']);
plant(inRoom, 'the page still offers to save', [SHOWN, 'override val goneSays get() = R.string.roadmap_gone_copy_words', 'override val goneSays get() = null']);
plant(inRoom, 'the page says that a folder went', [SHOWN, 'override val goneSays get() = R.string.roadmap_gone_copy_words', 'override val goneSays get() = R.string.folder_gone_copy_words']);
plant(inRoom, 'words that were let go stay', [PAGES, 'open = open.copy(lostGuide = null)', 'open = open.copy(lostGuide = open.lostGuide)']);
plant(inRoom, 'a page knows no roadmap to keep its words for', [EDIT, '        shown = roadmap\n', '']);
plant(inApp, 'what was set aside is not in the list yet', [KEEPER, '        if (moment?.holds(roadmap.id) != true) readList()\n', '']);
plant(inApp, 'the list is read at every rest of the fingers', [KEEPER, 'if (moment?.holds(roadmap.id) != true) readList()', 'readList()']);
plant(inApp, 'words that were not written count as kept', [KEEPER, '        val end = keep()\n', '        val end = keep().let { if (it is RoadmapEnd.NotWritten) RoadmapEnd.Done(Unit) else it }\n']);
plant(inApp, 'the description of a form is lost on the way', [STORED, 'TypedStep(storedStep(step), wellFormed(step.title), wellFormed(step.description))', 'TypedStep(storedStep(step), wellFormed(step.title), "")']);
plant(inGallery, 'below Android 13 nobody says that it is copied', [COPY, 'Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU', 'Build.VERSION.SDK_INT >= Build.VERSION_CODES.S']);
plant(inGallery, 'the app and Android both say it', [COPY, 'Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU', 'Build.VERSION.SDK_INT > Build.VERSION_CODES.TIRAMISU']);
plant(inGallery, 'a copy that was refused is said to be one', [COPY, '                    return@launch\n                }', '                }']);
plant(inGallery, 'two taps say it twice', [COPY, '                said.currentSnackbarData?.takeIf { it.visuals.message == copied }?.dismiss()\n', '']);
plant(inLibrary, 'late words come after any delete', [KEEPING, 'if reading.has_deleted(self.tree, &self.step)? {', 'if false {']);
plant(inLibrary, 'late words come of a step that was deleted here', [READING, 'if self.is_deleted_here(RoadmapScope::Tree(tree), step)? {', 'if self.is_deleted_here(RoadmapScope::Tree(tree), step)? && false {']);
plant(inLibrary, 'late words come of a roadmap that was deleted here', [READING, 'self.is_deleted_here(RoadmapScope::Account, RoadmapReading::tree_name(tree))', 'self.is_deleted_here(RoadmapScope::Account, RoadmapReading::tree_name(tree)).map(|_| false)']);
plant(inLibrary, 'a draft forgets that its step is new', [DRAFT, 'row.bool("isNew", true)', 'row']);
plant(inLibrary, 'blanks are words', [FORM, 'let is_blank = text.trim().is_empty();', 'let is_blank = text.is_empty();']);
plant(inLibrary, 'the links of a form are lost', [FORM, '.with_waiting(links.collect())', '.with_waiting(links.take(0).collect())']);
plant(onTwoPhones, 'late words of what went elsewhere are not kept', [READING, 'Ok(is_gone && received.is_none_or(|row| row.record().is_alive()))', 'Ok(is_gone && received.is_none_or(|_| true))']);
plant(onTwoPhones, 'a new step is told of as an edited one', [ASIDE, 'if lost.draft().is_new()', 'if lost.draft().is_new() && false']);
plant(onTwoPhones, 'a form is kept for whoever is here now', [DEVICE, 'CallName::new("roadmap.keep_new_step"),\n            self.roadmap_plan(open),', 'CallName::new("roadmap.keep_new_step"),\n            self.roadmap_plan(&self.roadmaps().0.unwrap().into_parts().0),']);
plant(onTwoPhones, 'a page keeps its words for whoever is here now', [DEVICE, 'CallName::new("roadmap.keep_draft"),\n            self.roadmap_plan(open),', 'CallName::new("roadmap.keep_draft"),\n            self.roadmap_plan(&self.roadmaps().0.unwrap().into_parts().0),']);
