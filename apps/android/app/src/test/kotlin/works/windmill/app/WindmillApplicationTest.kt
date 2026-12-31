package works.windmill.app

import android.app.Activity
import android.app.job.JobScheduler
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.Uri
import android.os.Bundle
import android.os.PatternMatcher.PATTERN_LITERAL
import android.os.PatternMatcher.PATTERN_PREFIX
import androidx.compose.foundation.text.input.setTextAndPlaceCursorAtEnd
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runEmptyComposeUiTest
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.job
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config
import org.robolectric.shadow.api.Shadow
import org.robolectric.shadows.ShadowContextImpl
import org.robolectric.shadows.ShadowDialog
import org.robolectric.shadows.ShadowNetwork
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.AppleStand
import works.windmill.app.account.OpenedSession
import works.windmill.app.account.Person
import works.windmill.app.account.Whose
import works.windmill.app.ai.ProductCoach
import works.windmill.app.behind.BehindService
import works.windmill.app.behind.WorkBehind
import works.windmill.app.outside.Way
import works.windmill.app.syncing.PlainNetwork
import works.windmill.app.syncing.ServicesOnLoopback
import works.windmill.app.talk.NobodyListens
import works.windmill.coach.AnswerReport
import works.windmill.coach.CoachRefusal
import works.windmill.coach.FieldKey
import works.windmill.coach.Message
import works.windmill.coach.field.TypedQuestion
import works.windmill.core.AccountProgress
import works.windmill.core.AiFeature
import works.windmill.core.KeyTask
import works.windmill.core.LeaveAnswer
import works.windmill.core.PassUse
import works.windmill.core.ProbeCoach
import works.windmill.core.StoreOnPhone
import works.windmill.design.over.ReportTrouble
import works.windmill.gym.GymWay
import works.windmill.gym.coach.GymPart
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.NewSet
import works.windmill.gym.workout.Outcome
import works.windmill.pictures.waitUntilSo
import works.windmill.shell.KnownPlan
import works.windmill.shell.Room
import works.windmill.shell.SignInOffer
import works.windmill.shell.SignInRefusal
import works.windmill.system.Credential
import works.windmill.system.KeySigning
import works.windmill.system.MadeKey
import works.windmill.system.Network
import works.windmill.system.PhoneKeys
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket
import works.windmill.system.ServiceStream
import works.windmill.system.SessionVault
import works.windmill.system.StreamedRequest
import works.windmill.system.StreamingNetwork

// The application as Android starts it, and what it ties together itself.
@RunWith(RobolectricTestRunner::class)
@Config(application = PlayedApplication::class)
@OptIn(ExperimentalTestApi::class, ExperimentalCoroutinesApi::class)
class WindmillApplicationTest {
    private val app = RuntimeEnvironment.getApplication() as PlayedApplication

    private fun ComposeUiTest.signIn() {
        app.signIn.typeCode("john@example.com", "123456")
        waitUntilSo { app.account.whose is Whose.Persons && app.account.progress == AccountProgress.Rests }
    }

    @Test
    fun `a newer app that a store hears of is asked for, but never over a workout`() = runEmptyComposeUiTest {
        val phone = Robolectric.buildActivity(MainActivity::class.java, Way.InGym(GymWay.Routines).intent(app)).setup()
        waitUntilSo { app.remembered.firstPage != null }
        signIn()
        waitUntilSo { app.signIn.update.isAsked }

        val started = app.scope.async {
            app.gym.readOnce()
            (checkNotNull(app.gym.gym?.workouts).work.store.start(routine = null) as Outcome.Made).workout
        }
        waitUntilSo { started.isCompleted }
        phone.newIntent(Way.InGym(GymWay.OpenWorkout(checkNotNull(app.gym.gym?.workouts?.open).id)).intent(app))
        waitUntilSo { app.gym.isWorkoutInFront }

        assertEquals(listOf(true, false), listOf(app.signIn.update.isNeeded, app.signIn.update.isAsked))

        phone.newIntent(Way.WriteTonight.intent(app))
        waitUntilSo { !app.gym.isWorkoutInFront }
        phone.close()
    }

