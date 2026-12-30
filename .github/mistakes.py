import os,re,resource,subprocess
W=os.getcwd()+'/'; GB=1<<30; D='packages/device/crates/'; C=D+'roadmap/src/coach/'
MISTAKES=[("somebody else's roadmap is written", 'packages/device/crates/app/src/roadmap_turn.rs', 'CoachScope::Roadmap { is_own }', 'CoachScope::Roadmap { is_own: is_own || true }'),
('a refused call counts as read', 'packages/device/crates/roadmap/src/coach/room/answer_reading.rs', '        calls.retain(RecordedCall::is_done);\n', ''),
('a proposal stands under every answer', 'packages/device/crates/roadmap/src/coach/room/conversation.rs', 'card.message() == Some(message.id())', 'card.message().is_some()'),
('a deleted roadmap keeps its name', 'packages/device/crates/roadmap/src/coach/room/names.rs', 'if listed.as_ref().is_some_and(|listed| !listed.present()) {', 'if false && listed.as_ref().is_some_and(|listed| !listed.present()) {'),
('the pictures that nothing names stay', 'packages/device/crates/roadmap/src/coach/roadmap_turn.rs', '            self.store.settle(SweepPictures).map(|_| ()),\n', ''),
('an answer that was cut is told as whole', 'packages/device/crates/app/src/coach_figures.rs', 'if told.is_truncated() { "true" } else { "false" }', 'if told.is_truncated() { "false" } else { "false" }'),
('what was typed keeps its picture', 'packages/device/crates/roadmap/src/removal.rs', 'typed.iter().flat_map(ChatDrafts::pictures)', 'typed.iter().take(0).flat_map(ChatDrafts::pictures)'),
('a roadmap that is gone takes a proposal', 'packages/device/crates/roadmap/src/coach/proposals/readings.rs', '        HeldProposal::refuse_closed(roadmaps, tree)?;\n', ''),
('Apply leaves the rest unwritten', 'packages/device/crates/app/src/roadmap_coach.rs', 'let turn = finished.followed_by(turn).followed_by(self.finish_roadmaps());\n        Answer::new(end, turn)', 'let turn = finished.followed_by(turn);\n        Answer::new(end, turn)'),
('a receipt that cannot be read takes the place of the next', 'packages/device/crates/roadmap/src/coach/room/conversation.rs', 'let told = told.iter().map(RecordedReceipt::new).enumerate();\n        told.filter_map(|(place, receipt)| Some((place, receipt?))).collect()', 'told.iter().filter_map(RecordedReceipt::new).enumerate().collect()'),
('a proposal too old is opened as one that waits', 'packages/device/crates/app/src/roadmap_coach.rs', '.followed_by(reviewed.into_parts().1)', ''),
('the words that would go are not told before', 'packages/device/crates/roadmap/src/coach/proposals/readings.rs', '                Some(ReplacedWords::new(review.rows(), before, copy.workspaces()))\n', '                Some(ReplacedWords::new(review.rows(), before, copy.workspaces())).filter(|_| false)\n'),
('a turn of this phone that was called interrupted is over', 'packages/device/crates/roadmap/src/coach/room/conversation.rs', '(MessageState::Running | MessageState::Interrupted, Some(mark)) => {', '(MessageState::Interrupted, Some(_)) => AnswerStanding::Interrupted,\n            (MessageState::Running, Some(mark)) => {')]
def held():
    resource.setrlimit(resource.RLIMIT_AS,(12*GB,12*GB)); resource.setrlimit(resource.RLIMIT_FSIZE,(2*GB,2*GB))
def run(command):
    r=subprocess.run(command,shell=True,cwd=W+'packages/device',capture_output=True,text=True,errors='replace',preexec_fn=held); return r.returncode,r.stdout+r.stderr
def told():
    code,out=run('timeout -k 10 900 cargo test --locked --no-fail-fast -p device_testing --test coaching; x=$?; timeout -k 10 900 cargo test --locked --no-fail-fast -p device_roadmap -p device_app -p device_android || x=$?; exit $x')
    failed=re.findall(r'^test (\S+) \.\.\. FAILED',out,re.M)
    if failed: return 'KILLED',len(failed),failed[:3]
    if code==0: return 'SURVIVED',''
    return 'ENDED %d'%code,re.findall(r'^error(?:\[E\d+\])?: (?!test failed|.* target)(.*)',out,re.M)[:2],re.findall(r'signal: \d+[^)]*',out)[:2]
shard,of=os.environ['PART'].split()
for name,file,anchor,wrong in MISTAKES[int(shard)::int(of)]:
    s=open(W+file).read()
    if s.count(anchor)!=1: print('NO PLACE',s.count(anchor),name,flush=True); continue
    open(W+file,'w').write(s.replace(anchor,wrong,1))
    try: print(*told(),'|',name,flush=True)
    finally: open(W+file,'w').write(s)
