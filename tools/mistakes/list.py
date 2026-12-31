# Windmill One in the app: its trial 52799575559 ended before it had planted any of them.
from mistakes import Cargo, Gradle, Mistake

APP = Gradle(":app:testProbeUnitTest", minutes=3.5)
SHELL = Gradle(":shell:testDebugUnitTest", minutes=1)

# All that the check of a pull request runs of it.
DEVICE = Cargo("--workspace --all-features", "packages/device", minutes=7)


def crate(name: str) -> Cargo:
    return Cargo(f"-p device_{name}", "packages/device")


MISTAKES = []

MISTAKES += [
    Mistake(f"windmill-one: {name}", changes, crate("account"), (DEVICE,))
    for name, changes in [
        ('a shop nobody knows beside the plan is passed over', (('packages/device/crates/account/src/plan.rs', 'if self.others.iter().any(|other| !other.is_known()) {', 'if false {'),)),
        ('whoever has it for nothing reads that it ended', (('packages/device/crates/account/src/plan.rs', 'if governing.is_live() || !self.has_windmill_one =>', 'if true || governing.is_live() || !self.has_windmill_one =>'),)),
        ('a purchase that is over stands among the others', (('packages/device/crates/account/src/plan.rs', 'let live = self.others.iter().filter(|other| other.is_live());', 'let live = self.others.iter();'),)),
        ('two test purchases take money twice', (('packages/device/crates/account/src/plan.rs', 'self.is_production && is_paid(live.next())', 'is_paid(live.next())'),)),
        ('one that is cancelled is paid as well', (('packages/device/crates/account/src/plan.rs', 'held.state == PurchaseState::Active && held.renews', 'held.state == PurchaseState::Active'),)),
        ('three purchases are paid twice', (('packages/device/crates/account/src/plan.rs', ' && live.next().is_none()\n', '\n'),)),
        ('a test waits for its payment', (('packages/device/crates/account/src/plan.rs', 'self.is_production && is_due', 'is_due'),)),
        ('a payment that fails is not waited for', (('packages/device/crates/account/src/plan.rs', 'Standing::Renewing { .. } | Standing::PaymentFails { .. }', 'Standing::Renewing { .. }'),)),
        ('a test that is over is a test', (('packages/device/crates/account/src/plan.rs', '!self.is_production && self.governing.as_ref().is_some_and(Purchase::is_live)', '!self.is_production'),)),
        ('a shop nobody knows charges nothing', (('packages/device/crates/account/src/plan.rs', 'let shop = held.shop?;', 'let Some(shop) = held.shop else { continue };'),)),
        ('what is over goes on charging', (('packages/device/crates/account/src/plan.rs', 'if held.is_live() && held.renews && !charging', 'if held.renews && !charging'),)),
        ('what is cancelled goes on charging', (('packages/device/crates/account/src/plan.rs', 'if held.is_live() && held.renews && !charging', 'if held.is_live() && !charging'),)),
        ('a shop is told twice', (('packages/device/crates/account/src/plan.rs', ' && !charging.contains(&shop) {', ' {'),)),
        ('what is over runs out', (('packages/device/crates/account/src/plan.rs', 'filter(|held| held.state == PurchaseState::Active);', 'filter(|_| true);'),)),
        ('it ends with its period though access goes on', (('packages/device/crates/account/src/plan.rs', 'at: self.access_until.unwrap_or(self.period_ends_at),', 'at: self.period_ends_at,'),)),
        ('the moment it is due is still ahead', (('packages/device/crates/account/src/plan.rs', 'renews_at <= now', 'renews_at < now'),)),
        ('it renews with its period though the charge is later', (('packages/device/crates/account/src/plan.rs', 'let renews_at = self.next_charge_at.unwrap_or(self.period_ends_at);', 'let renews_at = self.period_ends_at;'),)),
        ('it was over with its period though it ended before', (('packages/device/crates/account/src/plan.rs', 'let over_at = self.ended_at.unwrap_or(self.period_ends_at);', 'let over_at = self.period_ends_at;'),)),
        ('any word is a currency', (('packages/device/crates/account/src/plan.rs', '(is_decimal && is_currency).then(', 'is_decimal.then('),)),
        ('any word is a sum', (('packages/device/crates/account/src/plan.rs', '(is_decimal && is_currency).then(', 'is_currency.then('),)),
        ('a member that is missing is null', (('packages/device/crates/account/src/plan.rs', 'let member = told.get(name)?;', 'let Some(member) = told.get(name) else { return Some(None) };'),)),
        ('nobody hears that it was not paid', (('packages/device/crates/account/src/plan.rs', '            "billing" => Some(PurchaseEnd::Unpaid),\n', ''),)),
    ]
]

