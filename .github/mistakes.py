import glob,os,re,resource,shutil,subprocess,sys
W=os.environ['GITHUB_WORKSPACE']+'/'
GB=1<<30
CO='apps/android/coach/src/main/kotlin/works/windmill/coach/'
RO='apps/android/roadmap/src/main/kotlin/works/windmill/roadmap/'
PR=RO+'coach/proposal/'
AP='apps/android/app/src/main/kotlin/works/windmill/app/'
D='packages/device/crates/'
PO=D+'roadmap/src/coach/proposals/'
MISTAKES=[
('coach','a name inside another word is linked',CO+'answer/AnswerLinks.kt','                    text.words.isWholeBetween(at, end) &&\n',''),
('coach','a name inside a link leads elsewhere',CO+'answer/AnswerLinks.kt','taken.none { it.start < end && at < it.end }','taken.none { it.start < end && it.end < 0 }'),
('coach','the shorter of two names is linked',CO+'answer/AnswerLinks.kt','.sortedByDescending { it.name.length }','.sortedBy { it.name.length }'),
('coach','a vowel of Bengali ends a word',CO+'answer/AnswerLinks.kt','return isMark || Character.isLetterOrDigit(sign)','return !isMark && Character.isLetterOrDigit(sign)'),
('coach','a suggestion stands over what is typed',CO+'CoachFoot.kt','calls.stands == CoachStands.Open && question.isEmpty) over','calls.stands == CoachStands.Open) over'),
('coach','a suggestion is typed and not asked',CO+'CoachFoot.kt','        if (isFree) send?.invoke()\n',''),
('coach','the keyboard opens again and again',CO+'CoachFoot.kt','        place.pages.turn { copy(wantsKeyboard = false) }\n        focus',"        focus"),
('coach','the other conversations have no head',CO+'HistoryPage.kt','if (conversations.current < conversations.count) {\n            item("others") { SectionHead(stringResource(R.string.other_conversations), Modifier.animateItem(), voice = HeadVoice.Quiet) }\n','if (conversations.current < conversations.count) {\n'),
('coach','what goes with a conversation is not told',CO+'HistoryPage.kt','listOfNotNull(row.goesWithIt?.words(), stringResource','listOfNotNull(stringResource'),
('coach','what a conversation is about is not told',CO+'HistoryPage.kt','listOfNotNull(row.about?.words(), row.comesTo.words())','listOfNotNull(row.comesTo.words())'),
('coach','a conversation cannot be deleted',CO+'HistoryPage.kt','val delete = { pages.turn { copy(deleting = row.id) } }','val delete = { }'),
('coach','nobody hears of a conversation that began',CO+'TalkWork.kt','if (conversation == null && standsIn != null) asked','if (conversation != null && standsIn != null) asked'),
('roadmap','a chat that began elsewhere takes the place of another',RO+'RoadmapPages.kt','            about !in open.chats -> open','            else -> open'),
('roadmap','a chat that began is not found again',RO+'RoadmapPages.kt','open = open.copy(chats = open.chats + (about to conversation))','Unit'),
('roadmap','a new chat keeps the old one in its place',RO+'RoadmapPages.kt','conversation == null -> open.chats - about','conversation == null -> open.chats'),
('roadmap','an open conversation gives way to one that began',RO+'RoadmapPages.kt','coach?.about == about && coach.talk.conversation == null -> show','coach?.about == about -> show'),
('roadmap','what is known of a chat is overwritten',RO+'RoadmapPages.kt','takeIf { it.about == null && it.talk.conversation == conversation }','takeIf { it.talk.conversation == conversation }'),
('roadmap','a step under Coach leaves Coach open',RO+'RoadmapPages.kt','coach = open.coach?.takeIf { it.over < trail.size }, isHistoryOpen','coach = open.coach, isHistoryOpen'),
('roadmap','a receipt leads into another roadmap',RO+'coach/ChatPage.kt','receipt.isThere && receipt.roadmap == roadmap','receipt.isThere'),
('roadmap','a receipt leads to a step that is gone',RO+'coach/ChatPage.kt','receipt.isThere && receipt.roadmap == roadmap','receipt.roadmap == roadmap'),
('roadmap','the names of another roadmap are linked',RO+'coach/ChatPage.kt','opened?.takeIf { it.id == open.about?.of }','opened'),
('roadmap','of two names as long the first is cut',RO+'coach/Receipt.kt','left.indices.maxWith(compareBy({ left[it] }, { it }))','left.indices.maxBy { left[it] }'),
('roadmap','an undone change leads and looks as done',RO+'coach/Receipt.kt','if (isUndone) return stringResource(R.string.undone)\n',''),
('roadmap','a record opens on the Graph',PR+'ReviewPage.kt','(chosen ?: (proposal?.isRecord == true))','(chosen ?: false)'),
('roadmap','a Graph is offered where there is none',PR+'ReviewPage.kt','val hasGraph = proposal?.hasGraph == true','val hasGraph = proposal != null'),
('roadmap','it is applied to a roadmap that is gone',PR+'ReviewPage.kt','isFree && proposal.refusal != ProposalRefusal.RoadmapGone -> ButtonState.Enabled','isFree -> ButtonState.Enabled'),
('roadmap','it is applied twice at once',PR+'ReviewPage.kt','val isFree = acts.underWay == null','val isFree = true'),
('roadmap','any end is what was asked for',PR+'ProposalWork.kt','end is ProposalEnd.Stands && end.standing == when (act) {\n                is Act.Apply -> ProposalStanding.Applied\n                is Act.Reject -> ProposalStanding.Rejected\n            }','end is ProposalEnd.Stands'),
('roadmap','a rejected card opens',PR+'ProposalCard.kt','if (standing == ProposalStanding.Applied) Modifier.clickable','if (standing != ProposalStanding.Waiting) Modifier.clickable'),
('roadmap','a card is answered while another answer is under way',PR+'ProposalCard.kt','if (acts.isBusy) ButtonState.Disabled else','if (false) ButtonState.Disabled else'),
('roadmap','the review stays once it is applied',RO+'coach/ChatReview.kt','            if (isReviewed) place.pages.leaveChat()\n',''),
('roadmap','the new step is not looked for',RO+'coach/ChatReview.kt','applied.added?.let(::reveal)','Unit'),
('roadmap','a refusal is said twice',RO+'coach/ChatReview.kt','is ProposalEnd.Refused -> isReviewed','is ProposalEnd.Refused -> false'),
('roadmap','an end that no screen shows is told to nobody',RO+'coach/ChatReview.kt','is ProposalEnd.Refused -> isReviewed','is ProposalEnd.Refused -> true'),
('roadmap','a split says how the roadmap would read',PR+'ProposalWords.kt','if (isRemoved && cost != null && after != null) {','if (isRemoved && after != null) {'),
('roadmap','what else goes with a removed step is not told',PR+'ProposalWords.kt','return listOfNotNull(before?.own?.goes())','return emptyList()'),
('roadmap','a record hides what stood before',PR+'ProposalWords.kt','    if (isRemoved) before?.let { addAll(it.passages(of = null)) }\n    else before','    if (!isRemoved) before'),
('roadmap','a link that goes is drawn as one that stays too',RO+'graph/MarkSketch.kt','marks.links[link] != Mark.Stays','marks.links[link] == Mark.Comes'),
('roadmap','a step that goes has no veil',RO+'graph/MarkSketch.kt','canvas.drawCircle(across, down, VEIL * wide / 2, fill)\n','Unit\n'),
('app','a stopped answer is told as one that failed',AP+'RoadmapCoachKeeper.kt','Standing.Stopped -> return','Standing.Stopped -> false'),
('app','an answer that was seen is told of again',AP+'RoadmapCoachKeeper.kt','if (it.conversation == null) it.about != about else it.conversation != conversation','if (it.conversation == null) it.about != about else true'),
('app','an answer in a deleted conversation is told of',AP+'RoadmapCoachKeeper.kt','        if (isGone) ended = ended.filter { it.conversation != conversation }\n',''),
('app','the Board stays old after Apply',AP+'RoadmapCoachKeeper.kt','        readBoth()\n','        readAgain()\n'),
('app','one that nobody knows to be written is called not written',AP+'RoadmapCoachKeeper.kt','found.proposal.read.standing.takeIf { it != ProposalStanding.Waiting }','found.proposal.read.standing.takeIf { false }'),
('app','the answer to a change says what it rests on',AP+'StoredRoadmapCoach.kt','.takeIf { held.text.isNotBlank() }',''),
('app','an earlier act that waits is not told',AP+'StoredProposal.kt','ProposalRefusal.RoadmapBusy.takeIf { waitsForEarlier }','ProposalRefusal.RoadmapBusy.takeIf { waitsForEarlier && held.after == null }'),
('app','a renamed step says its new name before too',AP+'StoredProposal.kt','held.renamed?.takeIf { it != label }','held.renamed'),
('app','what goes is marked as what changes',D+'android/src/graph.rs','ReviewMark::Removed => 3','ReviewMark::Removed => 2'),
('rust','every link that goes is left out at a circle',PO+'review_graph.rs','links.filter(|(step, followed)| leads_back(followed, step)).collect()','links.collect()'),
('rust','a circle has no picture at all',PO+'review_graph.rs','ReviewGraph::without(steps, &ReviewGraph::circling(steps))','ReviewGraph::without(steps, &HashSet::new())'),
('rust','a link that is left out has a mark',PO+'review_graph.rs','                    follows.push(SeatedId::new(followed.as_str()));\n                    links.push(*mark);\n                }\n','                    follows.push(SeatedId::new(followed.as_str()));\n                }\n                links.push(*mark);\n'),
('rust','the steps that stand are moved',PO+'review_graph.rs','filter(|step| !step.is_there())','filter(|step| step.is_there())'),
('rust','a circle is looked for one link far',PO+'review_graph.rs','ahead.extend(follows.get(step).into_iter().flatten().copied());','ahead.extend(follows.get(step).into_iter().flatten().take(0).copied());'),
('rust','a new step stands on another',D+'graph/src/layout/proposed_seats.rs','seat.to(*other).length() >= CLEARANCE','seat.to(*other).length() >= 0.0'),
('rust','the nearest seat is not the one',D+'graph/src/layout/proposed_seats.rs','find(|seat| is_free(*seat))','filter(|seat| is_free(*seat)).last()'),
('rust','a new step is drawn to other new ones',D+'graph/src/layout/proposed_seats.rs','linked.filter(|place| !proposed.contains(place)).collect()','linked.collect()'),
('rust','a new step without links is moved',D+'graph/src/layout/proposed_seats.rs','if linked.is_empty() {\n                continue;\n            }','if false {\n                continue;\n            }'),
('rust','a record marks only the links it names',PO+'review.rs','requires || made.contains(id) || made.contains(followed)','requires'),
('rust','a record marks no step that it changed',PO+'review.rs','(false, Some(_)) => ReviewMark::Changed','(false, Some(_)) => ReviewMark::Kept'),
('rust','a deleted step stands in the picture',PO+'review.rs','now.roadmap().steps().iter().filter(|step| step.present())','now.roadmap().steps().iter().filter(|step| step.present() || !step.present())'),
('rust','one that can no more be applied has no Graph',PO+'readings.rs','(None, Ok(opened)) => ReviewStep::standing(opened, made),','(None, Ok(opened)) => ReviewStep::standing(opened, made).into_iter().take(0).collect(),'),
('rust','a Graph is promised of a roadmap that is gone',D+'android/src/roadmap_proposals.rs','has_graph: !open.steps().is_empty(),','has_graph: true,'),
('rust','a Graph that cannot be seated is not told',D+'app/src/roadmap.rs','Ok(Err(Unseated::Circle)) => Err(failed("graph.circle")),','Ok(Err(Unseated::Circle)) => Err(Turn::default()),'),
]
TASKS={
 'coach':":coach:testDebugUnitTest :gym:testDebugUnitTest --tests '*CoachTest' --tests '*CoachPicturesTest' --tests '*GymRoomTest' :roadmap:testDebugUnitTest --tests '*coach*' --tests '*RoadmapPagesTest'",
 'roadmap':":roadmap:testDebugUnitTest",
 'app':":app:testProbeUnitTest --tests '*Roadmap*' --tests '*StoredProposalTest' --tests '*StoredGraph*' --tests '*WindmillApplicationTest' --tests '*Coach*'",
}
def held(memory):
    resource.setrlimit(resource.RLIMIT_AS,(memory*GB,memory*GB)); resource.setrlimit(resource.RLIMIT_FSIZE,(2*GB,2*GB))