    @Test
    fun `the way to keep a workout and the one to keep what Coach made each ask in their own words`() = runEmptyComposeUiTest {
        val phone = Robolectric.buildActivity(MainActivity::class.java).setup()
        app.gym.look()
        waitUntilSo { app.gym.gym?.coach != null }
        val gym = checkNotNull(app.gym.gym)

        val asked = listOf(gym.workouts?.onKeep, gym.coach?.onKeep).map { keep ->
            checkNotNull(keep).invoke()
            app.signIn.offer
        }
        assertEquals(listOf(SignInOffer.KeepLog, SignInOffer.KeepRoutines), asked)
        phone.close()
    }

    @Test
    fun `whoever declines to keep their pages is asked no more, and who only went elsewhere is`() = runEmptyComposeUiTest {
        app.journal.look()
        waitUntilSo { app.journal.open != null }
        checkNotNull(app.journal.open).writing.run {
            typed("Big task", composing = false)
            save()
        }
        waitUntilSo { app.journal.offersKeep }

        app.keepPages()
        app.signIn.standOn(Page.You)
        val looked = app.scope.async { app.journal.comeToToday() }
        waitUntilSo { looked.isCompleted }
        assertEquals(true, app.journal.offersKeep)

        app.keepPages()
        app.signIn.declineOffer()
        waitUntilSo { !app.journal.offersKeep }
    }

    // Until the accounts service has the doors for it (android.md §7.2).
    @Test
    fun `a build that keeps no key has nobody who asks Google's services or ours for one`() = runEmptyComposeUiTest {
        val phone = Robolectric.buildActivity(MainActivity::class.java).setup()
        waitUntilSo { app.remembered.firstPage != null }
        signIn()

        assertEquals(null, app.restoreKey)
        assertEquals(emptyList<String>(), app.services.asked.filter { "restore" in it })
        phone.close()
    }

    @Test
    @Config(application = KeyedApplication::class)
    fun `a build that keeps a key takes it to our service as its person signs in, and again as the network comes back`() = runEmptyComposeUiTest {
        fun timesTaken() = app.services.asked.count { it == "/v1/me/restore-key" }
        val phone = Robolectric.buildActivity(MainActivity::class.java).setup()
        waitUntilSo { app.remembered.firstPage != null }
        assertEquals(0, timesTaken())

        signIn()
        waitUntilSo { timesTaken() == 1 }
        waitForIdle()
        assertEquals(1, timesTaken())

        val listeners = shadowOf(app.getSystemService(ConnectivityManager::class.java)).networkCallbacks.toList()
        listeners.forEach { it.onAvailable(ShadowNetwork.newInstance(1)) }
        waitUntilSo { timesTaken() == 2 }
        phone.close()
    }

    @Test
    @Config(application = CopiedApplication::class)
    fun `a phone set up from another one asks for its key again each time the app comes back`() = runEmptyComposeUiTest {
        fun timesAsked() = checkNotNull(app as? CopiedApplication).timesAsked.get()
        val phone = Robolectric.buildActivity(MainActivity::class.java).setup()
        waitUntilSo { timesAsked() == 1 && app.restoreKey?.mayOpen == false }

        phone.pause().stop()
        waitForIdle()
        assertEquals(1, timesAsked())

        phone.restart().resume()
        waitUntilSo { timesAsked() == 2 }
        phone.close()
    }

    @Test
    fun `Android is told that the app is drawn once the room it opens in has what is kept there, and not its bar alone`() = runEmptyComposeUiTest {
        fun holdsContent(room: Room) = when (room) {
            Room.Journal -> app.journal.open != null
            Room.Gym -> app.gym.gym != null
            Room.Roadmap -> app.roadmap.roadmap != null
        }

        waitUntilSo { app.remembered.firstPage != null }
        val told = mutableListOf<Pair<Room, Boolean>>()
        for (room in Room.entries) {
            app.remembered.entered(room)
            val phone = Robolectric.buildActivity(MainActivity::class.java)
            phone.get().fullyDrawnReporter.addOnReportDrawnListener { told += room to holdsContent(room) }
            phone.setup()

            waitUntilSo { told.any { it.first == room } }
            phone.close()
        }

        assertEquals(Room.entries.map { it to true }, told)
    }

    private fun link(address: String) =
        Intent(Intent.ACTION_VIEW, Uri.parse(address)).addCategory(Intent.CATEGORY_BROWSABLE).setPackage(app.packageName)