MISTAKES += [
    Mistake(f"windmill-one: {name}", changes, crate("ai"), (DEVICE,))
    for name, changes in [
        ('a refusal tells what is left', (('packages/device/crates/ai/src/wire/allowance.rs', 'filter(|_| status == 200)', 'filter(|_| status < 600)'),)),
        ('whoever is signed in has Windmill One', (('packages/device/crates/ai/src/wire/allowance.rs', 'is_windmill_ones: tier == "one"', 'is_windmill_ones: tier != "anonymous"'),)),
        ('all of it is left', (('packages/device/crates/ai/src/wire/allowance.rs', 'let remaining = amount("remaining")?;', 'let remaining = amount("limit")?;'),)),
    ]
]

MISTAKES += [
    Mistake(f"windmill-one: {name}", changes, crate("android"), (DEVICE,))
    for name, changes in [
        ('nobody is told to update', (('packages/device/crates/android/src/plan.rs', 'needs_newer_app: answer.needs_newer_app(),', 'needs_newer_app: false,'),)),
        ('whoever waits for a payment runs free', (('packages/device/crates/android/src/plan.rs', 'is_free && self.0.waits_for_payment(now)', 'self.0.waits_for_payment(now)'),)),
        ('whoever has the free allowance waits for a payment', (('packages/device/crates/android/src/plan.rs', 'is_free && self.0.waits_for_payment(now)', 'is_free'),)),
        ('what the AI service did not say is no failure', (('packages/device/crates/android/src/plan.rs', 'failure: Some(ServiceAnswer::new(answer).fault().into()),', 'failure: None,'),)),
    ]
]