def run(command,folder,memory):
    r=subprocess.run(command,shell=True,cwd=W+folder,capture_output=True,text=True,errors='replace',preexec_fn=lambda: held(memory)); return r.returncode,r.stdout+r.stderr
def tried(name,file,anchor,wrong,check):
    p=W+file; s=open(p).read()
    if s.count(anchor)!=1: print('NO PLACE',s.count(anchor),name,flush=True); return
    open(p,'w').write(s.replace(anchor,wrong))
    try: print(*check(),'|',name,flush=True)
    finally: open(p,'w').write(s)
def kotlin(module):
    for q in glob.glob(W+'apps/android/*/build/test-results'): shutil.rmtree(q,ignore_errors=True)
    code,out=run('timeout -k 10 900 ./gradlew -q --continue '+TASKS[module],'apps/android',32)
    said=''.join(open(q).read() for q in glob.glob(W+'apps/android/*/build/test-results/**/*.xml',recursive=True))
    failed=re.findall(r'<testcase name="([^"]+)"[^>]*>\s*<failure',said)
    if failed: return 'KILLED',failed[:3]
    if code==0: return 'SURVIVED',said.count('<testcase')
    return 'ENDED %d'%code,re.findall(r'^e: .*',out,re.M)[:2],out[-300:]
def rust():
    code,out=run('timeout -k 10 900 cargo test --locked --all-features --no-fail-fast -p device_graph -p device_roadmap -p device_app -p device_android -p device_testing','packages/device',16)
    failed=re.findall(r'^test (\S+) \.\.\. FAILED',out,re.M)
    if failed: return 'KILLED',failed[:3]
    if code==0: return 'SURVIVED',sum(map(int,re.findall(r'test result: ok\. (\d+) passed',out)))
    return 'ENDED %d'%code,re.findall(r'^error.*',out,re.M)[:2],out[-300:]
def check(kind): return rust() if kind=='rust' else kotlin(kind)
if 'CHECK' in os.environ:
    for m in MISTAKES:
        n=open(W+m[2]).read().count(m[3])
        if n!=1: print(n,m[1])
    print(len(MISTAKES),{k:sum(m[0]==k for m in MISTAKES) for k in ('coach','roadmap','app','rust')}); sys.exit()
kinds,shard,of=os.environ['PART'].split()
mine=[m for m in MISTAKES if (m[0]=='rust')==(kinds=='rust')][int(shard)::int(of)]
if shard=='0':
    for kind in (['rust'] if kinds=='rust' else TASKS): print('CONTROL',kind,*check(kind),flush=True)
for m in mine: tried(*m[1:],lambda: check(m[0]))
