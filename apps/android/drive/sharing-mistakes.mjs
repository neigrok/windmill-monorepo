// A trial: each mistake planted in sharing, and the tests that turn red for it.
import { spawnSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';

const ROOM = 'roadmap/src/main/kotlin/works/windmill/roadmap/';
const SHEET = `${ROOM}sharing/ShareSheet.kt`;
const BOARD = `${ROOM}board/BoardPage.kt`;
const APP = 'app/src/main/kotlin/works/windmill/app/';
const KEEPER = `${APP}RoadmapKeeper.kt`;
const SEAT = `${APP}WindmillApplication.kt`;
const SIGN_IN = `${APP}account/SignInKeeper.kt`;
const KEPT = `${APP}KeptSignIn.kt`;
const CRATES = '../../packages/device/crates';
const SHARING = `${CRATES}/roadmap/src/sharing.rs`;
const SETTING = `${CRATES}/roadmap/src/acts/set_visibility.rs`;
const OPEN = `${CRATES}/roadmap/src/open.rs`;
const BINDING = `${CRATES}/android/src/roadmap_sharing.rs`;

const gradle = (task, tests) => `timeout 900 ./within-limits.sh ./gradlew ${task} --rerun ${tests} 2>&1`;
const inRoom = gradle(':roadmap:testDebugUnitTest', '--tests "*RoadmapDetailsTest" --tests "*StepScreenTest" --tests "*ShareSheetTest" --tests "*LargestTextTest"');
const inApp = gradle(':app:testProbeUnitTest', '--tests "*RoadmapKeeperTest" --tests "*StepKeeperTest" --tests "*WindmillApplicationTest" --tests "*SignInKeeperTest"');
const inLibrary = 'cd ../../packages/device && timeout 900 cargo test --locked -p device_roadmap --lib 2>&1';
const inDevice = 'cd ../../packages/device && timeout 900 cargo test --locked -p device_app -p device_android --lib 2>&1';
const onTwoPhones = 'cd ../../packages/device && timeout 900 cargo test --locked -p device_testing --test syncing -- sharing 2>&1';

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

if (process.argv[2] !== 'places') for (const run of [inRoom, inApp, inLibrary, inDevice, onTwoPhones]) told(run, 'as it is');

plant(inLibrary, 'it is said of the roadmap itself, where one above it holds it', [SHARING, 'let meta = account.roadmap(root)?.meta();', 'let meta = account.roadmap(tree)?.meta();']);
plant(inLibrary, 'nobody says that the account has not heard of it', [SHARING, 'is_heard: chosen == heard', 'is_heard: chosen == heard || chosen == Visibility::Public']);
plant(inLibrary, 'one alone is said to hold others', [SHARING, 'account.branch(root).len() > 1', 'account.branch(root).len() > 0']);
plant(inLibrary, 'one that a step owns is shared alone', [SETTING, 'if held.parent().is_some() {', 'if held.parent().is_some() && false {']);
plant(inLibrary, 'one that is private has a link', [OPEN, 'self.sharing().filter(|sharing| sharing.is_public())?;', 'self.sharing()?;']);
plant(inDevice, 'a step’s link leads to its roadmap', [BINDING, 'self.held().shown().link(Some(&step), &AppOrigin', 'self.held().shown().link(Some(&step).filter(|_| false), &AppOrigin']);
plant(inDevice, 'one that a step owns has a switch', [BINDING, '.filter(|sharing| sharing.is_at_top())?;', '?;']);
plant(inDevice, 'the switch says the other thing', [BINDING, 'true => Visibility::Public,\n                false => Visibility::Private,', 'true => Visibility::Private,\n                false => Visibility::Public,']);
plant(inRoom, 'the switch asks for what is there already', [SHEET, 'onTurn(!isPublic)', 'onTurn(isPublic)']);
plant(inRoom, 'the switch turns without a connection', [SHEET, 'mayTurn = seat.isSignedIn && !seat.isOffline', 'mayTurn = seat.isSignedIn']);
plant(inRoom, 'the switch turns signed out', [SHEET, 'mayTurn = seat.isSignedIn && !seat.isOffline', 'mayTurn = !seat.isOffline']);
plant(inRoom, 'a link that does not open yet is said to open', [SHEET, '!isHeard && isPublic -> when {', '!isHeard && isPublic && false -> when {']);
plant(inRoom, 'one that still opens is said to be closed', [SHEET, '!isHeard -> if (seat.isOffline)', '!isHeard && isPublic -> if (seat.isOffline)']);
plant(inRoom, 'the sheet lies over the sign-in', [SHEET, 'isOpen = shared != null && !seat.isCovered', 'isOpen = shared != null']);
plant(inRoom, 'the sheet stays over what was copied', [SHEET, '                        work.endSharing()\n                        onCopy(link)', '                        onCopy(link)']);
plant(inRoom, 'another app is handed the name alone', [SHEET, 'putExtra(Intent.EXTRA_TEXT, link)', 'putExtra(Intent.EXTRA_TEXT, title)']);
plant(inRoom, 'the finished Board offers it for one that a step owns', [BOARD, '{ room.work.beginSharing(id) }.takeIf { opened.sharing != null }', '{ room.work.beginSharing(id) }']);
plant(inApp, 'a share whose end is not known is taken for done', [KEEPER, '(roadmap.sharing?.link != null) == change.isPublic', 'true']);
plant(inApp, 'whoever comes out elsewhere finds the sheet', [SIGN_IN, 'if (page != offeredOn && !page.isOfSignIn) onStrayed()', 'if (false) onStrayed()']);
plant(inApp, 'the way to the address counts as gone elsewhere', [SIGN_IN, 'if (page != offeredOn && !page.isOfSignIn) onStrayed()', 'if (page != offeredOn) onStrayed()']);
plant(inApp, 'a question about what is on the phone lies under the sheet', [KEPT, 'asks || update.stands || account.isJoining || standing?.isOfSignIn == true', 'isOffering || standing?.isOfSignIn == true']);
plant(inApp, 'the sheet lies over the page of the address', [KEPT, 'asks || update.stands || account.isJoining || standing?.isOfSignIn == true', 'asks || update.stands || account.isJoining']);
plant(inApp, 'whoever is paused counts as signed in', [SEAT, 'isSignedIn = person?.isPaused == false,', 'isSignedIn = person != null,']);
plant(inApp, 'whoever is paused is offered a first sign-in', [SEAT, 'if (person == null) SignInOffer.ShareRoadmap else SignInOffer.Again', 'SignInOffer.ShareRoadmap']);
plant(onTwoPhones, 'the account is never heard to hold it', [SHARING, 'meta.map_or(Visibility::Private, Meta::reach)', 'Visibility::Private']);
