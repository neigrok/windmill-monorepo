import glob,os,re,resource,shutil,subprocess,sys
W=os.environ['GITHUB_WORKSPACE']+'/'
GB=1<<30
LAW='packages/sync/crates/replica/src/'
SCOPES=LAW+'followed/scopes.rs'
WHOLE=LAW+'queries/whole.rs'
BASIS=LAW+'queries/basis.rs'
WORK=LAW+'sender/work.rs'
OUTCOME=LAW+'outcome.rs'
RECEIVED=LAW+'views/received_records.rs'
LOG='packages/device/crates/kit/src/turn_log.rs'
KEEPER='apps/android/app/src/main/kotlin/works/windmill/app/RoadmapKeeper.kt'
STORED='apps/android/app/src/main/kotlin/works/windmill/app/StoredRoadmap.kt'
PAGES='apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/'
ROOM=PAGES+'RoadmapRoom.kt'
BOARD=PAGES+'board/BoardPage.kt'
JOURNAL='apps/android/journal/src/main/kotlin/works/windmill/journal/'
law=[('nothing',WHOLE,'has_arrived || is_no_more','has_arrived || is_no_more'),
('a tree that is opened again names nothing',LAW+'decisions/subscribe.rs','.with_arrived(awaited)',''),
('what the steps moved does not name what arrived',WORK,'            .with_arrived(self.followed.arrived())\n',''),
('what the steps moved has no telemetry',WORK,'            .with_telemetry(self.telemetry.clone())\n',''),
('a scope that is learned to be gone names nothing',SCOPES,'Some(known));\n        self.arrived.insert(scope.clone());','Some(known));'),
('a scope that is no longer known to be gone names nothing',SCOPES,'None);\n        self.arrived.insert(scope.clone());','None);'),
('a first pull that ended names nothing',SCOPES,'pub fn arrive(&mut self, scope: &ScopeRef) {\n        self.arrived.insert(scope.clone());','pub fn arrive(&mut self, _scope: &ScopeRef) {'),
('whole does not say whose the replica is',WHOLE,'.with(BasisPart::Binding)',''),
('whole does not say that it waits for the scope',WHOLE,'.with(BasisPart::Arrival(self.scope.clone()))',''),
('whole of a scope that is gone',WHOLE,'has_arrived || is_no_more','has_arrived'),
('whole after half a first pull',WHOLE,'CursorRec::read(cursor, &[], registry)?.booted()','{ CursorRec::read(cursor, &[], registry)?; true }'),
('not whole while nobody is signed in',WHOLE,'ReplicaState::Dormant(_) => return Ok(true)','ReplicaState::Dormant(_) => return Ok(false)'),
('a scope that is replaced leaves whether it is whole',BASIS,'moved.arrived().contains(scope) || replaced(scope)','moved.arrived().contains(scope)'),
('an arrival touches nothing',BASIS,'moved.arrived().contains(scope) || replaced(scope)','replaced(scope)'),
('a sign-in touches nothing',BASIS,'BasisPart::Binding => moved.is_bound()','BasisPart::Binding => false'),
('another replica touches nothing',BASIS,'return !self.parts.is_empty();','return false;'),
('the binding is made from nothing',LAW+'queries/binding.rs','Basis::default().with(BasisPart::Binding)','Basis::default()'),
('what was received is made from nothing',LAW+'queries/received.rs','self.of.basis()','Basis::default()'),
('nothing that was received is pending',RECEIVED,'let pending = source.part().pending(registry, source.scope(), queue);','let _ = (registry, queue); let pending = BTreeSet::new();')]
device=[('nothing',LOG,'const TURNS: usize = 32;','const TURNS: usize = 32;'),
('a reading claims a turn it has not seen','packages/sync/crates/replica_sqlite/src/watch.rs','Self { basis, as_of }','Self { basis, as_of: Revision(as_of.0 + 1) }'),
('a turn that is not in the log moved nothing',LOG,'!is_told_whole || unseen','let _ = is_told_whole;\n        unseen'),
('no turn touches anything',LOG,'any(|moved| watch.basis().is_touched_by(moved))','any(|_| false)'),
('every turn touches everything',LOG,'any(|moved| watch.basis().is_touched_by(moved))','any(|_| true)'),
('the log has no bound',LOG,'if self.turns.len() == Self::TURNS {','if false {'),
('the log is half as long',LOG,'const TURNS: usize = 32;','const TURNS: usize = 16;'),
('the turn that was seen counts as unseen',LOG,'*turn > watch.as_of()','*turn >= watch.as_of()'),
('a turn that came as one asked counts too',LOG,' && *turn <= last',''),
('what a person writes is not logged',LOG,'self.log().add(settled);','let _ = settled;'),
('what a step decides is not logged',LOG,'self.log().add(&settled);',''),
('a store that stopped says that all stands',LOG,'self.engine.is_stopped() || ',''),
('another opening counts on','packages/device/crates/kit/src/watch.rs','!is_of_this_opening || ','let _ = is_of_this_opening;\n        '),
('a store that does not answer says that all stands','packages/device/crates/app/src/roadmap.rs','is_outdated.unwrap_or(true)','is_outdated.unwrap_or(false)'),
('a roadmap that is read leaves no names','packages/device/crates/roadmap/src/roadmaps.rs','self.remember(open.shown().known_names(open.binding().cloned()));','let _ = open;'),
('a turn is kept without what it changed',OUTCOME,'change: decided.change.clone(),','change: StoreChange::default(),'),
('a turn is kept without what arrived',OUTCOME,'arrived: decided.arrived.clone(),','arrived: Vec::new(),'),
('a turn is kept without the sign-in',OUTCOME,'is_bound: decided.binds_active_replica(),','is_bound: false,'),
('a turn is kept without the other replica',OUTCOME,'is_replaced: decided.replaces_active_replica(),','is_replaced: false,')]
keeper=[('nothing',KEEPER,'suspend fun readAgain() = moveOn()','suspend fun readAgain() = moveOn()'),
('nothing is read anew',KEEPER,'suspend fun readAgain() = moveOn()','suspend fun readAgain() {}'),
('a roadmap that is old stands',KEEPER,'read.filterValues { !it.isOutdated() }','read.toMap()'),
('a roadmap that stands is read anew',KEEPER,'read.filterValues { !it.isOutdated() }','emptyMap()'),
('a list that was read drops every roadmap',KEEPER,'moment?.standing().orEmpty()','emptyMap()'),
('the list is never old',KEEPER,' || list.isOutdated()',''),
('a list that waits is not asked for again',KEEPER,' || list.awaits != null',''),
('a list that is behind catches up by itself',KEEPER,'val isListBehind = isListBehind || ','val isListBehind = '),
('what lacked is not asked for again',KEEPER,'this.isListBehind && !lacks','this.isListBehind'),
('a roadmap that was not there is not noted',KEEPER,'read[roadmap] = it.moment else lacks = true','read[roadmap] = it.moment'),
('a list that was not read is not noted',KEEPER,'if (list == null) moment?.lacks = true else moment =','if (list != null) moment ='),
('what was written while the list was read is forgotten',KEEPER,'        if (list?.isOutdated() == true) moveOn()\n',''),
('whoever hears that a roadmap is gone keeps the old list',KEEPER,'                refreshList()\n                Opening.Gone','                Opening.Gone'),
('the list is read each time it is asked for',KEEPER,'if (moment?.isListBehind == true) readList()','readList().let {}'),
('two who ask at once both read the list',KEEPER,'refreshList() = listing.withLock {','refreshList() = run {'),
('two changes at once move the moment at once',KEEPER,'moveOn() = moving.withLock { moment = moment?.moved() }','moveOn() { moment = moment?.moved() }'),
('the store calls every list current',STORED,'isOutdated { it.areRoadmapsOutdated(held) }','false'),
('the store calls every roadmap current',STORED,'isOutdated { it.isRoadmapOutdated(held) }','false'),
('the store calls every list outdated',STORED,'isOutdated { it.areRoadmapsOutdated(held) }','true'),
('the store calls every roadmap outdated',STORED,'isOutdated { it.isRoadmapOutdated(held) }','true'),
('what went wrong as it was asked is not told',STORED,'        phone.tell(read.turn)\n\n        return read.isOutdated','        return read.isOutdated')]
pages=[('nothing',ROOM,'RoomPlace.AllRoadmaps -> {\n                ListInSight(roadmap)','RoomPlace.AllRoadmaps -> {\n                ListInSight(roadmap)'),
('a list in sight is asked for once',PAGES+'Roadmap.kt','LaunchedEffect(room.roadmaps)','LaunchedEffect(Unit)'),
('a room with nothing does not ask',ROOM,'                ListInSight(roadmap)\n                NoRoadmap(','                NoRoadmap('),
('a step that may open a roadmap does not ask',ROOM,'?.let { opened ->\n                if (place.list == StepList.Roadmap) ListInSight(roadmap)','?.let { opened ->'),
('a new step that may open a roadmap does not ask',ROOM,'?.let { opened ->\n                    if (place.list == StepList.Roadmap) ListInSight(roadmap)','?.let { opened ->'),
('all roadmaps do not ask',ROOM,'                ListInSight(roadmap)\n                RoadmapListPage(','                RoadmapListPage('),
('what was set aside does not ask',ROOM,'                ListInSight(roadmap)\n                SetAsidePage(','                SetAsidePage('),
('the menu of the title does not ask',BOARD,'    if (isOpen) ListInSight(room)\n',''),
('the menu asks while it is closed',BOARD,'    if (isOpen) ListInSight(room)\n','    ListInSight(room)\n'),
('a Board that is closed does not ask',BOARD,'    ListInSight(room)\n\n    RoomPage(','    RoomPage('),
('the roadmaps a step may open stay as they were',PAGES+'steps/AttachRoadmap.kt','LaunchedEffect(roadmap, roadmaps) {','LaunchedEffect(roadmap) {'),
('a note that comes late makes room',JOURNAL+'JournalPage.kt','writing.openedWithNote && ',''),
('a page never opens with its note',JOURNAL+'Writing.kt','val openedWithNote = tonight.isFirstOpen','val openedWithNote = false')]
def held(memory):
    resource.setrlimit(resource.RLIMIT_AS,(memory*GB,memory*GB)); resource.setrlimit(resource.RLIMIT_FSIZE,(2*GB,2*GB))