    @Test
    fun `of the site's addresses the app opens Apple's way back and a shared roadmap's, by https alone`() {
        fun openers(address: String) =
            app.packageManager.queryIntentActivities(link(address).addCategory(Intent.CATEGORY_DEFAULT), PackageManager.GET_RESOLVED_FILTER)

        val named = openers("https://windmill.works/signin/apple?code=a").single()
        val filter = named.filter
        val paths = (0..<filter.countDataPaths()).map(filter::getDataPath).map { it.path to it.type }
        assertEquals(MainActivity::class.java.name, named.activityInfo.name)
        assertEquals(listOf("https"), (0..<filter.countDataSchemes()).map(filter::getDataScheme))
        assertEquals(listOf("windmill.works"), (0..<filter.countDataAuthorities()).map { filter.getDataAuthority(it).host })
        assertEquals(listOf("/signin/apple" to PATTERN_LITERAL, "/t/t_" to PATTERN_PREFIX), paths)

        val roadmap = "windmill.works/t/t_0123456789abcdef"
        val others = listOf(
            "https://windmill.works/", "https://windmill.works/signin/apple/other", "https://windmill.works/t/big",
            "https://windmill.works/app/roadmap#/app/t_0123456789abcdef", "https://windmill.works/#/gym/shared/big",
            "http://$roadmap", "https://www.$roadmap", "https://example.com/t/t_0123456789abcdef",
        )
        assertEquals(listOf("https://$roadmap"), (others + "https://$roadmap").filter { openers(it).isNotEmpty() })
    }

    // Apple's page over the activity, and what Android calls it by.
    private fun ComposeUiTest.walk(phone: ActivityController<MainActivity>): Int {
        app.signIn.continueWithApple(SignInOffer.PickUp)
        waitUntilSo { app.signIn.apple?.stand == AppleStand.Away(null) }

        return checkNotNull(shadowOf(phone.get()).nextStartedActivityForResult).requestCode
    }

    // The activity as Android makes it anew, after it took the last one away.
    private fun ActivityController<MainActivity>.madeAnew(intent: Intent): ActivityController<MainActivity> {
        val kept = Bundle()
        pause().stop().saveInstanceState(kept).destroy()
        return Robolectric.buildActivity(MainActivity::class.java, intent).setup(kept)
    }

    @Test
    fun `a link from Apple's page is heard once, whether it starts the activity or finds it there`() = runEmptyComposeUiTest {
        val apple = checkNotNull(app.signIn.apple)
        val back = link("https://windmill.works/signin/apple?code=${"a".repeat(43)}")
        val dying = Robolectric.buildActivity(MainActivity::class.java).setup()
        walk(dying)
        dying.pause().stop().destroy()

        val phone = Robolectric.buildActivity(MainActivity::class.java, back).setup()
        waitUntilSo { apple.stand is AppleStand.AsksWhose }
        app.signIn.leaveDoors()
        walk(phone)

        val again = phone.madeAnew(back)
        waitUntilSo { app.remembered.firstPage != null }
        waitForIdle()
        assertEquals(AppleStand.Away(null), apple.stand)

        again.newIntent(back)
        waitUntilSo { apple.stand is AppleStand.AsksWhose }
        waitForIdle()
        assertEquals(2 to Page.Introduction, app.services.applesAsked to app.signIn.standing)
        again.close()
    }

    @Test
    fun `an activity made anew is handed the link that a browser's tab brought to the one before it`() = runEmptyComposeUiTest {
        val phone = Robolectric.buildActivity(MainActivity::class.java).setup()
        val request = walk(phone)
        val again = phone.madeAnew(Intent(Intent.ACTION_MAIN))

        val answer = Intent().setData(Uri.parse("https://windmill.works/signin/apple?code=${"a".repeat(43)}"))
        again.get().activityResultRegistry.dispatchResult(request, Activity.RESULT_OK, answer)
        waitUntilSo { app.signIn.apple?.stand is AppleStand.AsksWhose }
        assertEquals(1, app.services.applesAsked)
        again.close()
    }

