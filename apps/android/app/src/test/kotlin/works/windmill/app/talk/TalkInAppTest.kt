package works.windmill.app.talk

import android.app.job.JobScheduler
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isEnabled
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.v2.runEmptyComposeUiTest
import java.util.TimeZone
import java.util.concurrent.CopyOnWriteArrayList
import kotlinx.coroutines.async
import kotlinx.coroutines.launch
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.android.controller.ActivityController
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowLog
import works.windmill.app.MainActivity
import works.windmill.app.Page
import works.windmill.app.WindmillApplication
import works.windmill.app.account.Whose
import works.windmill.app.behind.WorkBehind
import works.windmill.app.pageField
import works.windmill.app.syncing.PlainNetwork
import works.windmill.app.syncing.ServicesOnLoopback
import works.windmill.core.AccountProgress
import works.windmill.core.LeaveAnswer
import works.windmill.core.TalkFeel
import works.windmill.journal.talk.TalkDoor
import works.windmill.pictures.press
import works.windmill.pictures.waitFor
import works.windmill.pictures.waitUntilSo
import works.windmill.shell.Room
import works.windmill.shell.SignInOffer
import works.windmill.system.Seal
import works.windmill.system.ServiceStream
import works.windmill.system.StreamedRequest
import works.windmill.system.StreamingNetwork

// What the application itself does for Talk: it ends a take as its person leaves the app or the account, and stays at work until the last words are here.
@RunWith(RobolectricTestRunner::class)
@Config(application = TalkingApplication::class)
@OptIn(ExperimentalTestApi::class)
class TalkInAppTest {
    private val app = RuntimeEnvironment.getApplication() as TalkingApplication
    private val talk = app.journalTalk
    private val service get() = app.service

    private fun isAskedForBehind() = app.getSystemService(JobScheduler::class.java).getPendingJob(WorkBehind.NUMBER) != null

    // All that the app keeps beside the rooms' own stores, what it has to tell of itself included.
    private fun phoneFile(): String {
        val files = app.dataDir.walk().filter { it.name.startsWith("phone.db") }

        return files.joinToString("") { it.readText(Charsets.ISO_8859_1) }
    }

    private fun ComposeUiTest.listen(takes: Int) {
        talk.press()
        waitUntilSo { service.doors.size == takes }
        service.doors.last().starts()
        waitUntilSo { app.heard.isOpen.value }
    }

    private fun ComposeUiTest.signOut() {
        val leaving = app.scope.async { app.account.askToLeave("John Doe") }
        waitUntilSo { leaving.isCompleted || app.account.progress is AccountProgress.AsksToLeave }
        app.account.answer(LeaveAnswer.DISCARD)
        waitUntilSo { app.account.whose == Whose.Phones && leaving.isCompleted }
    }

    // Whoever presses Talk on a new phone is asked to sign in first.
    private fun ComposeUiTest.pressSignedOut(): ActivityController<MainActivity> {
        waitUntilSo { app.remembered.firstPage != null }
        app.remembered.entered(Room.Journal)
        val phone = Robolectric.buildActivity(MainActivity::class.java).setup()
        waitFor(hasText("Leave off"))
        press(hasText("Leave off"))

        val key = hasContentDescription("Talk. Writes what you say on today’s page.") and isEnabled()
        waitFor(key)
        onNode(key).performClick()
        waitFor(hasText("Talk is part of Windmill One."))
        assertEquals(0, service.doors.size)
        return phone
    }

    @Test
    fun `a take ends as its person leaves the app, and its words still come`() = runEmptyComposeUiTest {
        val phone = Robolectric.buildActivity(MainActivity::class.java).setup()
        app.signIn.typeCode("john@example.com", "123456")
        waitUntilSo { app.account.whose is Whose.Persons && app.account.progress == AccountProgress.Rests }
        waitUntilSo { app.aiAnswers.answers?.isTalkOn == true }

        app.journal.look()
        waitUntilSo { app.journal.open != null }
        app.journal.open?.writing?.typed("Small task", composing = false)

        listen(takes = 1)
        val first = service.doors.last()
        app.scope.async { app.heard.hears(1) }
        waitUntilSo { first.given.size == 1 }
        phone.pause().stop()
        waitUntilSo { !app.heard.isOpen.value && first.given.last() == "end" }
        assertEquals(listOf("sound 1", "end") to true, first.given to isAskedForBehind())

        first.completes("Big task")
        waitUntilSo { !isAskedForBehind() }
        phone.restart().resume()
        waitUntilSo { app.journal.open?.writing?.given?.words == "Small task\n\nBig task" }
        waitUntilSo { "journal_talk_ended" in phoneFile() }
        val printed = ShadowLog.getLogs().map { "${it.msg} ${it.throwable}" } + phoneFile()
        assertEquals(false, printed.any { "Big task" in it })
        phone.close()
    }

    // No room is open, which would end the take as it is left.
    @Test
    fun `whoever signs out is heard no more, and nothing more of theirs goes out`() = runEmptyComposeUiTest {
        waitUntilSo { app.remembered.firstPage != null }
        app.signIn.typeCode("john@example.com", "123456")
        waitUntilSo { app.aiAnswers.answers?.isTalkOn == true }
        app.journal.look()
        waitUntilSo { app.journal.open != null }

        listen(takes = 1)
        signOut()
        waitUntilSo { !app.heard.isOpen.value && service.doors.single().isClosed.value }
    }