MISTAKES += [
    Mistake(f"windmill-one: {name}", changes, APP.only("PlanTest", "DeletionTest", "AccountKeeperTest", "SignInTest", "WindmillApplicationTest"), (APP,))
    for name, changes in [
        ('the pass of before is kept', (('packages/device/crates/android/src/ai_passes.rs', '        self.0.forget_pass();\n', ''),)),
        ('what is left is asked for nobody', (('packages/device/crates/android/src/plan.rs', 'account: Some(account),', 'account: Some(account).filter(|_| false),'),)),
        ('an answer for the one is shown to the other', (('apps/android/app/src/main/kotlin/works/windmill/app/account/PlanKeeper.kt', '        if (person.account != payer) return\n\n        heard', '        heard'),)),
        ('what is left to the one is shown to the other', (('apps/android/app/src/main/kotlin/works/windmill/app/account/PlanKeeper.kt', '        if (person.account != payer) return@coroutineScope\n\n', ''),)),
        ('whoever comes back begins with nothing', (('apps/android/app/src/main/kotlin/works/windmill/app/account/PlanKeeper.kt', '        if (person.account == payer) return\n\n        forget()', '        forget()'),)),
        ('the plan of before is shown to the next person', (('apps/android/app/src/main/kotlin/works/windmill/app/account/PlanKeeper.kt', '        forget()\n        payer = person.account', '        payer = person.account'),)),
        ('what is left stays as its person leaves', (('apps/android/app/src/main/kotlin/works/windmill/app/account/PlanKeeper.kt', '        heard = null\n        left = null\n    }', '        heard = null\n    }'),)),
        ('an answer nobody can read looks like none', (('apps/android/app/src/main/kotlin/works/windmill/app/account/PlanKeeper.kt', 'answered.needsNewerApp -> KnownPlan.NewerAppAlone', 'answered.needsNewerApp -> KnownPlan.Unread'),)),
        ('the standing does not know what is left', (('apps/android/app/src/main/kotlin/works/windmill/app/account/PlanKeeper.kt', 'held.seen(at.toEpochMilli(), left)', 'held.seen(at.toEpochMilli(), null)'),)),
        ('the plan waits for what is left', (('apps/android/app/src/main/kotlin/works/windmill/app/account/PlanKeeper.kt', '        launch { read(person) }\n\n        val told = allowances.read(person.account)\n', '        val told = allowances.read(person.account)\n        read(person)\n'),)),
        ('a failed read of what is left is not told', (('apps/android/app/src/main/kotlin/works/windmill/app/ai/AllowanceReader.kt', '        heard.failure?.let { tell(', '        heard.failure?.takeIf { false }?.let { tell('),)),
        ('what is left is asked under the pass of before', (('apps/android/app/src/main/kotlin/works/windmill/app/ai/AiPasses.kt', '            lane.ask { it.forgetPass() }\n', ''),)),
        ('the plan stays as its person leaves', (('apps/android/app/src/main/kotlin/works/windmill/app/WindmillApplication.kt', '        plans.forget()\n', ''),)),
        ('a failed read of the plan is not told', (('apps/android/app/src/main/kotlin/works/windmill/app/account/AccountDoors.kt', 'hearSubscription(status, body).let { it to it.failure }', 'hearSubscription(status, body).let { it to null }'),)),
        ('the page does not hear that its session ended', (('apps/android/app/src/main/kotlin/works/windmill/app/KeptPlan.kt', '    LookAgain(account)\n', ''),)),
        ('the page stays though its session ended', (('apps/android/app/src/main/kotlin/works/windmill/app/KeptPlan.kt', ' || account.person?.isPaused == true', ''),)),
        ('Try again shows nothing of its try', (('apps/android/app/src/main/kotlin/works/windmill/app/KeptPlan.kt', '            plans.forget()\n', ''),)),
        ('the page does not ask what is left', (('apps/android/app/src/main/kotlin/works/windmill/app/KeptPlan.kt', '        val reading = lifecycleScope.launch { plans.readWithAllowance(person) }', '        val reading = lifecycleScope.launch { plans.read(person) }'),)),
        ('a page of the deletion asks while it goes on', (('apps/android/app/src/main/kotlin/works/windmill/app/KeptDeletion.kt', 'if (!deletion.isUnderWay) plans.read(person)', 'plans.read(person)'),)),
        ('a paused account has a plan in You', (('apps/android/app/src/main/kotlin/works/windmill/app/KeptSignIn.kt', 'account.person?.takeUnless { it.isPaused }', 'account.person'),)),
        ('You does not read the plan', (('apps/android/app/src/main/kotlin/works/windmill/app/KeptSignIn.kt', '            val reading = lifecycleScope.launch { plans.read(payer) }', '            val reading = lifecycleScope.launch { }'),)),
        ('the row leads to the account', (('apps/android/app/src/main/kotlin/works/windmill/app/KeptSignIn.kt', '{ pages.open(Page.Plan) }', '{ pages.open(Page.Account) }'),)),
    ]
]