    @Test
    @Config(application = BrokenGymApplication::class)
    fun `a sign-in that a shut store held up stands until its person's word, though the app comes back to a store that opens`() =
        runEmptyComposeUiTest {
            val unread = "Couldn’t read the account. Your work stays on this phone. Try again."
            fun isAsked() = onAllNodes(hasText(unread)).fetchSemanticsNodes().isNotEmpty()

            val phone = Robolectric.buildActivity(MainActivity::class.java).setup()
            waitUntilSo { app.remembered.firstPage != null }
            app.signIn.typeCode("john@example.com", "123456")
            waitUntilSo { isAsked() }

            phone.pause().stop()
            checkNotNull(app as? BrokenGymApplication).gymFile.delete()
            phone.restart().resume()
            waitForIdle()
            assertEquals(AccountProgress.Shut(listOf(StoreOnPhone.GYM)), app.account.progress)
            assertEquals(true, isAsked())

            onNode(hasText("Try again") and hasClickAction()).performClick()
            waitUntilSo { app.account.whose is Whose.Persons && app.account.progress == AccountProgress.Rests }
            waitUntilSo { !isAsked() }
            phone.close()
        }

    @Test
    fun `whoever leaves takes along what they typed for Coach, the photo they took for it and what was read of their plan`() = runEmptyComposeUiTest {
        val phone = Robolectric.buildActivity(MainActivity::class.java, Way.InGym(GymWay.Routines).intent(app)).setup()
        waitUntilSo { app.remembered.firstPage != null }
        signIn()
        val photo = File(app.cacheDir, "taken-photos/photo.jpg")
        photo.parentFile?.mkdirs()
        photo.writeText("A bar.")

        val typed = app.scope.async {
            app.gym.readOnce()
            checkNotNull(app.gym.gym?.coach).talk.question(FieldKey())
        }
        val john = checkNotNull(app.account.person)
        val plan = app.scope.async { app.plans.read(john) }
        waitUntilSo { typed.isCompleted && plan.isCompleted }
        assertNotEquals(KnownPlan.Loading, app.plans.known(john))

        val leaving = app.scope.async { app.account.askToLeave("John Doe") }
        waitUntilSo { leaving.isCompleted || app.account.progress is AccountProgress.AsksToLeave }
        app.account.answer(LeaveAnswer.DISCARD)
        waitUntilSo { app.account.whose == Whose.Phones && !app.account.hasLeft }
        waitUntilSo { !photo.exists() }
        assertEquals(KnownPlan.Loading, app.plans.known(john))
        assertEquals(null, checkNotNull(app.gym.gym?.coach).talk.begunQuestion(FieldKey()))
        phone.close()
    }

    // The gym's room takes nothing until it opens for Coach, so this asks what its field asks.
    private fun ComposeUiTest.openField() {
        app.scope.launch {
            app.gym.readOnce()
            coach.talk.question(FieldKey()).keepAsTyped()
        }
        waitUntilSo { app.gym.gym?.coach?.talk?.begunQuestion(FieldKey())?.stands == TypedQuestion.Stands.Here }
    }

    private fun ComposeUiTest.ask(question: String? = null) {
        openField()
        if (question != null) field?.words?.setTextAndPlaceCursorAtEnd(question)
        coach.talk.send(FieldKey(), conversation = null, checkNotNull(coach.calls.onSend))
    }

    private val coach get() = checkNotNull(app.gym.gym?.coach)

    private val field get() = coach.talk.begunQuestion(FieldKey())

    @Test
    fun `the first question waits for the word about the AI service, and goes on by itself once that is given`() = runEmptyComposeUiTest {
        val phone = Robolectric.buildActivity(MainActivity::class.java, Way.InGym(GymWay.Routines).intent(app)).setup()
        waitUntilSo { app.remembered.firstPage != null && app.account.whose == Whose.Phones }

        ask("Big task")
        tap("Not now")
        waitUntilSo { app.gymCoach.consent == null }
        waitUntilSo { field?.stands == TypedQuestion.Stands.Here }
        assertEquals("Big task" to null, field?.words?.text?.toString() to coach.calls.refusal)

        ask()
        tap("Turn on")
        waitUntilSo { app.services.openStreams == 1 }
        waitUntilSo { coach.calls.awaited?.conversation != null }
        val begun = checkNotNull(coach.calls.awaited?.conversation)
        waitUntilSo { field?.words?.text?.isEmpty() == true }

        var shown: Message<GymPart>? = null
        app.scope.launch { shown = coach.talks.conversation(begun)?.window(0, 1)?.single() }
        waitUntilSo { shown != null }
        assertEquals("Big task", (shown as Message.Question).text)
        phone.close()
    }