    @Test
    fun `a press with nobody signed in asks them in, and goes on by itself once they are`() = runEmptyComposeUiTest {
        val phone = pressSignedOut()

        app.signIn.typeCode("john@example.com", "123456")
        waitUntilSo { service.doors.size == 1 }
        assertEquals(false, talk.goesOn)
        service.doors.last().starts()
        waitUntilSo { app.heard.isOpen.value }
        waitFor(hasContentDescription("Stop"))

        onNode(hasContentDescription("Stop")).performClick()
        waitUntilSo { !app.heard.isOpen.value && service.doors.last().given.last() == "end" }
        service.doors.last().completes("Big task")
        waitUntilSo { app.journal.open?.writing?.given?.words == "Big task" }
        phone.close()
    }

    // No room is open, which would ask for the press at once or let go of it.
    @Test
    fun `a press that asked its person in is not owed to them once they gave that up, though they sign in later`() = runEmptyComposeUiTest {
        waitUntilSo { app.remembered.firstPage != null }

        for (givesUp in listOf({ app.signIn.declineOffer() }, { app.signIn.standOn(Page.You) })) {
            talk.open(TalkDoor.SignIn)
            givesUp()
            app.signIn.typeCode("john@example.com", "123456")
            waitUntilSo { app.signIn.reached != null && !app.aiAnswers.isReading }
            assertEquals(false, talk.goesOn)
            app.signIn.follow()

            signOut()
        }
    }

    @Test
    fun `a press is owed to who was led in once their answers are here, until its room is left or they are signed out`() = runEmptyComposeUiTest {
        waitUntilSo { app.remembered.firstPage != null }

        for (isOver in listOf({ talk.end() }, { signOut() })) {
            app.signIn.standOn(Page.InRoom(Room.Journal))
            talk.open(TalkDoor.SignIn)
            assertEquals(SignInOffer.Talk, app.signIn.offer)
            service.slows(true)
            app.signIn.typeCode("john@example.com", "123456")
            waitUntilSo { app.signIn.reached != null && app.account.progress == AccountProgress.Rests && app.aiAnswers.isReading }
            assertEquals(false, talk.goesOn)

            service.slows(false)
            waitUntilSo { talk.goesOn }
            app.signIn.follow()

            isOver()
            waitUntilSo { app.account.progress == AccountProgress.Rests && !app.aiAnswers.isReading }
            assertEquals(false, talk.goesOn)
            if (app.account.whose is Whose.Persons) signOut()
        }
    }

    @Test
    fun `whoever is signed in already is asked to sign in again`() = runEmptyComposeUiTest {
        app.signIn.typeCode("john@example.com", "123456")
        waitUntilSo { app.account.whose is Whose.Persons }

        talk.open(TalkDoor.SignIn)
        assertEquals(SignInOffer.Again, app.signIn.offer)
    }

    @Test
    fun `a press leaves the page of a day that is over for today's`() = runEmptyComposeUiTest {
        val here = TimeZone.getDefault()
        try {
            TimeZone.setDefault(TimeZone.getTimeZone("Pacific/Pago_Pago"))
            app.journal.look()
            waitUntilSo { app.journal.open != null }
            val writing = checkNotNull(app.journal.open).writing
            val over = writing.given.day

            // The clocks there are twenty-five hours ahead.
            TimeZone.setDefault(TimeZone.getTimeZone("Pacific/Kiritimati"))
            talk.press()
            waitUntilSo { writing.given.day > over }
        } finally {
            TimeZone.setDefault(here)
        }
    }

    @Test
    fun `a press that still waits is lost as its person leaves the app, and nothing listens by itself once they are back`() = runEmptyComposeUiTest {
        val phone = pressSignedOut()
        val felt = CopyOnWriteArrayList<TalkFeel>()
        app.scope.launch { talk.feels.collect(felt::add) }

        service.slows(true)
        app.signIn.typeCode("john@example.com", "123456")
        waitUntilSo { app.account.progress == AccountProgress.Rests && !app.signIn.isOffering && app.aiAnswers.isReading }

        phone.pause().stop()
        service.slows(false)
        waitUntilSo { app.aiAnswers.answers?.isTalkOn == true }
        phone.restart().resume()
        waitUntilSo { app.account.progress == AccountProgress.Rests && !app.aiAnswers.isReading }
        assertEquals(Triple(false, 0, false), Triple(talk.goesOn, service.doors.size, app.heard.isOpen.value))
        waitForIdle()

        // This one waits for what was typed to be kept, and the lock is told after it.
        val page = checkNotNull(phone.get().pageField())
        page.setText("Small task")
        talk.press()
        talk.leaveFront()
        talk.locked()
        waitUntilSo { TalkFeel.LOCKED in felt }
        assertEquals("Small task", app.journal.open?.writing?.given?.words)

        page.setText("Small task again")
        talk.press()
        talk.leaveFront()

        // A hand feels whatever comes of a press, so none of the three came to anything, also as the next one follows at once.
        listen(takes = 1)
        waitUntilSo { TalkFeel.MICROPHONE_OPENED in felt }
        assertEquals(listOf(TalkFeel.LOCKED, TalkFeel.PRESSED, TalkFeel.MICROPHONE_OPENED), felt)
        phone.close()
    }
}

class TalkingApplication private constructor(val service: PlayedTalk) :
    WindmillApplication(service, NoStreams, service, NoSeal, zoneTables = "/usr/share/zoneinfo") {
    constructor() : this(PlayedTalk(PlainNetwork(ServicesOnLoopback(emptyList()).origin, lostAnswers = 0)))

    lateinit var heard: PlayedMicrophone
        private set

    // Asked while the app is still being made.
    override fun microphone() = PlayedMicrophone().also { heard = it }

    private object NoStreams : StreamingNetwork {
        override suspend fun <Made> stream(request: StreamedRequest, read: suspend (ServiceStream) -> Made): Made? = null
    }

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }
}