MISTAKES += [
    Mistake(f"windmill-one: {name}", changes, SHELL.only("PlanPageTest", "DeleteAccountPageTest"), (SHELL,))
    for name, changes in [
        ('an answer nobody can read says that none came', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'KnownPlan.NewerAppAlone -> Headline(stringResource(R.string.update_to_see_plan))', 'KnownPlan.NewerAppAlone -> Headline(stringResource(R.string.could_not_load_plan))'),)),
        ('Try again stands where it cannot help', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'if (plan == KnownPlan.Unread) {', 'if (plan == KnownPlan.Unread || plan == KnownPlan.NewerAppAlone) {'),)),
        ('You does not say that somebody pays twice', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'is PlanStanding.Renews -> if (read.seen.isPaidTwice) paidTwice else on', 'is PlanStanding.Renews -> on'),)),
        ('a renewal that is due does not say so in You', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'if (read.seen.isPaidTwice) paidTwice else PlanLine.Named(R.string.windmill_one, stringResource(R.string.renewing))', 'if (read.seen.isPaidTwice) paidTwice else on'),)),
        ('a failed payment does not ask for its person', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'stringResource(R.string.payment_did_not_go_through), needsPerson = true)', 'stringResource(R.string.payment_did_not_go_through))'),)),
        ('You names Windmill One to whoever had it', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'PlanStanding.Free, is PlanStanding.Ended, is PlanStanding.Refunded -> PlanLine.Plain(stringResource(R.string.free))', 'PlanStanding.Free, is PlanStanding.Ended, is PlanStanding.Refunded -> PlanLine.Named(R.string.windmill_one, stringResource(R.string.free))'),)),
        ('a test purchase is not told', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'if (plan.seen.isTest && told.bills != null) TestPurchase()', ''),)),
        ('an ended test is a test', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'if (plan.seen.isTest && told.bills != null) TestPurchase()', 'if (plan.seen.isTest) TestPurchase()'),)),
        ('whoever pays twice reads it under the facts', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', '        if (plan.seen.isPaidTwice) Others(others, R.string.you_pay_twice, HeadVoice.Strong, R.string.cancel_one_of_two)\n        Facts(told)\n', '        Facts(told)\n        if (plan.seen.isPaidTwice) Others(others, R.string.you_pay_twice, HeadVoice.Strong, R.string.cancel_one_of_two)\n'),)),
        ('what is included is told to whoever does not have it', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'if (line(plan) is PlanLine.Named) Gives()', 'Gives()'),)),
        ('what is left and all of it change places', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'price(it.remaining), price(it.limit)', 'price(it.limit), price(it.remaining)'),)),
        ('a renewal without its year', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'dates.withYear(dates.day(standing.atMs))', 'dates.short(dates.day(standing.atMs))'),)),
        ('a renewal that is due hides that AI runs free', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'if (runsFree) fact(R.string.ai_allowance, stringResource(R.string.free_until_renewed)) else left', 'left'),)),
        ('a failed payment hides that AI runs free', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'if (runsFree) fact(R.string.ai_allowance, stringResource(R.string.free_until_paid)) else left', 'left'),)),
        ('on hold is off though it is on', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'if (plan.seen.isOn) null else stringResource(R.string.could_not_charge_yet', 'if (false) null else stringResource(R.string.could_not_charge_yet'),)),
        ('nobody says who could not charge', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'PurchaseEnd.UNPAID -> stringResource(R.string.could_not_charge, stringResource(standing.shop.charger))', 'PurchaseEnd.UNPAID -> null'),)),
        ('the web is where the App Store is', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'Shop.WEB -> R.string.bought_on_the_web', 'Shop.WEB -> R.string.bought_in_app_store'),)),
        ('the App Store takes the money and not Apple', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'Shop.APP_STORE -> R.string.apple\n', 'Shop.APP_STORE -> R.string.app_store\n'),)),
        ('a standing nobody can read has facts', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'if (plan.seen.standing == PlanStanding.NewerAppAlone) return Headline(told.headline)\n', '\n'),)),
        ('the headline is not told as it comes', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', '        liveRegion = LiveRegionMode.Polite\n', ''),)),
        ('the deletion promises no charge that nobody read', (('apps/android/shell/src/main/kotlin/works/windmill/shell/DeleteAccountPage.kt', 'KnownPlan.Unread, KnownPlan.NewerAppAlone -> null', 'KnownPlan.Unread, KnownPlan.NewerAppAlone -> PlanCharge.Nothing'),)),
        ('the deletion promises no charge of a shop nobody knows', (('apps/android/shell/src/main/kotlin/works/windmill/shell/DeleteAccountPage.kt', 'null -> listOf(stringResource(R.string.unknown_plan_charges))', 'null -> emptyList()'),)),
        ('the deletion can be confirmed before its charges are told', (('apps/android/shell/src/main/kotlin/works/windmill/shell/DeleteAccountPage.kt', 'goes != null && plan != KnownPlan.Loading', 'goes != null'),)),
    ]
]