    @Test
    fun `an answer is reported by whoever reads it, with their session where they have one`() = runEmptyComposeUiTest {
        val phone = Robolectric.buildActivity(MainActivity::class.java, Way.InGym(GymWay.Routines).intent(app)).setup()
        waitUntilSo { app.remembered.firstPage != null && app.account.whose == Whose.Phones }
        ask("Big task")
        tap("Turn on")
        waitUntilSo { coach.calls.awaited?.conversation != null }
        val begun = checkNotNull(coach.calls.awaited?.conversation)

        var answer: String? = null
        app.scope.launch { answer = coach.talks.conversation(begun)?.window(0, 2)?.last()?.id }
        waitUntilSo { answer != null }

        fun report(words: String, person: Person? = null, of: String? = answer): ReportTrouble? {
            val seat = CoachSeat(person, isChanging = false, isOffline = false, onSignIn = {}, onUpdate = {})
            val sent = app.scope.async { checkNotNull(app.gymCoach.calls(seat).onReport)(AnswerReport(begun, checkNotNull(of), words)) }
            waitUntilSo { sent.isCompleted }
            return sent.getCompleted()
        }
        assertEquals(null, report("It adds up wrong."))
        assertEquals(ReportTrouble.NotTaken, report("", of = "an answer that is gone"))
        app.services.ofReport = 503
        assertEquals(ReportTrouble.NotTaken, report(""))
        app.services.ofReport = null
        assertEquals(ReportTrouble.NoConnection, report(""))

        // This service lets nobody join what the phone has kept, and by then their session lies on it.
        app.signIn.typeCode("john@example.com", "123456")
        waitUntilSo { app.account.progress is AccountProgress.Waits }
        app.services.ofReport = 202
        assertEquals(null, report("", Person("John Doe", "John", "john@example.com", isPaused = false)))

        val wordless = """{"context":"coach-answer","message":"Question:\nBig task\n\nAnswer:\n"}"""
        val reports = listOf(
            """{"context":"coach-answer","message":"What is wrong:\nIt adds up wrong.\n\nQuestion:\nBig task\n\nAnswer:\n"} by null""",
            "$wordless by null",
            "$wordless by null",
            "$wordless by session of John Doe",
        )
        assertEquals(reports, app.services.reports)
        phone.close()
    }

    // This service never sends the log of an account. The field is opened signed out, as whoever comes to Coach first opens it.
    @Test
    fun `a question before the log has arrived stays in its field with the reason, and whoever comes next does not read it`() = runEmptyComposeUiTest {
        val phone = Robolectric.buildActivity(MainActivity::class.java, Way.InGym(GymWay.Routines).intent(app)).setup()
        waitUntilSo { app.remembered.firstPage != null && app.account.whose == Whose.Phones }
        openField()
        signIn()

        ask("Big task")
        tap("Turn on")
        waitUntilSo { coach.calls.refusal != null }
        assertEquals(CoachRefusal(CoachRefusal.Why.StillArriving), coach.calls.refusal)
        assertEquals("Big task", field?.words?.text?.toString())

        // As where the account has changed before the turn has said how it ended.
        val nextSeat = CoachSeat(person = null, isChanging = false, isOffline = false, onSignIn = {}, onUpdate = {})
        assertEquals(null, app.gymCoach.calls(nextSeat).refusal)

        val leaving = app.scope.async { app.account.askToLeave("John Doe") }
        waitUntilSo { leaving.isCompleted || app.account.progress is AccountProgress.AsksToLeave }
        app.account.answer(LeaveAnswer.DISCARD)
        waitUntilSo { app.account.whose == Whose.Phones && coach.calls.refusal == null }
        phone.close()
    }

