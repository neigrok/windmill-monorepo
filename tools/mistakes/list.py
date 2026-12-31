# Windmill One in the app: those that lived in the trial 52883908800 and whose code still stands.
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
        ('a test that is over is a test', (('packages/device/crates/account/src/plan.rs', '!self.is_production && self.governing.as_ref().is_some_and(Purchase::is_live)', '!self.is_production'),)),
        ('it ends with its period though access goes on', (('packages/device/crates/account/src/plan.rs', 'at: self.access_until.unwrap_or(self.period_ends_at),', 'at: self.period_ends_at,'),)),
        ('it renews with its period though the charge is later', (('packages/device/crates/account/src/plan.rs', 'let renews_at = self.next_charge_at.unwrap_or(self.period_ends_at);', 'let renews_at = self.period_ends_at;'),)),
        ('a member that is missing is null', (('packages/device/crates/account/src/plan.rs', 'let member = told.get(name)?;', 'let Some(member) = told.get(name) else { return Some(None) };'),)),
    ]
]

MISTAKES += [
    Mistake(f"windmill-one: {name}", changes, APP.only("PlanKeeperTest", "PlanTest", "DeletionTest", "AccountKeeperTest", "SignInTest", "WindmillApplicationTest"), (APP,))
    for name, changes in [
        ('what is left is asked for nobody', (('packages/device/crates/android/src/plan.rs', 'account: Some(account),', 'account: Some(account).filter(|_| false),'),)),
        ('what is left to the one is shown to the other', (('apps/android/app/src/main/kotlin/works/windmill/app/account/PlanKeeper.kt', '        if (person.account != payer) return@coroutineScope\n\n', ''),)),
        ('whoever comes back begins with nothing', (('apps/android/app/src/main/kotlin/works/windmill/app/account/PlanKeeper.kt', '        if (person.account == payer) return\n\n        forget()', '        forget()'),)),
        ('the plan of before is shown to the next person', (('apps/android/app/src/main/kotlin/works/windmill/app/account/PlanKeeper.kt', '        forget()\n        payer = person.account', '        payer = person.account'),)),
        ('what is left stays as its person leaves', (('apps/android/app/src/main/kotlin/works/windmill/app/account/PlanKeeper.kt', '        heard = null\n        left = null\n    }', '        heard = null\n    }'),)),
        ('the standing does not know what is left', (('apps/android/app/src/main/kotlin/works/windmill/app/account/PlanKeeper.kt', 'held.seen(at.toEpochMilli(), left)', 'held.seen(at.toEpochMilli(), null)'),)),
        ('the plan waits for what is left', (('apps/android/app/src/main/kotlin/works/windmill/app/account/PlanKeeper.kt', '        launch { read(person) }\n\n        val told = allowances.read(person.account)\n', '        val told = allowances.read(person.account)\n        read(person)\n'),)),
        ('a failed read of what is left is not told', (('apps/android/app/src/main/kotlin/works/windmill/app/ai/AllowanceReader.kt', '        heard.failure?.let { tell(', '        heard.failure?.takeIf { false }?.let { tell('),)),
        ('a paused account has a plan in You', (('apps/android/app/src/main/kotlin/works/windmill/app/KeptSignIn.kt', 'account.person?.takeUnless { it.isPaused }', 'account.person'),)),
    ]
]

MISTAKES += [
    Mistake(f"windmill-one: {name}", changes, SHELL.only("PlanPageTest", "DeleteAccountPageTest"), (SHELL,))
    for name, changes in [
        ('on hold is off though it is on', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'if (plan.seen.isOn) null else stringResource(R.string.could_not_charge_yet', 'if (false) null else stringResource(R.string.could_not_charge_yet'),)),
        ('a standing nobody can read has facts', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', 'if (plan.seen.standing == PlanStanding.NewerAppAlone) return Headline(told.headline)\n', '\n'),)),
        ('the headline is not told as it comes', (('apps/android/shell/src/main/kotlin/works/windmill/shell/PlanPage.kt', '        liveRegion = LiveRegionMode.Polite\n', ''),)),
    ]
]
