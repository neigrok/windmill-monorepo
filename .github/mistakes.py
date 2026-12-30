import glob,os,re,resource,shutil,subprocess
W=os.environ['GITHUB_WORKSPACE']+'/'
GB=1<<30
D='packages/device/crates/'; P=D+'account/src/plan.rs'; W=D+'ai/src/wire/allowance.rs'; B=D+'android/src/plan.rs'
A='apps/android/app/src/main/kotlin/works/windmill/app/'; K=A+'account/PlanKeeper.kt'
S='apps/android/shell/src/main/kotlin/works/windmill/shell/'; G=S+'PlanPage.kt'
RUST=[
('a shop nobody knows beside the plan is passed over',P,'if self.others.iter().any(|other| !other.is_known()) {','if false {'),
('whoever has it for nothing reads that it ended',P,'if governing.is_live() || !self.has_windmill_one =>','if true || governing.is_live() || !self.has_windmill_one =>'),
('a purchase that is over stands among the others',P,'let live = self.others.iter().filter(|other| other.is_live());','let live = self.others.iter();'),
('two test purchases take money twice',P,'self.is_production && is_paid(live.next())','is_paid(live.next())'),
('one that is cancelled is paid as well',P,'held.state == PurchaseState::Active && held.renews','held.state == PurchaseState::Active'),
('three purchases are paid twice',P,' && live.next().is_none()\n','\n'),
('a test waits for its payment',P,'self.is_production && is_due','is_due'),
('a payment that fails is not waited for',P,'Standing::Renewing { .. } | Standing::PaymentFails { .. }','Standing::Renewing { .. }'),
('a test that is over is a test',P,'!self.is_production && self.governing.as_ref().is_some_and(Purchase::is_live)','!self.is_production'),
('a shop nobody knows charges nothing',P,'let shop = held.shop?;','let Some(shop) = held.shop else { continue };'),
('what is over goes on charging',P,'if held.is_live() && held.renews && !charging','if held.renews && !charging'),
('what is cancelled goes on charging',P,'if held.is_live() && held.renews && !charging','if held.is_live() && !charging'),
('a shop is told twice',P,' && !charging.contains(&shop) {',' {'),
('what is over runs out',P,'filter(|held| held.state == PurchaseState::Active);','filter(|_| true);'),
('it ends with its period though access goes on',P,'at: self.access_until.unwrap_or(self.period_ends_at),','at: self.period_ends_at,'),
('the moment it is due is still ahead',P,'renews_at <= now','renews_at < now'),
('it renews with its period though the charge is later',P,'let renews_at = self.next_charge_at.unwrap_or(self.period_ends_at);','let renews_at = self.period_ends_at;'),
('it was over with its period though it ended before',P,'let over_at = self.ended_at.unwrap_or(self.period_ends_at);','let over_at = self.period_ends_at;'),
('any word is a currency',P,'(is_decimal && is_currency).then(','is_decimal.then('),
('any word is a sum',P,'(is_decimal && is_currency).then(','is_currency.then('),
('a member that is missing is null',P,'let member = told.get(name)?;','let Some(member) = told.get(name) else { return Some(None) };'),
('nobody hears that it was not paid',P,'            "billing" => Some(PurchaseEnd::Unpaid),\n',''),
('a refusal tells what is left',W,'filter(|_| status == 200)','filter(|_| status < 600)'),
('whoever is signed in has Windmill One',W,'is_windmill_ones: tier == "one"','is_windmill_ones: tier != "anonymous"'),
('all of it is left',W,'let remaining = amount("remaining")?;','let remaining = amount("limit")?;'),
('nobody is told to update',B,'needs_newer_app: answer.needs_newer_app(),','needs_newer_app: false,'),
('whoever waits for a payment runs free',B,'is_free && self.0.waits_for_payment(now)','self.0.waits_for_payment(now)'),
('whoever has the free allowance waits for a payment',B,'is_free && self.0.waits_for_payment(now)','is_free'),
('what the AI service did not say is no failure',B,'failure: Some(AccountAnswer::new(answer).fault().into()),','failure: None,'),
]
KOTLIN=[
('app','the pass of before is kept',D+'android/src/ai_passes.rs','        self.0.forget_pass();\n',''),
('app','what is left is asked for nobody',B,'account: Some(account),','account: Some(account).filter(|_| false),'),
('app','an answer for the one is shown to the other',K,'        if (person.account != payer) return\n\n        heard','        heard'),
('app','what is left to the one is shown to the other',K,'        if (person.account != payer) return@coroutineScope\n\n',''),
('app','whoever comes back begins with nothing',K,'        if (person.account == payer) return\n\n        forget()','        forget()'),
('app','the plan of before is shown to the next person',K,'        forget()\n        payer = person.account','        payer = person.account'),
('app','what is left stays as its person leaves',K,'        heard = null\n        left = null\n    }','        heard = null\n    }'),
('app','an answer nobody can read looks like none',K,'answered.needsNewerApp -> KnownPlan.NewerAppAlone','answered.needsNewerApp -> KnownPlan.Unread'),
('app','the standing does not know what is left',K,'held.seen(at.toEpochMilli(), left)','held.seen(at.toEpochMilli(), null)'),
('app','the plan waits for what is left',K,'        launch { read(person) }\n\n        val told = allowances.read(person.account)\n','        val told = allowances.read(person.account)\n        read(person)\n'),
('app','a failed read of what is left is not told',A+'ai/AllowanceReader.kt','        heard.failure?.let { tell(','        heard.failure?.takeIf { false }?.let { tell('),
('app','what is left is asked under the pass of before',A+'ai/AiPasses.kt','            lane.ask { it.forgetPass() }\n',''),
('app','the plan stays as its person leaves',A+'WindmillApplication.kt','        plans.forget()\n',''),
('app','a failed read of the plan is not told',A+'account/AccountDoors.kt','hearSubscription(status, body).let { it to it.failure }','hearSubscription(status, body).let { it to null }'),
('app','the page does not hear that its session ended',A+'KeptPlan.kt','    LookAgain(account)\n',''),
('app','the page stays though its session ended',A+'KeptPlan.kt',' || account.person?.isPaused == true',''),
('app','Try again shows nothing of its try',A+'KeptPlan.kt','            plans.forget()\n',''),
('app','the page does not ask what is left',A+'KeptPlan.kt','        val reading = lifecycleScope.launch { plans.readWithAllowance(person) }','        val reading = lifecycleScope.launch { plans.read(person) }'),
('app','a page of the deletion asks while it goes on',A+'KeptDeletion.kt','if (!deletion.isUnderWay) plans.read(person)','plans.read(person)'),
('app','a paused account has a plan in You',A+'KeptSignIn.kt','account.person?.takeUnless { it.isPaused }','account.person'),
('app','You does not read the plan',A+'KeptSignIn.kt','            val reading = lifecycleScope.launch { plans.read(payer) }','            val reading = lifecycleScope.launch { }'),
('app','the row leads to the account',A+'KeptSignIn.kt','{ pages.open(Page.Plan) }','{ pages.open(Page.Account) }'),
('shell','an answer nobody can read says that none came',G,'KnownPlan.NewerAppAlone -> Headline(stringResource(R.string.update_to_see_plan))','KnownPlan.NewerAppAlone -> Headline(stringResource(R.string.could_not_load_plan))'),
('shell','Try again stands where it cannot help',G,'if (plan == KnownPlan.Unread) {','if (plan == KnownPlan.Unread || plan == KnownPlan.NewerAppAlone) {'),
('shell','You does not say that somebody pays twice',G,'is PlanStanding.Renews -> if (read.seen.isPaidTwice) paidTwice else on','is PlanStanding.Renews -> on'),
('shell','a renewal that is due does not say so in You',G,'if (read.seen.isPaidTwice) paidTwice else PlanLine.Named(R.string.windmill_one, stringResource(R.string.renewing))','if (read.seen.isPaidTwice) paidTwice else on'),
('shell','a failed payment does not ask for its person',G,'stringResource(R.string.payment_did_not_go_through), needsPerson = true)','stringResource(R.string.payment_did_not_go_through))'),
('shell','You names Windmill One to whoever had it',G,'PlanStanding.Free, is PlanStanding.Ended, is PlanStanding.Refunded -> PlanLine.Plain(stringResource(R.string.free))','PlanStanding.Free, is PlanStanding.Ended, is PlanStanding.Refunded -> PlanLine.Named(R.string.windmill_one, stringResource(R.string.free))'),
('shell','a test purchase is not told',G,'if (plan.seen.isTest && told.bills != null) TestPurchase()',''),
('shell','an ended test is a test',G,'if (plan.seen.isTest && told.bills != null) TestPurchase()','if (plan.seen.isTest) TestPurchase()'),
('shell','whoever pays twice reads it under the facts',G,'        if (plan.seen.isPaidTwice) Others(others, R.string.you_pay_twice, HeadVoice.Strong, R.string.cancel_one_of_two)\n        Facts(told)\n','        Facts(told)\n        if (plan.seen.isPaidTwice) Others(others, R.string.you_pay_twice, HeadVoice.Strong, R.string.cancel_one_of_two)\n'),
('shell','what is included is told to whoever does not have it',G,'if (line(plan) is PlanLine.Named) Gives()','Gives()'),
('shell','what is left and all of it change places',G,'price(it.remaining), price(it.limit)','price(it.limit), price(it.remaining)'),
('shell','a renewal without its year',G,'dates.withYear(dates.day(standing.atMs))','dates.short(dates.day(standing.atMs))'),
('shell','a renewal that is due hides that AI runs free',G,'if (runsFree) fact(R.string.ai_allowance, stringResource(R.string.free_until_renewed)) else left','left'),
('shell','a failed payment hides that AI runs free',G,'if (runsFree) fact(R.string.ai_allowance, stringResource(R.string.free_until_paid)) else left','left'),
('shell','on hold is off though it is on',G,'if (plan.seen.isOn) null else stringResource(R.string.could_not_charge_yet','if (false) null else stringResource(R.string.could_not_charge_yet'),
('shell','nobody says who could not charge',G,'PurchaseEnd.UNPAID -> stringResource(R.string.could_not_charge, stringResource(standing.shop.charger))','PurchaseEnd.UNPAID -> null'),
('shell','the web is where the App Store is',G,'Shop.WEB -> R.string.bought_on_the_web','Shop.WEB -> R.string.bought_in_app_store'),
('shell','the App Store takes the money and not Apple',G,'Shop.APP_STORE -> R.string.apple\n','Shop.APP_STORE -> R.string.app_store\n'),
('shell','a standing nobody can read has facts',G,'if (plan.seen.standing == PlanStanding.NewerAppAlone) return Headline(told.headline)\n','\n'),
('shell','the headline is not told as it comes',G,'        liveRegion = LiveRegionMode.Polite\n',''),
('shell','the deletion promises no charge that nobody read',S+'DeleteAccountPage.kt','KnownPlan.Unread, KnownPlan.NewerAppAlone -> null','KnownPlan.Unread, KnownPlan.NewerAppAlone -> PlanCharge.Nothing'),
('shell','the deletion promises no charge of a shop nobody knows',S+'DeleteAccountPage.kt','null -> listOf(stringResource(R.string.unknown_plan_charges))','null -> emptyList()'),
('shell','the deletion can be confirmed before its charges are told',S+'DeleteAccountPage.kt','goes != null && plan != KnownPlan.Loading','goes != null'),
]