    @Test
    fun `a question asks Android for a job, which holds on through a stop of its own and ends with the turn`() = runEmptyComposeUiTest {
        val phone = Robolectric.buildActivity(MainActivity::class.java, Way.InGym(GymWay.Routines).intent(app)).setup()
        waitUntilSo { app.remembered.firstPage != null }
        signIn()
        val jobs = app.getSystemService(JobScheduler::class.java)
        assertEquals(null, jobs.getPendingJob(WorkBehind.NUMBER))

        var isSent = false
        app.scope.launch {
            app.aiAnswers.turn(AiFeature.COACH, isOn = true)
            app.coachTurns.finish()
            app.chat.typeQuestion("Big task")
            isSent = app.coachTurns.ask(FieldKey()) { device, account -> app.chat.ask(device, account) } != null
        }
        waitUntilSo { isSent && app.services.openStreams == 1 }
        val asked = checkNotNull(jobs.getPendingJob(WorkBehind.NUMBER))
        assertEquals(true, asked.isExpedited)
        assertEquals(BehindService::class.java.name, asked.service.className)
        val service = app.packageManager.getServiceInfo(asked.service, 0)
        assertEquals("android.permission.BIND_JOB_SERVICE", service.permission)

        var finished = 0
        app.behind.begin { finished += 1 }
        waitForIdle()
        assertEquals(true, app.behind.halt())
        assertEquals(false, app.behind.halt())
        assertEquals(1, app.services.openStreams)
        app.behind.begin { finished += 1 }

        val leaving = app.scope.async { app.account.askToLeave("John Doe") }
        waitUntilSo { leaving.isCompleted || app.account.progress is AccountProgress.AsksToLeave }
        app.account.answer(LeaveAnswer.DISCARD)
        waitUntilSo { finished == 1 && app.coachTurns.running == null }
        assertEquals(0, app.services.openStreams)
        phone.close()
    }

    @Test
    fun `a phone without Google's services is told what Google's door needs, by Android's own word for it`() = runEmptyComposeUiTest {
        val phone = Robolectric.buildActivity(MainActivity::class.java).setup()
        // Android has a service of its own for such sheets where Google's are.
        Shadow.extract<ShadowContextImpl>(phone.get().baseContext).removeSystemService(Context.CREDENTIAL_SERVICE)
        app.signIn.continueWithGoogle()

        waitUntilSo { !app.signIn.isFinishing }
        assertEquals(SignInRefusal.GoogleNeedsAccount, app.signIn.doorRefusal)
        phone.close()
    }

    private fun withStores(test: ComposeUiTest.(Network) -> Unit) = runEmptyComposeUiTest {
        ServicesOnLoopback(emptyList()).use { services ->
            val stores = PlainNetwork(services.origin, lostAnswers = 0)
            app.services.stores = stores
            test(stores)
        }
    }

    private fun ComposeUiTest.goToRoadmaps() {
        waitUntilSo { app.remembered.firstPage != null }
        tap("Skip")
        tap("Roadmap")
    }

    private fun ComposeUiTest.shareFirstRoadmap() {
        tap("New roadmap")
        type("Big plan")
        tap("Create")
        waitUntilSo { shows("0 of 1 done") }

        // The first step has the roadmap's name too, and stands under the title.
        tapTopmost("Big plan")
        tap("Share")
        waitUntilSo { shows("Sign in to share a roadmap.") }
    }

    private fun ComposeUiTest.signInByEmail(door: String = "Sign in") {
        tap(door)
        tap("Continue with email")
        type("john@example.com")
        tap("Send code")
        waitUntilSo { shows("Sent to john@example.com") }
    }

    // What they leave stays with the account.
    private fun ComposeUiTest.leave() {
        val leaving = app.scope.async { app.account.askToLeave("John Doe") }
        waitUntilSo { leaving.isCompleted || app.account.progress is AccountProgress.AsksToLeave }
        if (!leaving.isCompleted) app.account.answer(LeaveAnswer.KEEP)
        waitUntilSo { leaving.isCompleted && shows("Where to start?") }
    }

    @Test
    fun `whoever gives up a sign-in that sharing led to finds the sheet as it was, and who comes out elsewhere finds none`() =
        withStores {
            val phone = Robolectric.buildActivity(MainActivity::class.java).setup()
            goToRoadmaps()
            shareFirstRoadmap()

            tap("Sign in")
            waitUntilSo { shows("Sign in to share this roadmap.") }
            waitUntilSo { !shows("Public link") }
            runOnIdle { ShadowDialog.getLatestDialog().onBackPressed() }
            waitUntilSo { shows("Public link") }

            // An account that holds no roadmap takes this one without a question. The next one is asked about.
            signInByEmail()
            type("123456")
            waitUntilSo { shows("Only you can view this roadmap.") }
            leave()
            tap("Roadmap")
            shareFirstRoadmap()

            signInByEmail()
            type("123456")
            waitUntilSo { shows("Add to your account?") }
            assertEquals(false, shows("Public link"))
            tap("Cancel sign-in")
            waitUntilSo { shows("Sign in to share a roadmap.") }

            signInByEmail()
            phone.newIntent(Way.WriteTonight.intent(app))
            waitUntilSo { !shows("Sent to john@example.com") }
            assertEquals(null, app.roadmap.roadmap?.work?.sharing)
            phone.close()
        }

