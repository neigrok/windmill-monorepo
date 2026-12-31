package works.windmill.app.account

import android.app.Activity
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.net.Uri
import android.os.SystemClock
import android.provider.MediaStore
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasAnyAncestor
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isDialog
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performImeAction
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.v2.runEmptyComposeUiTest
import androidx.core.content.IntentCompat
import java.io.File
import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowActivity
import works.windmill.app.ArrivalKeeper
import works.windmill.app.BrokenStores
import works.windmill.app.GymKeeper
import works.windmill.app.JournalKeeper
import works.windmill.app.KeptJournal
import works.windmill.app.LibraryRules
import works.windmill.app.LibraryWorkoutRules
import works.windmill.app.NoEchoes
import works.windmill.app.NoTraining
import works.windmill.app.NothingOutside
import works.windmill.app.Page
import works.windmill.app.Pages
import works.windmill.app.StoredArrival
import works.windmill.app.StoredGym
import works.windmill.app.StoredGymCoach
import works.windmill.app.StoredJournal
import works.windmill.app.UpdateKeeper
import works.windmill.app.Windmill
import works.windmill.app.libraryWeights
import works.windmill.app.phoneDevice
import works.windmill.app.remembersNothing
import works.windmill.app.sharesNothing
import works.windmill.app.syncing.Driver
import works.windmill.coach.FieldKey
import works.windmill.coach.field.TakenPhotoProvider
import works.windmill.coach.field.TypedPhoto
import works.windmill.coach.field.TypedQuestion
import works.windmill.core.AccountAction
import works.windmill.core.AccountProgress
import works.windmill.core.AccountScreen
import works.windmill.core.AppEvent
import works.windmill.core.AppleWish
import works.windmill.core.Heard
import works.windmill.core.LeaveAnswer
import works.windmill.core.Provider
import works.windmill.core.SignInDoor
import works.windmill.core.SignInOutcome
import works.windmill.core.StoreOnPhone
import works.windmill.core.UpdateStep
import works.windmill.core.UpdateTrigger
import works.windmill.gym.GymRoom
import works.windmill.journal.LookingBack
import works.windmill.pictures.waitUntilSo
import works.windmill.roadmap.RoadmapRoom
import works.windmill.shell.Room
import works.windmill.shell.SignInOffer
import works.windmill.shell.SignInRefusal
import works.windmill.system.BrowserWalk
import works.windmill.system.Credential
import works.windmill.system.GoogleAnswer
import works.windmill.system.Holding
import works.windmill.system.Network
import works.windmill.system.Seal
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest
import works.windmill.system.ServiceSocket
import works.windmill.system.SessionVault