def run(command,folder,memory):
    r=subprocess.run(command,shell=True,cwd=W+folder,capture_output=True,text=True,errors='replace',preexec_fn=lambda: held(memory)); return r.returncode,r.stdout+r.stderr
def cargo(*runs):
    codes,out=[],''
    for folder,tests in runs:
        code,said=run('timeout -k 10 900 cargo test --locked --no-fail-fast '+tests,folder,12); codes.append(code); out+=said
        failed=re.findall(r'^test (\S+) \.\.\. FAILED',out,re.M)
        if failed: return 'KILLED',failed[:4]
    if not any(codes): return 'SURVIVED',re.findall(r'^test result.*',out,re.M)
    return 'ENDED',codes,re.findall(r'^error.*',out,re.M)[:3],out[-300:]
KEPT=('packages/device','-p device_testing --test syncing -- kept_readings set_aside placed_steps')
def of_law(): return cargo(('packages/sync','-p sync_replica --lib'),('packages/sync','-p sync_conformance --test replica'),KEPT)
def of_device(): return cargo(('packages/sync','-p sync_replica_sqlite --lib'),('packages/device','-p device_kit --lib'),KEPT)
def gradle(tests):
    for module in ('app','journal','roadmap'): shutil.rmtree(W+'apps/android/%s/build/test-results'%module,ignore_errors=True)
    code,out=run('timeout -k 10 1200 ./gradlew --continue -q '+tests,'apps/android',32)
    said=''.join(open(q).read() for q in glob.glob(W+'apps/android/*/build/test-results/**/*.xml',recursive=True))
    failed=re.findall(r'<testcase name="([^"]+)"[^>]*>\s*<failure',said)
    if failed: return 'KILLED',failed[:4]
    if code==0: return 'SURVIVED',len(re.findall('<testcase ',said))
    return 'ENDED',code,re.findall(r'^e: .*',out,re.M)[:2],out[-300:]
def of_keeper(): return gradle(":app:testProbeUnitTest --tests '*Roadmap*' --tests '*StillComingTest'")
def of_pages(): return gradle(":roadmap:testDebugUnitTest --tests '*RoadmapRoomTest' --tests '*RoadmapsInsideTest' --tests '*StepScreenTest' :journal:testDebugUnitTest --tests '*JournalPageTest'")
all,check={'law':(law,of_law),'device':(device,of_device),'keeper':(keeper,of_keeper),'pages':(pages,of_pages)}[sys.argv[1]]
for name,file,anchor,wrong in all:
    p=W+file; s=open(p).read()
    if s.count(anchor)!=1: print('NO PLACE',s.count(anchor),name,flush=True); continue
    open(p,'w').write(s.replace(anchor,wrong))
    try: print(*check(),'|',name,flush=True)
    finally: open(p,'w').write(s)