    @Test
    fun `whoever signs in again to share a roadmap goes on with it where they were`() = withStores { stores ->
        val phone = Robolectric.buildActivity(MainActivity::class.java).setup()
        goToRoadmaps()
        shareFirstRoadmap()
        signInByEmail()
        type("123456")
        waitUntilSo { shows("Only you can view this roadmap.") }

        app.services.ofStores = 401
        app.services.stores = null
        tap("Public link")
        waitUntilSo { shows("Sign in to share a roadmap.") }
        assertEquals(true, app.account.person?.isPaused)

        app.services.stores = stores
        signInByEmail()
        assertEquals(SignInOffer.Again, app.signIn.offer)
        type("123456")
        waitUntilSo { shows("Anyone with this link can view and fork this roadmap, and it can appear in the public gallery.") }
        phone.close()
    }

    @Test
    fun `whoever has no account signs in to share a workout and goes on with it, and who comes out elsewhere finds no sheet`() = withStores {
        val phone = Robolectric.buildActivity(MainActivity::class.java).setup()
        waitUntilSo { app.remembered.firstPage != null }
        var isTrained = false
        app.scope.launch {
            app.gym.readOnce()
            val gym = checkNotNull(app.gym.gym)
            val rack = checkNotNull(gym.workouts).work.store
            val workout = (rack.start(routine = null) as Outcome.Made).workout

            rack.add(workout, checkNotNull(gym.program.movement("back-squat")), isNew = false)
            rack.log(workout, NewSet("back-squat", 1, Lift(100.0, 5)), movesOn = false)
            isTrained = rack.finish(workout) == Outcome.Made(workout)
        }
        waitUntilSo { isTrained }

        tap("Skip")
        tap("Gym")
        tap("The log")
        tap("Free workout")
        tap("Share this workout")
        signInByEmail("Sign in to share")
        phone.newIntent(Way.WriteTonight.intent(app))
        waitUntilSo { !shows("Sent to john@example.com") }
        assertEquals(null, app.gym.gym?.logs?.sharing?.shared)

        phone.newIntent(Way.InGym(GymWay.Routines).intent(app))
        tap("The log")
        tap("Free workout")
        tap("Share this workout")
        signInByEmail("Sign in to share")
        type("123456")
        tap("Get a link")
        waitUntilSo { shows("The link is live") }
        phone.close()
    }

    @Test
    fun `whoever leaves takes along the question that Coach has not answered yet`() = runEmptyComposeUiTest {
        val phone = Robolectric.buildActivity(MainActivity::class.java, Way.InGym(GymWay.Routines).intent(app)).setup()
        waitUntilSo { app.remembered.firstPage != null }
        signIn()

        val question = app.scope.async {
            app.aiAnswers.turn(AiFeature.COACH, isOn = true)
            val usage = PassUse("John Doe", "gym-coach", 1uL)
            val call = app.aiLine.begin(usage, AiFeature.COACH, "gym-coach", """{"question":"Big task"}""")
            app.aiLine.carry(checkNotNull(call)) { }
        }
        waitUntilSo { app.services.openStreams == 1 }

        val leaving = app.scope.async { app.account.askToLeave("John Doe") }
        waitUntilSo { leaving.isCompleted || app.account.progress is AccountProgress.AsksToLeave }
        app.account.answer(LeaveAnswer.DISCARD)
        waitUntilSo { app.account.whose == Whose.Phones && question.isCompleted }
        assertEquals(0, app.services.openStreams)
        phone.close()
    }
}

