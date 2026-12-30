// A trial: each mistake planted in the page that a shared roadmap's link opens, and the tests that turn red for it.
import { spawnSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';

const ROOM = 'roadmap/src/main/kotlin/works/windmill/roadmap/';
const LINKED = `${ROOM}cover/LinkedRoadmap.kt`;
const FORKING = `${ROOM}sharing/Forking.kt`;
const APP = 'app/src/main/kotlin/works/windmill/app/';
const KEEPER = `${APP}SharedRoadmapsKeeper.kt`;
const SHELL = `${APP}Windmill.kt`;
const PAGES = `${APP}Pages.kt`;
const ACTIVITY = `${APP}MainActivity.kt`;
const WAY = `${APP}outside/Way.kt`;
const MANIFEST = 'app/src/main/AndroidManifest.xml';
const CRATES = '../../packages/device/crates';
const PROGRESS = `${CRATES}/roadmap/src/owners_progress.rs`;
const OPEN = `${CRATES}/roadmap/src/open.rs`;

const gradle = (task, tests) => `timeout 900 ./within-limits.sh ./gradlew ${task} --rerun ${tests} 2>&1`;
const inRoom = gradle(':roadmap:testDebugUnitTest', '--tests "*LinkedRoadmapTest" --tests "*PastedLinkTest" --tests "*LargestTextTest"');
const inApp = gradle(':app:testProbeUnitTest', '--tests "*LinksTest" --tests "*SharedRoadmapsKeeperTest" --tests "*WindmillApplicationTest"');
const inLibrary = 'cd ../../packages/device && timeout 900 cargo test --locked -p device_roadmap --lib 2>&1';
const onTwoPhones = 'cd ../../packages/device && timeout 1500 cargo test --locked -p device_testing --test syncing -- following 2>&1';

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

plant(inApp, 'the app opens every page of the site', [MANIFEST, 'android:pathPrefix="/t/t_"', 'android:pathPrefix="/"']);
plant(inApp, 'the app opens each link that begins like one', [MANIFEST, 'android:pathPrefix="/t/t_"', 'android:pathPrefix="/t"']);
plant(inApp, 'the way back from Apple is taken for a link', [WAY, 'intent.data?.takeIf { it.path != APPLES_WAY_BACK } ?: return null', 'intent.data ?: return null']);
plant(inApp, 'nobody asks who sent a link that finds the app open', [ACTIVITY, 'Way.asked(intent, referrer)?.let', 'Way.asked(intent, null)?.let']);
plant(inApp, 'the link before it answers for who sent this one', [ACTIVITY, '        setIntent(intent)\n', '']);
plant(inApp, 'a link without a sender counts as this app\'s own', [WAY, 'sender?.toString() != OURSELVES', 'sender != null && "$sender" != OURSELVES']);
plant(inApp, 'the page stays for the next time', [SHELL, '    LifecycleEventEffect(Lifecycle.Event.ON_STOP) { endLeaving() }\n    LifecycleEventEffect(Lifecycle.Event.ON_RESUME) { endLeaving() }\n', '']);
plant(inApp, 'a link is followed again by an app made anew', [SHELL, '                onLinkOpen()\n', '']);
plant(inApp, 'what the link lies over is left', [PAGES, '        stack.removeAll { it is Page.OfLink }\n', '        stack.clear()\n']);
plant(inApp, 'how far the owner is is asked for with each change', [KEEPER, 'if (opening is Opening.Read && !isAsked) {', 'if (opening is Opening.Read) {']);
plant(inApp, 'a service that does not say it is asked again with each change', [KEEPER, '                isAsked = true\n                progress = progress(roadmap)\n', '                progress = progress(roadmap)\n                isAsked = progress != null\n']);
plant(inApp, 'what the service says of the owner is not shown', [KEEPER, 'if (progress == null) opening else', 'if (progress != null) opening else']);
plant(inRoom, 'the own one is taken for somebody else\'s', [LINKED, 'val own = kept ?: room.roadmaps.root(link.roadmap)', 'val own = kept']);
plant(inRoom, 'the own one is somebody else\'s for a moment', [LINKED, '    val own = kept ?: room.roadmaps.root(link.roadmap)\n    LaunchedEffect(own) { kept = own }\n', '    val own = kept\n    LaunchedEffect(room.roadmaps) { if (kept == null) kept = room.roadmaps.root(link.roadmap) }\n']);
plant(inRoom, 'the own one is somebody else\'s once it is deleted', [LINKED, '    LaunchedEffect(own) { kept = own }\n', '']);
plant(inRoom, 'an app that is too old is told that it may be private', [LINKED, 'CannotOpen(onSignIn = null, words = R.string.update_to_continue)', 'CannotOpen(signIn)']);
plant(inRoom, 'nobody waits for the own ones', [LINKED, 'if (waits && room.roadmaps.awaits == Awaits.Answers) {', 'if (!waits && room.roadmaps.awaits == Awaits.Answers) {']);
plant(inRoom, 'they are waited for without end', [LINKED, '            waits = false\n', '']);
plant(inRoom, 'a link to a step opens on it again and again', [LINKED, '        isStepFollowed = true\n', '']);
plant(inRoom, 'a link to a step opens the roadmap alone', [LINKED, 'if (roadmap.page(step) != null) pages.visit(step)', 'if (roadmap.page(step) == null) pages.visit(step)']);
plant(inRoom, 'one inside another is offered to copy', [LINKED, 'ReadersStepActs(door.takeUnless { roadmap.isSubtree }, pages)', 'ReadersStepActs(door, pages)']);
plant(inRoom, 'a copy that has come is not opened', [LINKED, '            arrived?.let(onOwn)\n', '']);
plant(inRoom, 'what stood against a copy is not said', [LINKED, '        LaunchedEffect(trouble) { tell(words) }\n', '']);
plant(inRoom, 'whoever is signed in is asked to sign in', [LINKED, '.takeIf { !seat.isSignedIn }', '.takeIf { seat.isSignedIn }']);
plant(inRoom, 'without the network a roadmap is said to be closed', [LINKED, 'Awaits.Answers, Awaits.Network -> OnItsWay(opening.awaits, isOneRoadmap = true)\n            Awaits.SignIn -> CannotOpen(signIn)', 'Awaits.Answers -> OnItsWay(opening.awaits, isOneRoadmap = true)\n            Awaits.Network, Awaits.SignIn -> CannotOpen(signIn)']);
plant(inRoom, 'a session that has ended says nothing', [FORKING, '                work.leaveFork()\n                seat.onSignIn(SharingWish.Fork)\n', '                work.leaveFork()\n']);
plant(inLibrary, 'more done than there is counts too', [PROGRESS, '(done <= total).then(||', '(done <= total || true).then(||']);
plant(inLibrary, 'a word this phone does not know is not told of', [PROGRESS, 'is_whole: marks.len() == said.len() && subtrees.len() == counted.len(),', 'is_whole: true,']);
plant(inLibrary, 'a step planted as done is open to its readers', [PROGRESS, 'step.status() == Some(MarkStatus::Complete)', 'step.status().is_none()']);
plant(inLibrary, 'its readers see it as private', [OPEN, 'roadmap.with_meta(meta.with_visibility(reach))', 'roadmap.with_meta(meta)']);