// The way in as a person goes it, over the app's own stores.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class SignInTest {
    @get:Rule
    val folder = TemporaryFolder()

    // Knows one code. The products' services do not answer.
    private class Server : Network {
        val asked = mutableListOf<String>()

        // Until when an answer to a code stays out.
        var answersAt: Job? = null
        var isThere = true

        // How the account of John Doe says that it is opened.
        var methods = EMAIL_ALONE

        // What Apple's door answers next, the last one again and again.
        var apples = listOf(ServiceAnswer(200, """{"appleTicket":"a-ticket","expiresAt":900000}""".toByteArray()))

        // What Google's door answers, and until when its answer stays out.
        var googles = ServiceAnswer(200, OPENED.toByteArray())
        var googleAnswersAt: Job? = null

        // The doors that take only a newer app.
        var isAhead: (String) -> Boolean = { false }

        override suspend fun send(request: ServiceRequest): ServiceAnswer? {
            if (!isThere) return null
            if (isAhead(request.path)) return ServiceAnswer(426, """{"error":"upgrade-required"}""".toByteArray())

            val body = request.body.orEmpty()
            asked += request.path
            if (request.path == "/v1/auth/verify-code") answersAt?.join()

            return when {
                request.path == "/v1/auth/magic-link" -> ServiceAnswer(200, ByteArray(0))
                request.path == "/v1/auth/logout" -> ServiceAnswer(204, ByteArray(0))
                request.path == "/v1/me" -> ServiceAnswer(200, methods.toByteArray())
                request.path == "/v1/me/sign-in-methods/apple" -> ServiceAnswer(204, ByteArray(0)).also { methods = EMAIL_ALONE }
                request.path == "/v1/auth/apple/browser" -> apples.first().also { apples = apples.drop(1).ifEmpty { apples } }
                request.path == "/v1/auth/apple/create" -> ServiceAnswer(200, OPENED.replace("John Doe", "Jane Doe").toByteArray())
                request.path == "/v1/auth/google/nonce" -> ServiceAnswer(201, """{"nonce":"first-nonce"}""".toByteArray())
                request.path == "/v1/auth/google/native" -> googles.also { googleAnswersAt?.join() }
                request.path != "/v1/auth/verify-code" -> null
                "appleTicket" in body && "jane@example.com" in body -> ServiceAnswer(404, """{"code":"no-account"}""".toByteArray())
                "\"code\":\"222222\"" in body -> ServiceAnswer(200, OPENED.replace("John Doe", "Jane Doe").toByteArray())
                "\"code\":\"123456\"" in body -> ServiceAnswer(200, OPENED.toByteArray())
                else -> ServiceAnswer(410, ByteArray(0))
            }
        }

        override suspend fun open(path: String, credential: Credential): ServiceSocket? = null
    }

    private object NoSeal : Seal {
        override fun close(bytes: ByteArray) = bytes

        override fun open(closed: ByteArray) = closed
    }

    private inner class App(val scope: CoroutineScope) {
        val activity = Robolectric.buildActivity(ComponentActivity::class.java).setup()
        val server = Server()
        var hasBrowser = true
        val told = mutableListOf<AppEvent>()
        val phone = phoneDevice(folder.root) { }
        private val vault = SessionVault({ File(folder.root, "sessions") }, NoSeal) { throw AssertionError(it.word) }
        val sheet = AnsweredSheet { nonce -> GoogleAnswer.Statement("John Doe by $nonce") }
        val account = AccountKeeper(phone, server, vault, { }, { }, BrokenStores(phone, { }, scope), told::add, { }, scope, sheet)
        val training = NoTraining()
        val update = UpdateKeeper(phone, training, told::add, scope)
        private val doors = AccountDoors(server, told::add)
        val apple: AppleWalkKeeper = AppleWalkKeeper(
            phone,
            doors,
            vault,
            BrowserWalk { hasBrowser },
            account,
            { session -> signIn.signInByApple(session) },
            update::refuseSignIn,
            told::add,
            scope,
        )

        // Until when the phone writes the session of Google's door down, once it has begun to.
        var googleIsWrittenAt: Job? = null
        var isWritingGoogle = false
        val google = GoogleSignInKeeper(
            doors,
            sheet,
            { session ->
                isWritingGoogle = true
                googleIsWrittenAt?.join()
                signIn.signInByGoogle(session)
            },
            update::refuseSignIn,
            told::add,
            scope,
        )
        val signIn: SignInKeeper =
            SignInKeeper(doors, account, update, ArrivalKeeper(StoredArrival(phone), told::add, scope), told::add, scope, apple, google)
        val methods = SignInMethodsKeeper(doors, vault, sheet, apple, update::refuseSignIn, told::add, scope)
        val journal = JournalKeeper(StoredJournal(phone), scope, onWords = { }) { 100 }
        val lookingBack = LookingBack(NoEchoes, scope)
        val gym = GymKeeper(
            StoredGym(phone),
            StoredGymCoach(phone),
            LibraryRules,
            LibraryWorkoutRules(phone),
            ::libraryWeights,
            NothingOutside,
            { sharesNothing(scope) },
            scope,
        )
        val remembered = remembersNothing()
        val felt = mutableListOf<HapticFeedbackType>()
        val haptics = object : HapticFeedback {
            override fun performHapticFeedback(hapticFeedbackType: HapticFeedbackType) {
                felt += hapticFeedbackType
            }
        }

        // The services take the credential no more, for as long as it `isRefused`.
        var isRefused = true
        val driver = Driver(phone, server, { if (isRefused) Holding.Nothing else Holding.Unknown }, { }, scope)

        fun words(): String = runBlocking { checkNotNull(StoredJournal(phone).read()).words(DAY) }

        fun writes(words: String) = runBlocking { checkNotNull(StoredJournal(phone).read()).save(DAY, words, over = words()) }
    }

    private fun played(
        first: Page,
        isAhead: (String) -> Boolean = { false },
        uses: ComposeUiTest.(App, Pages) -> Unit,
    ) = runEmptyComposeUiTest {
        val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
        val app = App(scope)
        app.server.isAhead = isAhead
        val pages = Pages(first)
        scope.launch { app.account.resume() }
        app.activity.get().setContent {
            val keep = { app.signIn.offer(SignInOffer.KeepPages) { if (it == OfferTurn.Declined) app.journal.declineKeep() } }
            val journal = @Composable { menu: @Composable () -> Unit ->
                KeptJournal(app.journal, app.lookingBack, app.activity.get().window, keep, menu = menu)
            }
            val gym = @Composable { menu: @Composable () -> Unit -> GymRoom(menu, app.gym.gym) }
            CompositionLocalProvider(LocalHapticFeedback provides app.haptics) {
                Windmill(pages, app.remembered, journal, gym, { RoadmapRoom(it) }, signIn = app.signIn, signInMethods = app.methods, onLeft = app.gym::forgetQuestions)
            }
        }
        waitUntilSo { app.account.progress != null }

        uses(app, pages)
        scope.cancel()
        app.activity.close()
    }

    private fun ComposeUiTest.tap(words: String) {
        val button = hasText(words) and hasClickAction()
        waitUntilSo { onAllNodes(button).fetchSemanticsNodes().isNotEmpty() }
        onNode(button).performClick()
        waitForIdle()
    }

    private fun ComposeUiTest.typeAddress() {
        onNode(hasSetTextAction()).performTextInput("john@example.com")
        tap("Send code")
    }

    // The page checks a code by itself, once it has seen what was typed.
    private fun ComposeUiTest.typeCode(code: String) {
        onNode(hasSetTextAction()).performTextReplacement(code)
        waitForIdle()
    }

    @Test
    fun `an address, a wrong code and the right one lead back to where the person came from, signed in`() =
        played(Page.WhereToStart) { app, pages ->
            tap("Sign in")
            tap("Continue with email")
            typeAddress()
            waitUntilSo { pages.all.last() == Page.EmailCode("john@example.com") }
            waitForIdle()

            typeCode("654321")
            waitUntilSo { app.signIn.refusal != null }
            waitForIdle()
            assertEquals(1, onAllNodes(hasText(WRONG)).fetchSemanticsNodes().size)
            assertEquals(listOf(Page.WhereToStart, Page.EmailAddress, Page.EmailCode("john@example.com")), pages.all.toList())
            assertEquals(emptyList<HapticFeedbackType>(), app.felt)

            typeCode("123456")
            waitUntilSo { pages.all.toList() == listOf<Page>(Page.WhereToStart) }
            waitForIdle()
            assertEquals(listOf(HapticFeedbackType.Confirm), app.felt)
            assertEquals(Whose.Persons(Person("John Doe", "John", "john@example.com", isPaused = false)), app.account.whose)
            assertEquals(0, onAllNodes(hasText("Sign in")).fetchSemanticsNodes().size)

            val screens = app.told.filterIsInstance<AppEvent.FirstRunScreenViewed>().map { it.screen }
            assertEquals(listOf(AccountScreen.KEEP, AccountScreen.ADDRESS, AccountScreen.CODE), screens)
        }

    @Test
    fun `a code that is put right while the first is checked is checked next, and nothing is said of the first`() =
        played(Page.WhereToStart) { app, pages ->
            pages.open(Page.EmailCode("john@example.com"))
            waitForIdle()
            val answers = Job()
            app.server.answersAt = answers
            typeCode("654321")
            waitUntilSo { app.server.asked == listOf("/v1/auth/verify-code") }

            typeCode("123456")
            assertEquals(0, onAllNodes(hasText(WRONG)).fetchSemanticsNodes().size)
            answers.complete()
            waitUntilSo { pages.all.toList() == listOf<Page>(Page.WhereToStart) }
            assertEquals(List(2) { "/v1/auth/verify-code" }, app.server.asked.filter { "verify" in it })
        }

    @Test
    fun `what went wrong with a code is not said of the address, and Done asks again where nobody answered`() =
        played(Page.WhereToStart) { app, pages ->
            pages.open(Page.EmailAddress)
            pages.open(Page.EmailCode("john@example.com"))
            waitForIdle()
            typeCode("654321")
            waitUntilSo { onAllNodes(hasText(WRONG)).fetchSemanticsNodes().isNotEmpty() }
            tap("Change")
            waitUntilSo { pages.all.last() == Page.EmailAddress }
            waitForIdle()
            assertEquals(0, onAllNodes(hasText(WRONG)).fetchSemanticsNodes().size)

            pages.open(Page.EmailCode("john@example.com"))
            waitForIdle()
            app.server.isThere = false
            typeCode("123456")
            waitUntilSo { app.signIn.refusal == SignInRefusal.NoConnection }
            app.server.isThere = true
            onNode(hasSetTextAction()).performImeAction()
            waitUntilSo { app.account.whose is Whose.Persons }
        }

    @Test
    fun `a sign-in that no service answers for waits in You, and is taken back there with nothing lost`() =
        played(Page.InRoom(Room.Journal)) { app, pages ->
            app.writes("Big task")
            pages.open(Page.You)
            tap("Continue with email")
            typeAddress()
            waitUntilSo { pages.all.last() is Page.EmailCode }
            waitForIdle()
            typeCode("123456")

            tap("Try again")
            assertEquals(listOf(Page.InRoom(Room.Journal), Page.You), pages.all.toList())
            tap("Cancel sign-in")
            waitUntilSo { onAllNodes(hasText("Continue with email")).fetchSemanticsNodes().isNotEmpty() }
            assertEquals(Whose.Phones, app.account.whose)
            assertEquals("Big task", app.words())
            assertEquals(emptyList<HapticFeedbackType>(), app.felt)
            waitUntilSo { "/v1/auth/logout" in app.server.asked }

            val choices = app.told.filterIsInstance<AppEvent.FirstRunChoice>().map { it.screen to it.action }
            val expected = listOf(
                AccountScreen.YOU to AccountAction.EMAIL,
                AccountScreen.AUTH_PENDING to AccountAction.RETRY,
                AccountScreen.AUTH_PENDING to AccountAction.CANCEL,
            )
            assertEquals(expected, choices)
        }

    @Test
    fun `whoever goes on from the pages' offer is made it again, and whoever closes it is not`() =
        played(Page.InRoom(Room.Journal)) { app, pages ->
            val line = "Only on this phone · Keep\u00A0it"
            app.writes("Big task")
            app.journal.look()

            tap(line)
            tap("Continue with email")
            runOnIdle { pages.back() }
            app.journal.look()
            waitForIdle()

            tap(line)
            onNode(SemanticsMatcher.keyIsDefined(SemanticsActions.Dismiss)).performSemanticsAction(SemanticsActions.Dismiss)
            waitUntilSo { onAllNodes(hasText(line)).fetchSemanticsNodes().isEmpty() }
            assertEquals(false, app.signIn.isOffering)
        }

    private fun ComposeUiTest.signIn(app: App, pages: Pages) {
        runOnIdle { pages.open(Page.EmailCode("john@example.com")) }
        waitForIdle()
        typeCode("123456")
        waitUntilSo { app.account.whose is Whose.Persons && app.account.progress == AccountProgress.Rests }
        waitUntilSo { pages.all.last() !is Page.EmailCode }
        waitForIdle()
    }

    @Test
    fun `whoever stays at the question is signed in as before, and whoever leaves finds the way in`() =
        played(Page.InRoom(Room.Journal)) { app, pages ->
            signIn(app, pages)
            runOnIdle { pages.open(Page.You) }
            tap("John")
            assertEquals(Page.Account, pages.all.last())

            tap("Sign out")
            tap("Cancel")
            waitUntilSo { app.account.progress == AccountProgress.Rests }
            assertEquals(listOf(Page.InRoom(Room.Journal), Page.You, Page.Account), pages.all.toList())
            assertEquals(true, app.account.whose is Whose.Persons)

            tap("Sign out")
            val confirmed = hasText("Sign out") and hasClickAction() and hasAnyAncestor(isDialog())
            waitUntilSo { onAllNodes(confirmed).fetchSemanticsNodes().isNotEmpty() }
            onNode(confirmed).performClick()
            waitUntilSo { pages.all.toList() == listOf<Page>(Page.WhereToStart) }
            assertEquals(Whose.Phones, app.account.whose)
            assertEquals(Page.WhereToStart, app.remembered.firstPage)

            val choices = app.told.filterIsInstance<AppEvent.FirstRunChoice>().map { it.action }
            val expected = listOf(AccountAction.SIGN_OUT, AccountAction.CANCEL, AccountAction.SIGN_OUT, AccountAction.KEEP)
            assertEquals(expected, choices)
        }

    @Test
    fun `Apple goes only by the answer to its question, over which no newer app is asked for, and what is missing is offered`() =
        played(Page.InRoom(Room.Journal)) { app, pages ->
            val withApple = """{"kind":"apple","email":"john@example.net","relay":true}"""
            app.server.methods = """{"signInMethods":[{"kind":"email","email":"john@example.com"},$withApple]}"""
            signIn(app, pages)
            runOnIdle { pages.open(Page.Account) }
            tap("Hide My Email")
            app.signIn.update.refuseSignIn()
            waitUntilSo { app.signIn.update.isAsked }
            waitForIdle()
            assertEquals(0, count("Update required"))

            tap("Cancel")
            tap("Keep working on this phone")
            tap("Hide My Email")
            tap("Remove Apple")

            waitUntilSo { onAllNodes(hasText("Hide My Email")).fetchSemanticsNodes().isEmpty() }
            tap("Continue with Google")
            assertEquals(1, app.server.asked.count { it == "/v1/me/sign-in-methods/apple" })
            val choices = app.told.filterIsInstance<AppEvent.FirstRunChoice>().map { it.screen to it.action }
            val expected = listOf(
                AccountScreen.REMOVE_METHOD to AccountAction.CANCEL,
                AccountScreen.REMOVE_METHOD to AccountAction.REMOVE_APPLE,
            )
            assertEquals(expected, choices)
        }

    // The way to Apple's page and back, from whatever stands on the screen.
    private fun ComposeUiTest.walk(app: App, back: String = "code=${"a".repeat(43)}") {
        tap("Continue with Apple")
        comeBack(app, back)
    }

    // Apple's page answers once it is open, and never before.
    private fun ComposeUiTest.comeBack(app: App, back: String = "code=${"a".repeat(43)}") {
        waitUntilSo { app.apple.stand is AppleStand.Away && !app.apple.isUnderWay }
        app.apple.hear("https://windmill.works/signin/apple?$back")
        waitForIdle()
    }

    @Test
    fun `whoever has an account proves it to Apple by a code, sees that Apple was added and stands where they came from`() =
        played(Page.WhereToStart) { app, pages ->
            tap("Sign in")
            walk(app)
            tap("Use my account")
            onNode(hasSetTextAction()).performTextInput("jane@example.com")
            tap("Send code")
            waitUntilSo { pages.all.last() == Page.EmailCode("jane@example.com") }
            waitForIdle()

            typeCode("123456")
            waitUntilSo { onAllNodes(hasText("No account at this email")).fetchSemanticsNodes().isNotEmpty() }
            assertEquals(listOf<Page>(Page.WhereToStart), pages.all.toList())
            tap("Try another email")
            typeAddress()
            waitUntilSo { pages.all.last() == Page.EmailCode("john@example.com") }
            waitForIdle()

            typeCode("654321")
            waitUntilSo { onAllNodes(hasText(WRONG)).fetchSemanticsNodes().isNotEmpty() }
            typeCode("123456")
            waitUntilSo { onAllNodes(hasText("Apple now opens john@example.com.")).fetchSemanticsNodes().isNotEmpty() }
            waitUntilSo { app.account.whose is Whose.Persons }
            val signedInAt = SystemClock.uptimeMillis()
            waitUntilSo { pages.all.toList() == listOf<Page>(Page.WhereToStart) }
            assertEquals(true, SystemClock.uptimeMillis() - signedInAt > 1000)
            assertEquals(Whose.Persons(Person("John Doe", "John", "john@example.com", isPaused = false)), app.account.whose)
            assertEquals(false, app.signIn.isOffering)

            val screens = app.told.filterIsInstance<AppEvent.FirstRunScreenViewed>().map { it.screen }.distinct()
            val expected = listOf(
                AccountScreen.KEEP,
                AccountScreen.APPLE_QUESTION,
                AccountScreen.APPLE_ADDRESS,
                AccountScreen.CODE,
                AccountScreen.APPLE_NO_ACCOUNT,
                AccountScreen.APPLE_ADDED,
            )
            assertEquals(expected, screens)
        }

    @Test
    fun `what Apple could not finish is said under the doors, and whoever is new goes on from there to an account`() =
        played(Page.WhereToStart) { app, _ ->
            tap("Sign in")
            walk(app, back = "error=cancelled")
            assertEquals(0, count(NOT_FINISHED))
            walk(app, back = "error=failed")
            waitUntilSo { count(NOT_FINISHED) == 1 }

            // The answer is out for the moment, and the same code is asked about again.
            app.server.apples = listOf(ServiceAnswer(503, ByteArray(0))) + app.server.apples
            walk(app)
            waitUntilSo { app.apple.stand is AppleStand.Rests && !app.apple.isUnderWay }
            assertEquals(0, count(NOT_FINISHED))
            tap("Continue with Apple")
            tap("Create account")
            waitUntilSo { app.account.whose is Whose.Persons }
            waitUntilSo { count("Already on Windmill?") + count("Pick up where you left off") == 0 }

            assertEquals("Jane Doe", (app.account.whose as Whose.Persons).person.account)
            assertEquals(2, app.server.asked.count { it == "/v1/auth/apple/browser" })
        }

    @Test
    fun `a walk without a connection goes on as it comes back, and one that needs a newer app asks for it`() =
        played(Page.WhereToStart) { app, _ ->
            tap("Sign in")
            app.server.isThere = false
            walk(app)
            waitUntilSo { app.signIn.doorRefusal == SignInRefusal.NoConnection }
            app.server.isThere = true
            runOnIdle { app.signIn.hearNetwork(isThere = true) }
            waitUntilSo { count("Already on Windmill?") == 1 }
            runOnIdle { app.signIn.leaveDoors() }
            waitUntilSo { count("Already on Windmill?") == 0 }

            app.server.isAhead = { it == "/v1/auth/apple/browser" }
            walk(app)
            waitUntilSo { app.signIn.doorRefusal == SignInRefusal.NewerAppAlone }
            assertEquals(true, app.update.isNeeded)
        }

    @Test
    fun `a phone without a browser says what Apple's door needs, and goes on by email`() =
        played(Page.WhereToStart) { app, pages ->
            app.hasBrowser = false
            tap("Sign in")
            tap("Continue with Apple")
            waitUntilSo { count("Continuing with Apple needs a browser. Use email instead.") == 1 }
            assertEquals(0, count(NOT_FINISHED))

            tap("Continue with email")
            assertEquals(Page.EmailAddress, pages.all.last())
            assertEquals(null, app.signIn.doorRefusal)
        }

    private fun App.signIns() = told.filter { it is AppEvent.AuthSignInStarted || it is AppEvent.AuthSignedIn }

    @Test
    fun `whoever chooses a Google account is signed in by it where they stand, and leaves whole though the sheet never says that it forgot them`() =
        played(Page.WhereToStart) { app, pages ->
            tap("Sign in")
            tap("Continue with Google")
            waitUntilSo { app.account.whose is Whose.Persons }
            waitUntilSo { count("Pick up where you left off") == 0 }

            assertEquals(Whose.Persons(Person("John Doe", "John", "john@example.com", isPaused = false)), app.account.whose)
            assertEquals(listOf<Page>(Page.WhereToStart), pages.all.toList())
            assertEquals(listOf("/v1/auth/google/nonce", "/v1/auth/google/native"), app.server.asked.filter { "google" in it })
            waitUntilSo { app.signIns().size == 2 }
            assertEquals(listOf(AppEvent.AuthSignInStarted(SignInDoor.GOOGLE), AppEvent.AuthSignedIn(SignInDoor.GOOGLE, SignInOutcome.OK)), app.signIns())
            assertEquals(0, app.sheet.timesForgotten)

            app.sheet.forgetsAt = Job()
            val leaving = app.scope.launch { app.account.askToLeave("John Doe") }
            waitUntilSo { app.account.progress is AccountProgress.AsksToLeave }
            app.account.answer(LeaveAnswer.DISCARD)
            app.activity.pause().stop()
            waitUntilSo { app.account.whose == Whose.Phones && leaving.isCompleted }
            assertEquals(AccountProgress.Rests, app.account.progress)
            assertEquals(1, app.sheet.timesForgotten)
        }

    @Test
    fun `whoever closes Google's sheet is told nothing, not even of the last failure, and a phone that cannot show it says what the door needs`() =
        played(Page.WhereToStart) { app, pages ->
            app.sheet.answer = { GoogleAnswer.Failed }
            tap("Sign in")
            tap("Continue with Google")
            waitUntilSo { count("Couldn’t continue with Google. Try again, or use email instead.") == 1 }

            app.sheet.answer = { GoogleAnswer.Closed }
            tap("Continue with Google")
            waitUntilSo { app.signIns().size == 4 }
            waitForIdle()
            assertEquals(null, app.signIn.doorRefusal)

            app.sheet.answer = { GoogleAnswer.NotOnPhone }
            tap("Continue with Google")
            waitUntilSo { count("Continuing with Google needs a Google account on this phone. Use email instead.") == 1 }
            assertEquals(0, count("Couldn’t continue with Google. Try again, or use email instead."))
            app.server.isAhead = { it == "/v1/auth/google/nonce" }
            tap("Continue with Google")
            waitUntilSo { app.signIn.doorRefusal == SignInRefusal.NewerAppAlone && app.update.isNeeded }
            app.server.isAhead = { false }

            tap("Continue with email")
            assertEquals(Page.EmailAddress, pages.all.last())
            assertEquals(null, app.signIn.doorRefusal)
            val outcomes = app.signIns().filterIsInstance<AppEvent.AuthSignedIn>().map { it.outcome }
            assertEquals(listOf(SignInOutcome.FAILED, SignInOutcome.CANCELLED, SignInOutcome.FAILED, SignInOutcome.FAILED), outcomes)
        }

    @Test
    fun `whoever leaves Google's door is shown no sheet after it, and is signed in by nothing that comes later`() =
        played(Page.WhereToStart) { app, _ ->
            val chosen = Job()
            var sheets = 0
            app.sheet.answer = { nonce ->
                sheets += 1
                GoogleAnswer.Statement("John Doe by $nonce")
            }
            app.server.googleAnswersAt = chosen
            tap("Sign in")
            tap("Continue with Google")
            waitUntilSo { "/v1/auth/google/native" in app.server.asked }
            // Nothing else can be pressed meanwhile, and a second press of the same asks for nothing.
            runOnIdle { app.signIn.continueWithGoogle() }
            assertEquals(true, app.signIn.isFinishing)
            runOnIdle { app.signIn.declineOffer() }
            assertEquals(false, app.signIn.isFinishing)

            chosen.complete()
            waitUntilSo { "/v1/auth/logout" in app.server.asked }
            assertEquals(Whose.Phones, app.account.whose)
            assertEquals(listOf(AppEvent.AuthSignInStarted(SignInDoor.GOOGLE), AppEvent.AuthSignedIn(SignInDoor.GOOGLE, SignInOutcome.CANCELLED)), app.signIns())

            runOnIdle {
                app.signIn.continueWithGoogle()
                app.signIn.leaveDoors()
            }
            waitUntilSo { app.server.asked.count { it == "/v1/auth/google/nonce" } == 2 }
            waitForIdle()
            assertEquals(1, sheets)
        }

    @Test
    fun `whoever closes the offer while Google's account is written down is signed in by it, and is not counted as one who left`() =
        played(Page.WhereToStart) { app, _ ->
            val written = Job()
            app.googleIsWrittenAt = written
            tap("Sign in")
            tap("Continue with Google")
            waitUntilSo { app.isWritingGoogle }
            runOnIdle { app.signIn.declineOffer() }
            assertEquals(true, app.signIn.isFinishing)

            written.complete()
            waitUntilSo { app.account.whose is Whose.Persons && !app.signIn.isFinishing }
            assertEquals(listOf(AppEvent.AuthSignInStarted(SignInDoor.GOOGLE), AppEvent.AuthSignedIn(SignInDoor.GOOGLE, SignInOutcome.OK)), app.signIns())
        }

    @Test
    fun `whoever closes Apple's question finds the doors again, and whoever goes by email is done with Apple's page`() =
        played(Page.WhereToStart) { app, _ ->
            tap("Sign in")
            walk(app)
            waitUntilSo { count("Already on Windmill?") == 1 }
            runOnIdle { app.signIn.leaveDoors() }
            waitUntilSo { count("Already on Windmill?") == 0 }

            tap("Continue with Apple")
            waitUntilSo { app.apple.stand == AppleStand.Away(null) }
            tap("Continue with email")
            waitUntilSo { count("New here? This also creates your account.") == 1 }
            assertEquals(null, app.apple.wish)
        }

    @Test
    fun `an offer that a process died under rises again with the walk that began on it`() {
        played(Page.WhereToStart) { app, _ ->
            app.apple.press(AppleWish.KEEP_LOG)
            waitUntilSo { app.apple.stand == AppleStand.Away(null) }
        }

        played(Page.WhereToStart) { app, _ ->
            app.apple.resume()
            waitUntilSo { app.signIn.isOffering }
            assertEquals(SignInOffer.KeepLog, app.signIn.offer)
            waitUntilSo { count("Continue with Apple") == 1 }

            // No browser may ever have opened for it, so a press begins anew and nothing is said to have failed.
            assertEquals(0, count(NOT_FINISHED))
            walk(app)
            waitUntilSo { count("Already on Windmill?") == 1 }
        }
    }

    @Test
    fun `Apple's question and the one about a newer app each wait until the other has its answer`() =
        played(Page.WhereToStart) { app, _ ->
            fun stand() = listOf("Pick up where you left off", "Already on Windmill?", "Update required").filter { count(it) > 0 }

            tap("Sign in")
            walk(app)
            waitUntilSo { stand() == listOf("Already on Windmill?") }
            // As on You, where the doors stand on the page and no offer lies under the question.
            runOnIdle { app.signIn.lowerOffer() }
            runOnIdle { app.update.refuseSignIn() }
            waitUntilSo { app.update.isAsked }
            waitForIdle()
            assertEquals(listOf("Already on Windmill?"), stand())

            runOnIdle { app.signIn.declineOffer() }
            waitUntilSo { stand() == listOf("Update required") }
            app.apple.press(AppleWish.PICK_UP)
            waitUntilSo { app.signIn.isOffering }
            waitForIdle()
            assertEquals(listOf("Update required"), stand())
            comeBack(app)
            waitUntilSo { app.signIn.appleQuestion != null }
            waitForIdle()
            assertEquals(listOf("Update required"), stand())

            tap("Keep working on this phone")
            waitUntilSo { stand() == listOf("Already on Windmill?") }
        }

    @Test
    fun `Apple is added on the account's page, unless it opens another account`() =
        played(Page.InRoom(Room.Journal)) { app, pages ->
            signIn(app, pages)
            runOnIdle { pages.open(Page.Account) }
            app.server.apples = listOf(
                ServiceAnswer(409, """{"code":"identity-taken"}""".toByteArray()),
                ServiceAnswer(200, """{"attached":true}""".toByteArray()),
            )
            walk(app)
            waitUntilSo { count("Apple ID already in use") == 1 }
            runOnIdle { app.update.refuseSignIn() }
            waitUntilSo { app.update.isAsked }
            waitForIdle()
            assertEquals(0, count("Update required"))
            tap("OK")
            tap("Keep working on this phone")

            walk(app, back = "error=failed")
            waitUntilSo { count(NOT_FINISHED) == 1 }
            val withApple = """{"kind":"apple","email":"john@example.net","relay":true}"""
            app.server.methods = """{"signInMethods":[{"kind":"email","email":"john@example.com"},$withApple]}"""
            walk(app)
            waitUntilSo { count("Hide My Email") == 1 }
            assertEquals(listOf(0, 0), listOf(count("Continue with Apple"), count(NOT_FINISHED)))
        }

    @Test
    fun `whoever adds Apple is told of each try that failed, also where it failed as the last one did`() =
        played(Page.InRoom(Room.Journal)) { app, pages ->
            signIn(app, pages)
            runOnIdle { pages.open(Page.Account) }
            app.server.apples = listOf(ServiceAnswer(503, ByteArray(0)))
            walk(app)
            waitUntilSo { count(NOT_NOW) == 1 }

            tap("Continue with Apple")
            waitUntilSo { app.server.asked.count { it == "/v1/auth/apple/browser" } == 2 && !app.apple.isUnderWay }
            waitForIdle()
            assertEquals(1, count(NOT_NOW))
        }

    // In a new conversation with Coach, with the phone's camera open over the app.
    private fun ComposeUiTest.typeAndAskForPhoto(app: App, pages: Pages): ShadowActivity.IntentForResult {
        val phone = app.activity.get()
        shadowOf(phone.packageManager).setSystemFeature(PackageManager.FEATURE_CAMERA_ANY, true)
        // Android attaches it once, as the app starts, and it then holds the folder that app has. Here each test has one of its own.
        val provider = phone.packageManager.resolveContentProvider("${phone.packageName}.taken-photos", PackageManager.GET_META_DATA)
        TakenPhotoProvider().attachInfo(phone, checkNotNull(provider))

        app.gym.look()
        runOnIdle { pages.replaceAll(Page.InRoom(Room.Gym)) }
        waitUntilSo { app.gym.gym != null }
        tap("Coach")
        waitUntilSo { onAllNodes(hasSetTextAction()).fetchSemanticsNodes().isNotEmpty() }
        onNode(hasSetTextAction()).performTextReplacement("Big question")
        waitForIdle()

        onNode(hasContentDescription("Add photo")).performClick()
        tap("Take photo")
        val camera = shadowOf(phone).nextStartedActivityForResult
        val address = checkNotNull(IntentCompat.getParcelableExtra(camera.intent, MediaStore.EXTRA_OUTPUT, Uri::class.java))
        val photo = Bitmap.createBitmap(10, 10, Bitmap.Config.ARGB_8888)
        checkNotNull(phone.contentResolver.openOutputStream(address)).use { photo.compress(Bitmap.CompressFormat.PNG, 100, it) }

        return camera
    }

    private fun ComposeUiTest.takePhoto(app: App, camera: ShadowActivity.IntentForResult) {
        shadowOf(app.activity.get()).receiveResult(camera.intent, Activity.RESULT_OK, null)
        waitForIdle()
    }

    private fun ComposeUiTest.question(app: App): Pair<String, Boolean> {
        waitUntilSo { onAllNodes(hasSetTextAction()).fetchSemanticsNodes().isNotEmpty() }
        val question = checkNotNull(app.gym.gym?.coach).talk.begunQuestion(FieldKey())
        waitUntilSo { question?.stands == TypedQuestion.Stands.Here && question.photo !is TypedPhoto.Preparing }

        return checkNotNull(question).words.text.toString() to (question.photo is TypedPhoto.Here)
    }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun `whoever stays finds the question they typed, and the photo they went to take for it`() =
        played(Page.InRoom(Room.Gym)) { app, pages ->
            signIn(app, pages)
            val camera = typeAndAskForPhoto(app, pages)

            runOnIdle { pages.open(Page.Account) }
            tap("Sign out")
            tap("Cancel")
            waitUntilSo { app.account.progress == AccountProgress.Rests }
            runOnIdle { pages.back() }
            waitForIdle()
            takePhoto(app, camera)

            waitUntilSo { question(app).second }
            assertEquals("Big question" to true, question(app))
        }

    @Test
    @GraphicsMode(GraphicsMode.Mode.NATIVE)
    fun `whoever leaves takes along the question they typed and the photo they went to take for it`() =
        played(Page.InRoom(Room.Gym)) { app, pages ->
            signIn(app, pages)
            val camera = typeAndAskForPhoto(app, pages)

            runOnIdle { pages.open(Page.Account) }
            tap("Sign out")
            val confirmed = (hasText("Sign out") or hasText("Keep")) and hasClickAction() and hasAnyAncestor(isDialog())
            waitUntilSo { onAllNodes(confirmed).fetchSemanticsNodes().isNotEmpty() }
            onNode(confirmed).performClick()
            waitUntilSo { pages.all.toList() == listOf<Page>(Page.WhereToStart) }

            runBlocking { app.gym.readAgain() }
            runOnIdle { pages.replaceAll(Page.InRoom(Room.Gym)) }
            tap("Coach")
            takePhoto(app, camera)
            assertEquals("" to false, question(app))
        }

    @Test
    fun `what the account has not confirmed is counted, is there again after it was kept, and is gone after it was discarded`() =
        played(Page.InRoom(Room.Journal)) { app, pages ->
            signIn(app, pages)
            app.writes("Big task")
            runOnIdle { pages.open(Page.You) }
            waitUntilSo { onAllNodes(hasText("Not backed up yet")).fetchSemanticsNodes().isNotEmpty() }

            tap("John")
            tap("Sign out")
            val asked = hasText("1 change hasn’t been confirmed", substring = true)
            waitUntilSo { onAllNodes(asked).fetchSemanticsNodes().isNotEmpty() }
            tap("Keep")
            waitUntilSo { pages.all.toList() == listOf<Page>(Page.WhereToStart) }
            assertEquals("", app.words())
            waitUntilSo { count(KEPT_CHANGES) == 1 }

            signIn(app, pages)
            assertEquals("Big task", app.words())

            runOnIdle { pages.open(Page.Account) }
            tap("Sign out")
            tap("Discard")
            waitUntilSo { pages.all.toList() == listOf<Page>(Page.WhereToStart) }
            waitUntilSo { app.account.holdings?.isWorkKept == false }
            waitForIdle()
            assertEquals(0, count(KEPT_CHANGES))

            signIn(app, pages)
            assertEquals("", app.words())
        }

    @Test
    fun `You counts what a phone holds that nobody is signed in on, each time a person comes to it`() =
        played(Page.WhereToStart) { app, pages ->
            runOnIdle { pages.open(Page.You) }
            waitUntilSo { app.account.holdings != null }
            waitForIdle()
            assertEquals(listOf(1, 0), listOf(count("Not signed in"), count("Only on this phone")))

            runOnIdle { pages.back() }
            app.writes("Big task")
            runOnIdle { pages.open(Page.You) }
            waitUntilSo { count("Only on this phone") == 1 }
            assertEquals(listOf(0, 1), listOf(count("Not signed in"), count("1\u00A0page")))
        }

    @Test
    fun `a question that leaves the screen without an answer leaves its person signed in, and stands again only by a new tap`() =
        played(Page.InRoom(Room.Journal)) { app, pages ->
            signIn(app, pages)
            app.writes("Big task")
            runOnIdle { pages.open(Page.Account) }
            tap("Sign out")
            val asked = hasText("hasn’t been confirmed", substring = true)
            waitUntilSo { onAllNodes(asked).fetchSemanticsNodes().isNotEmpty() }
            assertEquals(true, app.account.progress is AccountProgress.AsksToLeave)

            app.activity.pause().stop()
            waitUntilSo { app.account.progress == AccountProgress.Rests }
            app.activity.restart().start().resume()
            waitForIdle()
            assertEquals(0, onAllNodes(asked).fetchSemanticsNodes().size)
            assertEquals(AccountProgress.Rests, app.account.progress)
            assertEquals(true, app.account.whose is Whose.Persons)
            assertEquals(Page.Account, pages.all.last())

            tap("Sign out")
            waitUntilSo { onAllNodes(asked).fetchSemanticsNodes().isNotEmpty() }
        }

    @Test
    fun `a page of an account that Android kept is left once nobody is signed in`() = played(Page.You) { _, pages ->
        pages.open(Page.Account)

        waitUntilSo { pages.all.toList() == listOf<Page>(Page.You) }
    }

    @Test
    fun `an account that paused says so while one looks, and is signed in to again at its own address`() =
        played(Page.InRoom(Room.Journal)) { app, pages ->
            signIn(app, pages)
            runOnIdle { pages.open(Page.You) }
            app.driver.start()
            app.driver.hear(Heard.InFront)
            waitUntilSo { onAllNodes(hasText("Syncing paused")).fetchSemanticsNodes().isNotEmpty() }

            tap("John")
            assertEquals(0, count("john@example.com"))
            tap("Sign out")
            tap("Cancel")
            runOnIdle { pages.back() }

            tap("Sign in again")
            waitUntilSo { onAllNodes(hasText("john@example.com")).fetchSemanticsNodes().isNotEmpty() }
            tap("Continue with email")
            assertEquals(Page.EmailAddress, pages.all.last())
            tap("Send code")
            waitUntilSo { pages.all.last() == Page.EmailCode("john@example.com") }
            waitForIdle()

            app.isRefused = false
            typeCode("123456")
            waitUntilSo { pages.all.last() == Page.You }
            waitUntilSo { onAllNodes(hasText("Syncing paused")).fetchSemanticsNodes().isEmpty() }
            assertEquals(0, onAllNodes(hasText("Sign in again")).fetchSemanticsNodes().size)
            assertEquals(Whose.Persons(Person("John Doe", "John", "john@example.com", isPaused = false)), app.account.whose)
        }

    @Test
    fun `another account does not come in beside the one that is here, by a code or by Google, whose sheet forgets it`() = played(Page.You) { app, pages ->
        signIn(app, pages)

        runOnIdle { pages.open(Page.EmailCode("jane@example.com")) }
        waitForIdle()
        typeCode("222222")
        waitUntilSo { app.signIn.refusal != null }
        waitUntilSo { app.account.progress == AccountProgress.Rests }

        assertEquals(SignInRefusal.AnotherAccount, app.signIn.refusal)
        waitUntilSo { "/v1/auth/logout" in app.server.asked }

        app.server.googles = ServiceAnswer(200, OPENED.replace("John Doe", "Jane Doe").toByteArray())
        val timesForgotten = app.sheet.timesForgotten
        runOnIdle { app.signIn.continueWithGoogle() }
        waitUntilSo { app.signIn.doorRefusal == SignInRefusal.AnotherAccount && !app.signIn.isFinishing }
        waitUntilSo { app.account.progress == AccountProgress.Rests && app.sheet.timesForgotten == timesForgotten + 1 }
        assertEquals(Whose.Persons(Person("John Doe", "John", "john@example.com", isPaused = false)), app.account.whose)
    }

    @Test
    fun `a broken store is set aside from its question alone, and Not now leaves it`() {
        val files = File(folder.newFolder("backed_up", "stores", "gym"), "gym.db")
        files.writeText("Original entity ".repeat(100))

        played(Page.InRoom(Room.Journal)) { app, _ ->
            var wentOn = 0
            app.account.stores.tryAgain(listOf(StoreOnPhone.GYM)) { wentOn += 1 }
            waitUntilSo { app.account.stores.asked != null }
            app.signIn.update.refuseSignIn()
            waitUntilSo { app.signIn.update.isAsked }
            waitForIdle()
            assertEquals(listOf(1, 0), listOf(count("Couldn’t open your training"), count("Update required")))
            tap("Not now")
            tap("Keep working on this phone")
            assertEquals(0, onAllNodes(hasText("Couldn’t open your training")).fetchSemanticsNodes().size)
            assertEquals(0, wentOn)

            app.account.stores.tryAgain(listOf(StoreOnPhone.GYM)) { wentOn += 1 }
            tap("Set it aside")
            waitUntilSo { wentOn == 1 }
        }
    }

    @Test
    fun `a question that comes while the newer app is asked for waits for its answer, and takes no tap from it`() {
        val files = File(folder.newFolder("backed_up", "stores", "gym"), "gym.db")
        files.writeText("Original entity ".repeat(100))

        played(Page.InRoom(Room.Journal)) { app, _ ->
            app.signIn.update.refuseSignIn()
            waitUntilSo { count("Update required") == 1 }
            waitForIdle()

            app.account.stores.tryAgain(listOf(StoreOnPhone.GYM)) { }
            waitUntilSo { app.account.stores.asked != null }
            app.signIn.update.refuseSignIn()
            waitForIdle()
            assertEquals(listOf(0, 1), listOf(count("Couldn’t open your training"), count("Update required")))

            tap("Keep working on this phone")
            assertEquals(listOf(1, 0), listOf(count("Couldn’t open your training"), count("Update required")))
        }
    }

    @Test
    fun `what the account's page asks waits for the answer about the newer app, and leaves nothing behind that holds it back`() =
        played(Page.InRoom(Room.Journal)) { app, pages ->
            val inUse = "Google account already in use"
            val signOut = "Sign out?"
            signIn(app, pages)
            runOnIdle { pages.open(Page.Account) }
            app.signIn.update.refuseSignIn()
            waitUntilSo { count("Update required") == 1 }

            app.server.googles = ServiceAnswer(409, """{"code":"identity-taken"}""".toByteArray())
            tap("Continue with Google")
            waitUntilSo { app.methods.inUse == Provider.GOOGLE }
            waitForIdle()
            assertEquals(listOf(0, 1), listOf(count(inUse), count("Update required")))
            tap("Keep working on this phone")
            assertEquals(listOf(1, 0), listOf(count(inUse), count("Update required")))

            app.signIn.update.refuseSignIn()
            waitUntilSo { app.signIn.update.isAsked }
            waitForIdle()
            assertEquals(listOf(1, 0), listOf(count(inUse), count("Update required")))
            runOnIdle { pages.back() }
            waitUntilSo { count("Update required") == 1 }
            assertEquals(0, count(inUse))

            runOnIdle { pages.open(Page.Account) }
            tap("Sign out")
            waitUntilSo { app.account.progress is AccountProgress.AsksToLeave }
            waitForIdle()
            assertEquals(listOf(0, 1), listOf(count(signOut), count("Update required")))
            tap("Keep working on this phone")
            assertEquals(listOf(1, 0), listOf(count(signOut), count("Update required")))
        }

    private fun ComposeUiTest.count(words: String) = onAllNodes(hasText(words)).fetchSemanticsNodes().size

    @Test
    fun `a newer app is asked for once a workout is over, and whoever goes on without it finds it in You`() =
        played(Page.EmailAddress, isAhead = { true }) { app, pages ->
            app.training.isUnderWay = true
            typeAddress()
            waitUntilSo { app.signIn.refusal == SignInRefusal.NewerAppAlone }
            waitForIdle()
            assertEquals(0, count("Update required"))

            app.training.isUnderWay = false
            waitUntilSo { count("Update required") == 1 }
            onNode(hasText("Update Windmill to sign in. Your work is saved on this phone.") and hasAnyAncestor(isDialog())).assertExists()
            tap("Keep working on this phone")
            assertEquals(0, count("Update required"))

            pages.replaceAll(Page.You)
            val phone = shadowOf(app.activity.get().application)
            phone.checkActivities(true)
            tap("Get the update")
            waitUntilSo { count("Couldn’t open the update. Try again.") == 1 }
            onNode(hasContentDescription("Dismiss")).performClick()
            waitUntilSo { count("Couldn’t open the update. Try again.") == 0 && !app.update.couldNotOpen }

            phone.checkActivities(false)
            tap("Get the update")
            assertEquals("market://details?id=${app.activity.get().packageName}", phone.nextStartedActivity.dataString)

            val steps = app.told.filterIsInstance<AppEvent.ClientUpdateRequired>()
            val expected = listOf(UpdateStep.SHOWN, UpdateStep.KEEP, UpdateStep.UPDATE, UpdateStep.FAILED, UpdateStep.UPDATE)
            assertEquals(expected.map { AppEvent.ClientUpdateRequired(UpdateTrigger.SIGN_IN, it) }, steps)
        }

    @Test
    fun `a sign-in that waits for a newer app asks for it, and once more when the app is opened again`() {
        fun ComposeUiTest.keepsWorking(app: App, times: Int = 1) {
            waitUntilSo { count("Update required") == 1 }
            tap("Keep working on this phone")
            waitForIdle()
            assertEquals(listOf(0, false), listOf(count("Update required"), app.update.isAsked))
            val once = listOf(UpdateStep.SHOWN, UpdateStep.KEEP).map { AppEvent.ClientUpdateRequired(UpdateTrigger.SIGN_IN, it) }
            assertEquals(List(times) { once }.flatten(), app.told.filterIsInstance<AppEvent.ClientUpdateRequired>())
        }

        val rooms = { path: String -> !path.startsWith("/v1/auth/") }
        played(Page.InRoom(Room.Journal), isAhead = rooms) { app, pages ->
            app.writes("Big task")
            runOnIdle { pages.open(Page.EmailCode("john@example.com")) }
            waitForIdle()
            typeCode("123456")
            keepsWorking(app)

            tap("Cancel sign-in")
            waitUntilSo { app.account.whose == Whose.Phones && !app.account.isJoining }
            runOnIdle { pages.open(Page.EmailCode("john@example.com")) }
            waitForIdle()
            typeCode("123456")
            keepsWorking(app, times = 2)
        }
        played(Page.InRoom(Room.Journal), isAhead = rooms) { app, _ ->
            keepsWorking(app)
            onNode(hasContentDescription("Journal")).performClick()
            waitUntilSo { count("Syncing paused") == 1 }
        }
    }

    @Test
    fun `without a connection the offer rests, and says why`() = played(Page.InRoom(Room.Gym)) { app, _ ->
        app.signIn.hearNetwork(isThere = false)
        app.signIn.offer(SignInOffer.KeepLog)
        waitForIdle()

        val said = listOf("Keep your log", "Sign-in needs a connection.").map { onAllNodes(hasText(it)).fetchSemanticsNodes().size }
        assertEquals(listOf(1, 1), said)
        onNode(hasText("Continue with email")).performClick()
        waitForIdle()
        assertEquals(true, app.signIn.isOffering)

        app.update.refuseSignIn()
        waitUntilSo { app.update.isAsked }
        waitForIdle()
        assertEquals(0, count("Update required"))

        runOnIdle { app.signIn.lowerOffer() }
        tap("Keep working on this phone")
        onNode(hasContentDescription("Gym")).performClick()
        waitForIdle()
        assertEquals(1 to 0, count("Roadmap") to count("Syncing paused"))
    }

    private companion object {
        val DAY: LocalDate = LocalDate.parse("2026-01-01")
        const val WRONG = "That code didn’t work. Check the digits, or send a fresh one."
        const val NOT_FINISHED = "Couldn’t continue with Apple. Try again, or use email instead."
        const val KEPT_CHANGES = "Changes you kept will return when you sign in to the same account."
        const val NOT_NOW = "Can’t complete sign-in right now. Your writing is still on this phone."
        const val EMAIL_ALONE = """{"signInMethods":[{"kind":"email","email":"john@example.com"}]}"""
        const val OPENED = """{"user":{"id":"John Doe","email":"john@example.com","name":"John"},"session":"first-token"}"""
    }
}