// Its services sign anybody in, begin an answer that they never end, and take only a newer app for the rest.
open class PlayedApplication(val services: NewerServices = NewerServices()) :
    WindmillApplication(services, services, NobodyListens, NoSeal, zoneTables = "/usr/share/zoneinfo") {
    val chat by lazy { ProbeCoach(filesDir.path) }

    override fun offersApple() = true

    override fun googleClient() = "our-service"

    override fun coaches() = super.coaches() + ProductCoach(chat::takeUp)

    class NewerServices : Network, StreamingNetwork {
        @Volatile var openStreams = 0
            private set

        // Its answer to a report, or none.
        @Volatile var ofReport: Int? = 202

        // Its answer to a store that would sync, or the services that take what it sends.
        @Volatile var ofStores = 426
        @Volatile var stores: Network? = null
        val reports = CopyOnWriteArrayList<String>()
        val asked = CopyOnWriteArrayList<String>()

        @Volatile var applesAsked = 0
            private set

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            val opened = """{"user":{"id":"John Doe","email":"john@example.com","name":"John"},"session":"session of John Doe"}"""
            asked += request.path

            if (request.path.startsWith("/gym/v1/sessions/")) {
                return ServiceAnswer(200, """{"token":"link","url":"https://windmill.works/#/gym/shared/link","expiresAt":3000}""".toByteArray())
            }

            return when (request.path) {
                "/v1/auth/verify-code" -> ServiceAnswer(200, opened.toByteArray())
                "/v1/auth/apple/browser" -> {
                    applesAsked += 1
                    ServiceAnswer(200, """{"appleTicket":"a-ticket","expiresAt":900000}""".toByteArray())
                }
                "/v1/auth/google/nonce" -> ServiceAnswer(201, """{"nonce":"first-nonce"}""".toByteArray())
                "/v1/ai/installations" ->
                    ServiceAnswer(201, """{"allowance":null,"bound":false,"credential":"${"i".repeat(43)}"}""".toByteArray())
                "/v1/ai/passes" -> ServiceAnswer(200, """{"expiresIn":600000,"pass":"first-pass"}""".toByteArray())
                "/v1/auth/logout" -> ServiceAnswer(204, ByteArray(0))
                "/v1/feedback" -> {
                    reports += "${request.body} by ${request.credential?.token}"
                    ofReport?.let { ServiceAnswer(it, """{"ok":true}""".toByteArray()) }
                }
                "/v1/auth/magic-link" -> ServiceAnswer(200, ByteArray(0))
                "/v1/me/restore-key" -> null
                "/v1/auth/restore/challenge" -> ServiceAnswer(201, """{"challenge":"first-words"}""".toByteArray())
                else -> stores?.takeIf { "/v1/sync/" in request.path }?.send(request) ?: ServiceAnswer(ofStores, """{"error":"upgrade-required"}""".toByteArray())
            }
        }

        override suspend fun <Made> stream(request: StreamedRequest, read: suspend (ServiceStream) -> Made): Made {
            openStreams += 1
            try {
                return read(SilentStream)
            } finally {
                openStreams -= 1
            }
        }

        override suspend fun open(path: String, credential: Credential): ServiceSocket? = null
    }

    private object SilentStream : ServiceStream {
        override val status = 200
        override val contentType = "text/event-stream"

        override suspend fun next(): ByteArray? = awaitCancellation()
    }

    object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }
}

// Its gym does not open from the start, for as long as the file is there.
class BrokenGymApplication : PlayedApplication() {
    val gymFile get() = File(filesDir, "stores/gym/gym.db")

    override fun onCreate() {
        gymFile.parentFile?.mkdirs()
        gymFile.writeText("Original entity ".repeat(100))
        super.onCreate()
    }
}

// Google's services make a key there, which reaches no service of ours.
open class KeyedApplication : PlayedApplication() {
    val timesAsked = AtomicInteger()

    override fun phoneKeys(): PhoneKeys = object : PhoneKeys {
        override suspend fun make(request: String) = MadeKey("""{"id":"key 1","response":{}}""", isInCloud = true)

        override suspend fun sign(request: String): KeySigning {
            timesAsked.incrementAndGet()
            return KeySigning.NotYet
        }

        override suspend fun forget() = true
    }
}

// What Android copied from a phone that kept John Doe's key stands there from the start.
class CopiedApplication : KeyedApplication() {
    override fun onCreate() {
        val old = File(cacheDir, "old phone").apply { mkdirs() }
        runBlocking {
            val phone = phoneDevice(old)
            val vault = SessionVault({ File(old, "sessions") }, NoSeal) { }
            val account = AccountKeeper(phone, services, vault, { }, { }, BrokenStores(phone, { }, this), { }, { }, this)
            check(account.signIn(OpenedSession("John Doe", Credential("session of John Doe"), "John", "john@example.com")))
            phone.Lane().ask { it.hearKeyKept((it.keyTask(listOf("John Doe")).task as KeyTask.Makes).making, status = 204u) }
            coroutineContext.job.cancelChildren()
        }

        File(old, "backed_up").copyRecursively(filesDir)
        super.onCreate()
    }
}