def held(memory):
    resource.setrlimit(resource.RLIMIT_AS,(memory*GB,memory*GB)); resource.setrlimit(resource.RLIMIT_FSIZE,(2*GB,2*GB))
def run(command,folder,memory):
    r=subprocess.run(command,shell=True,cwd=W+folder,capture_output=True,text=True,errors='replace',preexec_fn=lambda: held(memory)); return r.returncode,r.stdout+r.stderr
def tried(name,file,anchor,wrong,check):
    p=W+file; s=open(p).read()
    if s.count(anchor)!=1: print('NO PLACE',s.count(anchor),name,flush=True); return
    open(p,'w').write(s.replace(anchor,wrong,1))
    try: print(*check(),'|',name,flush=True)
    finally: open(p,'w').write(s)
TASKS={'app':":app:testProbeUnitTest --tests '*PlanTest' --tests '*DeletionTest' --tests '*AccountKeeperTest' --tests '*SignInTest' --tests '*WindmillApplicationTest'",
 'shell':':shell:testDebugUnitTest'}
def kotlin(module):
    for q in glob.glob(W+'apps/android/*/build/test-results'): shutil.rmtree(q,ignore_errors=True)
    code,out=run('timeout -k 10 1200 ./gradlew -q --continue '+TASKS[module],'apps/android',32)
    said=''.join(open(q).read() for q in glob.glob(W+'apps/android/*/build/test-results/**/*.xml',recursive=True))
    failed=re.findall(r'<testcase name="([^"]+)"[^>]*>\s*<failure',said)
    if failed: return 'KILLED',failed[:3]
    if code==0: return 'SURVIVED',said.count('<testcase')
    return 'ENDED %d'%code,re.findall(r'^e: .*',out,re.M)[:2],out[-300:]
def rust():
    code,out=run('timeout -k 10 900 cargo test --locked --no-fail-fast -p device_account -p device_ai -p device_android','packages/device',12)
    failed=re.findall(r'^test (\S+) \.\.\. FAILED',out,re.M)
    if failed: return 'KILLED',failed[:3]
    if code==0: return 'SURVIVED',''
    return 'ENDED %d'%code,re.findall(r'^error(?:\[E\d+\])?: (?!test failed|.* target)(.*)',out,re.M)[:2]
shard,of=map(int,os.environ['PART'].split())
if shard==0:
    print('CONTROL rust',*rust(),flush=True)
    for module in TASKS: print('CONTROL',module,*kotlin(module),flush=True)
for m in RUST[shard::of]: tried(*m,rust)
for m in KOTLIN[shard::of]: tried(*m[1:],lambda: kotlin(m[0]))
