package works.windmill.shell

import android.content.res.Resources
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.Drawable
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalResources
import androidx.compose.ui.test.ComposeUiTest
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.performTextReplacement
import java.time.LocalDate
import java.time.ZoneOffset
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import works.windmill.core.AiAllowance
import works.windmill.core.AiAnswers
import works.windmill.core.AiFeature
import works.windmill.core.AppleMethod
import works.windmill.core.CountedWork
import works.windmill.core.GymHolding
import works.windmill.core.GymHoldingKind
import works.windmill.core.LaneName
import works.windmill.core.Money
import works.windmill.core.PhoneHoldings
import works.windmill.core.PlanCharge
import works.windmill.core.PlanStanding
import works.windmill.core.Provider
import works.windmill.core.PurchaseEnd
import works.windmill.core.SeenPlan
import works.windmill.core.Shop
import works.windmill.core.SignInDoor
import works.windmill.core.StoreOnPhone
import works.windmill.design.acts.IconButton
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.design.words.rememberDates
import works.windmill.pictures.Phone
import works.windmill.pictures.Picture
import works.windmill.pictures.Pictures
import works.windmill.pictures.press

// The way in, the same pages from You, and You where the app does not show it yet. A phone is as high here as the
// system's bars leave it. Glass is heavy, so three pictures have it, those that cut it hardest, and sixteen stripes
// stand for it in the others.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class PicturesTest {
    private val small = Phone(360, 592)
    private val wide = Phone(840, 852)
    private val largest = Phone(360, 724, language = "in", textScale = 2f)

    private val pictures = Pictures(
        wayIn("day", Phone(412, 839), pages = 1..4) +
            wayIn("bn", Phone(360, 724, language = "bn")) +
            wayIn("night", Phone(412, 839, night = true)) +
            wayIn("text-200", largest) +
            wayIn("small", small) +
            wayIn("on-its-side", Phone(800, 312)) +
            wayIn("wide", wide) +
            listOf(
                picture("fr", "where-to-start", Phone(360, 724, language = "fr")) { InStripes { WhereToStart({}) } },
                picture("glass", "small-where-to-start", small) { Shell { WhereToStart({}, onSignIn = {}) } },
                introduction("glass", "wide", wide, page = 2) { Shell(it) },
                picture("glass", "text-200-where-to-start", largest) { Shell { WhereToStart({}, onSignIn = {}) } },
                about("last-page", Phone(412, 839), page = 4),
                about("on-its-side", Phone(800, 312), page = 2),
                about("text-200", Phone(320, 640, language = "es", textScale = 2f), page = 2),
                you("on-a-narrow-phone", Phone(320, 640)),
                you("on-a-tablet", wide),
                you("text-200", Phone(412, 839, textScale = 2f)),
                signedIn("signed-in", Phone(412, 839), isBackedUp = true),
                signedIn("signed-in-night", Phone(412, 839, night = true), isBackedUp = false),
                signedIn("signed-in-paused", Phone(412, 839), isPaused = true),
                signedIn("signed-in-paused-text-200", Phone(320, 640, language = "de", textScale = 2f), isPaused = true),
                unfinished("sign-in-waits", Phone(412, 839), SignInStand.NoAnswer),
                unfinished("sign-in-waits-for-the-update", Phone(412, 839, night = true), SignInStand.NewerAppAlone),
                unfinished("sign-in-waits-text-200", Phone(360, 724, language = "de", textScale = 2f), SignInStand.NoConnection),
                updating("update-needed", Phone(412, 839)),
                updating("update-needed-paused", Phone(412, 839, night = true), isPaused = true),
                updating("update-needed-text-200", Phone(320, 640, language = "de", textScale = 2f)),
                Picture("you", "update-needed-signed-out", Phone(412, 839)) {
                    Shell { YouPage(Appearance.System, {}, {}, {}, Owner.Phone(doors = SignInDoors({})), onUpdate = {}) }
                },
                update("day", Phone(412, 839), isSignedIn = true),
                update("night", Phone(412, 839, night = true), isSignedIn = false),
                update("text-200", Phone(360, 724, language = "de", textScale = 2f), isSignedIn = true),
                update("wide", wide, isSignedIn = true),
                shut("day", Phone(412, 839)),
                shut("night", Phone(412, 839, night = true)),
                shut("german-in-a-room", Phone(360, 724, language = "de")) { Menu() },
                shut("bengali-in-a-room", Phone(360, 724, language = "bn", night = true)) { Menu() },
                shut("text-200-in-a-room", Phone(360, 724, language = "pt-rBR", textScale = 2f)) { Menu() },
                shut("on-its-side-in-a-room", Phone(712, 320)) { Menu() },
                broken("broken-day", Phone(412, 839), StoreOnPhone.GYM),
                broken("broken-night", Phone(412, 839, night = true), StoreOnPhone.JOURNAL),
                broken("broken-settings", Phone(360, 724, language = "ru"), StoreOnPhone.PHONE),
                broken("broken-text-200", Phone(360, 724, language = "de", textScale = 2f), StoreOnPhone.ROADMAP),
            ) +
            listOf(
                bringingBack("day", Phone(412, 839)),
                bringingBack("night", Phone(412, 839, night = true)),
                bringingBack("text-200", Phone(360, 724, language = "de", textScale = 2f)),
                bringingBack("on-its-side", Phone(712, 320, language = "ru")),
                bringingBack("wide", wide),
            ) +
            emailWayIn("day", Phone(412, 839), SignInOffer.entries) +
            emailWayIn("night", Phone(412, 839, night = true), SignInOffer.entries) +
            emailWayIn("bn", Phone(360, 724, language = "bn")) +
            emailWayIn("text-200", Phone(360, 724, language = "de", textScale = 2f)) +
            emailWayIn("on-its-side", Phone(712, 320)) +
            appleQuestions("day", Phone(412, 839)) +
            appleQuestions("night", Phone(412, 839, night = true)) +
            appleQuestions("text-200", Phone(360, 724, language = "de", textScale = 2f)) +
            allDoors("day", Phone(412, 839), isWhole = true) +
            allDoors("night", Phone(412, 839, night = true)) +
            allDoors("text-200", Phone(360, 724, language = "de", textScale = 2f)) +
            aiServices("day", Phone(412, 839), isWhole = true) +
            aiServices("night", Phone(412, 839, night = true)) +
            aiServices("bn", Phone(360, 724, language = "bn")) +
            aiServices("text-200", Phone(360, 724, language = "de", textScale = 2f), isWhole = true) +
            signingOut("day", Phone(412, 839)) +
            signingOut("night", Phone(412, 839, night = true)) +
            signingOut("text-200", Phone(360, 724, language = "de", textScale = 2f)) +
            deleting("day", Phone(412, 839), isWhole = true) +
            deleting("night", Phone(412, 839, night = true)) +
            deleting("text-200", Phone(360, 724, language = "de", textScale = 2f)) +
            deleting("wide", wide) +
            deletion("delete-account-bn", "set-aside", Phone(360, 724, language = "bn"), GoesToo(unsent = 3, hasSetAside = true)) +
            chargedTwice("day", Phone(412, 839)) +
            chargedTwice("night", Phone(412, 839, night = true)) +
            chargedTwice("text-200", Phone(360, 724, language = "de", textScale = 2f)) +
            chargedTwice("bn", Phone(360, 724, language = "bn")) +
            plans() +
            blocked("day", Phone(412, 839), isWhole = true) +
            blocked("night", Phone(412, 839, night = true)) +
            blocked("bn", Phone(360, 724, language = "bn")) +
            blocked("text-200", Phone(360, 724, language = "de", textScale = 2f)),
    )

    // The people whom somebody blocked, and the way to them.
    private fun blocked(folder: String, phone: Phone, isWhole: Boolean = false): List<Picture> {
        val today = LocalDate.of(2030, 6, 15)
        val john = Owner.Person("John", "john@example.com", isBackedUp = true, onAccount = {})
        fun page(people: List<BlockedPerson>, leaving: Set<String> = emptySet()): @Composable () -> Unit = {
            val known = BlockedPeople.Known(people, people.size, leaving, onUnblock = {}, onMore = {})
            BlockedPeoplePage(known, rememberDates(today), remember { SnackbarHostState() }, onBack = {})
        }
        fun shown(name: String, content: @Composable () -> Unit) = Picture("blocked-$folder", name, phone) { Shell(content) }

        val people = listOf(
            BlockedPerson("big", "Big roadmap", today),
            BlockedPerson("hidden", title = null, today.minusDays(1)),
            BlockedPerson("small", "Small roadmap with a name that goes on for longer than a line", LocalDate.of(2029, 12, 31)),
        )
        val everywhere = listOf(shown("people", page(people, leaving = setOf("small"))))
        if (!isWhole) return everywhere

        return everywhere + listOf(
            shown("you") {
                YouPage(Appearance.System, {}, {}, {}, john, blocked = BlockedDoor(count = 3, onOpen = {}))
            },
            shown("nobody", page(emptyList())),
        )
    }

    // The second page of the introduction has the most to say, and the first one Windmill's name.
    private fun wayIn(folder: String, phone: Phone, pages: IntRange = 1..2): List<Picture> =
        pages.map { page -> introduction(folder, "introduction", phone, page) { InStripes(it) } } +
            picture(folder, "where-to-start", phone) { InStripes { WhereToStart({}) } } +
            picture(folder, "where-to-start-kept-work", phone) {
                InStripes { WhereToStart({}, onSignIn = {}, keptWork = true) }
            }

    private fun introduction(
        folder: String,
        name: String,
        phone: Phone,
        page: Int,
        around: @Composable (@Composable () -> Unit) -> Unit,
    ) = picture(
        folder,
        "$name-$page",
        phone,
        lead = turnedTo(page),
    ) {
        around { Introduction(onDone = {}) }
    }

    private fun about(name: String, phone: Phone, page: Int) =
        picture("about-windmill", name, phone, lead = turnedTo(page)) { InStripes { AboutWindmill(onBack = {}) } }

    private fun turnedTo(page: Int): ComposeUiTest.() -> Unit = {
        val next = RuntimeEnvironment.getApplication().getString(R.string.next)
        repeat(page - 1) { press(hasText(next)) }
    }

    // While this phone holds work of its own.
    private fun you(name: String, phone: Phone) = Picture("you", name, phone) {
        val holdings = PhoneHoldings(pages = 3u, GymHolding(GymHoldingKind.WORKOUTS, 35u), roadmaps = 1u, isWorkKept = false)
        Shell { YouPage(Appearance.System, onAppearance = {}, onAbout = {}, onBack = {}, owner = Owner.Phone(holdings)) }
    }

    private fun signedIn(name: String, phone: Phone, isBackedUp: Boolean? = null, isPaused: Boolean = false) =
        Picture("you", name, phone) {
            val paused = if (isPaused) Paused(onSignInAgain = {}) else null
            Shell { YouPage(Appearance.System, {}, {}, {}, Owner.Person("John", "john@example.com", isBackedUp, {}, paused)) }
        }

    private fun updating(name: String, phone: Phone, isPaused: Boolean = false) = Picture("you", name, phone) {
        val owner = Owner.Person("John", "john@example.com", isBackedUp = false, {}, if (isPaused) Paused(onSignInAgain = {}) else null)
        Shell { YouPage(Appearance.System, {}, {}, {}, owner, onUpdate = {}) }
    }

    private fun update(name: String, phone: Phone, isSignedIn: Boolean) =
        Picture("update", name, phone, layers = 1) { Shell { UpdateQuestion(isSignedIn, onUpdate = {}, onKeep = {}) } }

    private fun bringingBack(name: String, phone: Phone) = Picture("bringing-back", name, phone) {
        val rooms = listOf(RoomBack(Room.Journal, landed = 142, total = 142, isWhole = true), RoomBack(Room.Gym, landed = 31, total = 38, isWhole = false))
        Shell { BringingBack(opening = Room.Gym, rooms, door = SignInDoor.EMAIL) }
    }

    // The account's page as it rests, counts and was refused, and both halves of its question.
    private fun signingOut(folder: String, phone: Phone): List<Picture> {
        fun shown(name: String, layers: Int = 0, content: @Composable () -> Unit) =
            Picture("sign-out-$folder", name, phone, layers = layers) { Shell(content) }
        fun account(name: String, ways: SignInWays?, leaving: Leaving = Leaving.Not) =
            shown(name) { AccountPage(ways, leaving, {}, onDelete = {}, onBack = {}) }
        val john = SignInWays("john@example.com")
        val everyWay = SignInWays("john@example.com", google = "john@example.org", apple = AppleMethod("john@example.net", isHidden = true))
        val withoutGoogle = SignInWays("john@example.com", refusal = MethodRefusal.GoogleFailed, onAddGoogle = {})

        return listOf(
            account("account", john),
            account("account-refused", john, Leaving.Refused),
            account("account-paused", ways = null),
            account("account-every-way", everyWay),
            account("account-without-google", SignInWays("john@example.com", onAddGoogle = {})),
            account("account-google-failed", withoutGoogle),
            shown("remove-google", layers = 1) { RemoveQuestion(Provider.GOOGLE, "john@example.com", {}, {}) },
            shown("google-in-use", layers = 1) { ProviderInUse(Provider.GOOGLE) {} },
            shown("question", layers = 1) { SignOutQuestion(unsent = 0, {}, {}, {}) },
            shown("question-unsent", layers = 1) { SignOutQuestion(unsent = 3, {}, {}, {}) },
        )
    }

    // The page before anything is typed and after, the last question, and the page after it. By day also all that may stand in the way.
    private fun deleting(folder: String, phone: Phone, isWhole: Boolean = false): List<Picture> {
        fun page(name: String, goes: GoesToo?, refusal: DeletionRefusal? = null, isUnderWay: Boolean = false) =
            deletion("delete-account-$folder", name, phone, goes, refusal, isUnderWay)
        fun shown(name: String, layers: Int = 0, content: @Composable () -> Unit) =
            Picture("delete-account-$folder", name, phone, layers = layers) { Shell(content) }
        val nothing = GoesToo(unsent = 0, hasSetAside = false)

        val everywhere = listOf(
            page("unsent", GoesToo(unsent = 3, hasSetAside = false)),
            page("unconfirmed", nothing, DeletionRefusal.Unconfirmed),
            shown("question", layers = 1) { DeletionQuestion({}, {}) },
            shown("deleted") { Deleted(isStillHere = false) },
            shown("deleted-still-here") { Deleted(isStillHere = true) },
        )
        if (!isWhole) return everywhere

        return everywhere + listOf(
            shown("sent") { Deletion(nothing) },
            page("set-aside", GoesToo(unsent = 1, hasSetAside = true)),
            page("deleting", nothing, isUnderWay = true),
            shown("plan-loads") { Deletion(nothing, plan = KnownPlan.Loading) },
            shown("plan-unknown") { Deletion(nothing, plan = KnownPlan.Unread) },
            shown("plan-runs-out") { Deletion(nothing, plan = charged(PlanCharge.RunsOut(Shop.GOOGLE_PLAY))) },
            shown("charged-on-the-web") { Deletion(nothing, plan = charged(PlanCharge.GoesOn(listOf(Shop.WEB)))) },
        ) + (DeletionRefusal.entries - DeletionRefusal.Unconfirmed).map { page(it.name.lowercase(), nothing, it) }
    }

    private fun chargedTwice(folder: String, phone: Phone) = Picture("delete-account-$folder", "charged-twice", phone) {
        Shell { Deletion(GoesToo(unsent = 0, hasSetAside = false), plan = charged(PlanCharge.GoesOn(listOf(Shop.GOOGLE_PLAY, Shop.APP_STORE)))) }
    }

    // Its person has typed their address.
    private fun deletion(folder: String, name: String, phone: Phone, goes: GoesToo?, refusal: DeletionRefusal? = null, isUnderWay: Boolean = false): Picture {
        val stands = mutableStateOf(false)
        val lead: ComposeUiTest.() -> Unit = {
            onNode(hasSetTextAction()).performTextReplacement("john@example.com")
            stands.value = isUnderWay
            waitForIdle()
        }

        return Picture(folder, name, phone, lead = lead) { Shell { Deletion(goes, refusal, stands.value) } }
    }

    @Composable
    private fun Deletion(
        goes: GoesToo?,
        refusal: DeletionRefusal? = null,
        isUnderWay: Boolean = false,
        plan: KnownPlan = charged(PlanCharge.Nothing),
    ) = DeleteAccountPage(
        "john@example.com",
        plan,
        goes,
        isUnderWay,
        refusal,
        confirms = { it == "john@example.com" },
        DeletionActs({}, {}, {}, {}, {}),
        onBack = {},
    )

    @Composable
    private fun Deleted(isStillHere: Boolean) =
        AccountDeletedPage(LocalDate.of(2027, 1, 24), isStillHere, isUnderWay = false, onTryAgain = {}, onDone = {})

    private fun charged(charge: PlanCharge) = plan(PlanStanding.Free, charge = charge)

    // As it is read on November 28, 2030.
    private fun plan(
        standing: PlanStanding,
        others: List<PlanStanding> = emptyList(),
        isTest: Boolean = false,
        runsFree: Boolean = false,
        left: AiAllowance? = null,
        charge: PlanCharge? = null,
    ) = KnownPlan.Read(SeenPlan(standing, others, isPaidTwice = others.isNotEmpty(), isOn = true, isTest, runsFree), charge, left, LocalDate.of(2030, 11, 28))

    // The round picture stands in the four that cut it or light it differently.
    private fun plans(): List<Picture> {
        val day = LocalDate.of(2030, 12, 12).atTime(12, 0).toInstant(ZoneOffset.UTC).toEpochMilli()
        val twelve = Money("12", "USD")
        val left = AiAllowance(isWindmillOnes = true, remaining = Money("5.2", "USD"), limit = Money("7", "USD"))
        val renews = plan(PlanStanding.Renews(day, twelve, Shop.GOOGLE_PLAY), left = left)
        val failed = plan(PlanStanding.PaymentFails(Shop.GOOGLE_PLAY), runsFree = true)
        val twice = listOf(PlanStanding.Renews(day, twelve, Shop.WEB))

        fun page(name: String, phone: Phone, plan: KnownPlan) = picture("plan", name, phone) { InStripes { PlanPage(plan, {}, {}) } }
        fun glass(name: String, phone: Phone, plan: KnownPlan) = picture("plan", name, phone) { Shell { PlanPage(plan, {}, {}) } }
        fun you(name: String, phone: Phone, plan: KnownPlan) = picture("you", name, phone) {
            val john = Owner.Person("John", "john@example.com", isBackedUp = true, onAccount = {})
            InStripes { YouPage(Appearance.System, {}, {}, {}, john, plan = PlanDoor(plan) {}) }
        }

        return listOf(
            glass("renews-day", Phone(412, 839), renews),
            glass("renews-night", Phone(412, 839, night = true), renews),
            glass("renewing-text-200", Phone(360, 724, language = "de", textScale = 2f), plan(PlanStanding.Renewing(twelve, Shop.APP_STORE), runsFree = true)),
            glass("payment-failed-on-its-side", Phone(712, 320), failed),
            page("paid-twice", Phone(412, 839), plan(PlanStanding.Renews(day, twelve, Shop.GOOGLE_PLAY), twice, left = left)),
            page("ended-night", Phone(412, 839, night = true), plan(PlanStanding.Ended(day, PurchaseEnd.UNPAID, Shop.GOOGLE_PLAY))),
            page("unread", Phone(412, 839), KnownPlan.Unread),
            page("free-bn", Phone(360, 724, language = "bn"), plan(PlanStanding.Free, left = left)),
            page("test-purchase-wide", wide, plan(PlanStanding.Ends(day, Shop.GOOGLE_PLAY), isTest = true)),
            you("plan", Phone(412, 839), renews),
            you("plan-not-paid-night", Phone(412, 839, night = true), failed),
            you("plan-not-paid-text-200", Phone(360, 724, language = "de", textScale = 2f), failed),
        )
    }

    // The row in You, the switches, and the questions. By day also what stands there after an answer that could not be kept.
    // Coach's question is the longest, so it stands for the others where the words are long.
    private fun aiServices(folder: String, phone: Phone, isWhole: Boolean = false): List<Picture> {
        fun shown(name: String, layers: Int = 0, content: @Composable () -> Unit) =
            Picture("ai-services-$folder", name, phone, layers = layers) { Shell(content) }
        val none = AiAnswers("John Doe", isCoachOn = false, isTalkOn = false, isEchoesOn = false, journalAsk = null)
        val some = none.copy(isCoachOn = true, isTalkOn = true)
        val john = Owner.Person("John", "john@example.com", isBackedUp = true, onAccount = {})

        // Its text fades out over the answers, and a letter that is half there is a step of colour off on another machine.
        fun question(name: String, feature: AiFeature, isUnkept: Boolean = false) = shown(name, layers = 1) {
            Surface(color = MaterialTheme.colorScheme.surfaceContainerLow) { AiQuestion(feature, isUnkept) {} }
        }

        val everywhere = listOf(
            shown("you") { YouPage(Appearance.System, {}, {}, {}, john, aiServices = AiServicesDoor(some) {}) },
            shown("page") { AiServicesPage(some, refused = emptyList(), isUnkept = false, { _, _ -> }, {}) },
            question("ask-coach", AiFeature.COACH),
        )
        if (!isWhole) return everywhere

        return everywhere + listOf(
            shown("page-not-kept") { AiServicesPage(none, refused = emptyList(), isUnkept = true, { _, _ -> }, {}) },
            shown("page-refused") { AiServicesPage(none, refused = listOf(AiFeature.COACH, AiFeature.ECHOES), isUnkept = false, { _, _ -> }, {}) },
            question("ask-talk", AiFeature.TALK),
            question("ask-echoes", AiFeature.ECHOES),
            question("ask-not-kept", AiFeature.COACH, isUnkept = true),
        )
    }

    private fun unfinished(name: String, phone: Phone, stand: SignInStand) = Picture("you", name, phone) {
        Shell { YouPage(Appearance.System, {}, {}, {}, unfinished = UnfinishedSignIn(stand, isUnderWay = false, {}, {}, {})) }
    }

    // The reasons for an account, the two pages with what may go wrong on them, and the question with its second half.
    // The reasons differ in their words alone, so one of them stands for all where the words are long or the room short.
    private fun emailWayIn(
        folder: String,
        phone: Phone,
        offers: List<SignInOffer> = listOf(SignInOffer.KeepPages),
    ): List<Picture> {
        val address = "john@example.com"
        val asked = listOf(CountedWork(LaneName.GYM, mapOf("session" to 2uL, "routine" to 1uL), drafts = 0uL))
        val joining = listOf(CountedWork(LaneName.JOURNAL, mapOf("page" to 3uL), drafts = 0uL))
        fun shown(name: String, layers: Int = 0, lead: ComposeUiTest.() -> Unit = {}, content: @Composable () -> Unit) =
            Picture("sign-in-$folder", name, phone, layers = layers, lead = lead) { Shell(content) }
        fun code(name: String, resendsIn: Int, isChecking: Boolean, refusal: SignInRefusal?) =
            shown(name, lead = { onNode(hasSetTextAction()).performTextReplacement("123456") }) {
                CodePage(address, resendsIn, isChecking, refusal, {}, {}, {}, {}, {})
            }
        // The corners of a dialog lie over a scrim.
        fun question(name: String, isDiscarding: Boolean) = shown(name, layers = 1) {
            JoinQuestion(asked, joining, isDiscarding, {}, {}, {}, {})
        }

        return offers.map { offer ->
            shown("offer-${offer.name.lowercase()}") {
                Surface(color = MaterialTheme.colorScheme.surfaceContainerLow) {
                    Offer(offer, isOffline = offer == SignInOffer.PickUp, SignInDoors({}), address)
                }
            }
        } + listOf(
            shown("address") { AddressPage(isSending = false, refusal = null, {}, {}) },
            shown("address-too-many-codes") { AddressPage(isSending = false, SignInRefusal.TooManyCodes, {}, {}) },
            code("code-is-checked", resendsIn = 9, isChecking = true, refusal = null),
            code("code-is-wrong", resendsIn = 0, isChecking = false, SignInRefusal.WrongCode),
            question("question", isDiscarding = false),
            question("question-discards", isDiscarding = true),
        )
    }

    // The offer and the pages with every door on them, as they stand before one is pressed, while something is done there, and after it came to nothing.
    private fun allDoors(folder: String, phone: Phone, isWhole: Boolean = false): List<Picture> {
        fun shown(name: String, layers: Int = 0, content: @Composable () -> Unit) =
            Picture("apple-$folder", name, phone, layers = layers) { Shell(content) }
        fun doors(isFinishing: Boolean = false, refusal: SignInRefusal? = null) = SignInDoors({}, onApple = {}, onGoogle = {}, isFinishing, refusal)
        fun offer(name: String, doors: SignInDoors) = shown(name, layers = 1) {
            Surface(color = MaterialTheme.colorScheme.surfaceContainerLow) { Offer(SignInOffer.PickUp, isOffline = false, doors) }
        }

        val everywhere = listOf(offer("not-finished", doors(refusal = SignInRefusal.AppleFailed)))
        if (!isWhole) return everywhere

        return everywhere + listOf(
            offer("finishing", doors(isFinishing = true)),
            offer("needs-account", doors(refusal = SignInRefusal.GoogleNeedsAccount)),
            shown("you") { YouPage(Appearance.System, {}, {}, {}, Owner.Phone(doors = doors())) },
            shown("account") { AccountPage(SignInWays("john@example.com", onAddApple = {}), Leaving.Not, {}, {}, {}) },
        )
    }

    private fun appleQuestions(folder: String, phone: Phone): List<Picture> {
        val address = "john@example.com"
        fun shown(name: String, layers: Int = 0, content: @Composable () -> Unit) =
            Picture("apple-$folder", name, phone, layers = layers) { Shell(content) }
        fun asked(name: String, question: AppleQuestion, isCreating: Boolean = false, refusal: SignInRefusal? = null) = shown(name, layers = 1) {
            Surface(color = MaterialTheme.colorScheme.surfaceContainerLow) {
                Asked(question, isCreating, refusal, AppleAnswers({}, {}, {}, {}))
            }
        }

        return listOf(
            asked("already-on-windmill", AppleQuestion.Whose),
            asked("creating", AppleQuestion.Whose, isCreating = true),
            asked("no-account", AppleQuestion.NoAccount(address), refusal = SignInRefusal.NoConnection),
            asked("again", AppleQuestion.Again),
            shown("address") { AddressPage(isSending = false, refusal = null, {}, {}, address, CodeUse.AppleAccount) },
            shown("added") { AppleAddedPage(address, "123456") },
        )
    }

    private fun shut(name: String, phone: Phone, menu: (@Composable () -> Unit)? = null) =
        Picture("store-shut", name, phone) { Shell { StoreShut(onTryAgain = {}, menu) } }

    private fun broken(name: String, phone: Phone, store: StoreOnPhone) =
        Picture("store-shut", name, phone, layers = 1) { Shell { BrokenStoreQuestion(store, onSetAside = {}, onLeave = {}) } }

    @Composable
    private fun Menu() = IconButton(works.windmill.design.R.drawable.book_2, "Journal", {})

    // Each has the mill, a round picture or an arch in it, and machines draw such edges a step apart.
    private fun picture(
        folder: String,
        name: String,
        phone: Phone,
        lead: ComposeUiTest.() -> Unit = {},
        content: @Composable () -> Unit,
    ) = Picture(folder, name, phone, layers = 1, lead = lead, content = content)

    @Composable
    private fun Shell(content: @Composable () -> Unit) = WindmillTheme(Palette.Shell, content = content)

    @Composable
    private fun InStripes(content: @Composable () -> Unit) {
        CompositionLocalProvider(LocalResources provides Striped(LocalResources.current)) { Shell(content) }
    }

    @Suppress("DEPRECATION")
    private class Striped(whole: Resources) : Resources(whole.assets, whole.displayMetrics, whole.configuration) {
        override fun getDrawable(id: Int, theme: Theme?): Drawable {
            val drawable = super.getDrawable(id, theme) as? BitmapDrawable ?: return super.getDrawable(id, theme)
            val board = Bitmap.createBitmap(drawable.bitmap.width, drawable.bitmap.height, Bitmap.Config.ARGB_8888)
            val canvas = Canvas(board)
            val band = board.height / 16f

            for (row in 0..15) {
                val paint = Paint().apply { color = if (row % 2 == 0) Color.LTGRAY else Color.GRAY }
                canvas.drawRect(0f, row * band, board.width.toFloat(), (row + 1) * band, paint)
            }

            return BitmapDrawable(this, board)
        }
    }

    @Test
    fun `the way in looks as in its pictures by day`() = pictures.assertUnchanged("day")

    @Test
    fun `the way in looks as in its pictures by night`() = pictures.assertUnchanged("night")

    @Test
    fun `the way in looks as in its pictures in Bengali`() = pictures.assertUnchanged("bn")

    @Test
    fun `a long French name makes the names of all three windows smaller`() = pictures.assertUnchanged("fr")

    @Test
    fun `the way in looks as in its pictures in Indonesian at the largest text`() = pictures.assertUnchanged("text-200")

    @Test
    fun `the way in looks as in its pictures on a small phone`() = pictures.assertUnchanged("small")

    @Test
    fun `the way in looks as in its pictures on a phone's side`() = pictures.assertUnchanged("on-its-side")

    @Test
    fun `the way in looks as in its pictures in a wide window`() = pictures.assertUnchanged("wide")

    @Test
    fun `heads and hands stay in the glass where it is cut hardest`() = pictures.assertUnchanged("glass")

    @Test
    fun `About Windmill has the same pages under a bar of its own`() = pictures.assertUnchanged("about-windmill")

    @Test
    fun `You says what this phone alone holds, and calls a tablet a device`() = pictures.assertUnchanged("you")

    @Test
    fun `a newer app is asked for with nothing lost`() = pictures.assertUnchanged("update")

    @Test
    fun `a store that cannot be opened says one thing, alone and in a room's place`() = pictures.assertUnchanged("store-shut")

    @Test
    fun `what comes back is counted in every shape of the page`() = pictures.assertUnchanged("bringing-back")

    @Test
    fun `signing in looks as in its pictures by day`() = pictures.assertUnchanged("sign-in-day")

    @Test
    fun `signing in looks as in its pictures by night`() = pictures.assertUnchanged("sign-in-night")

    @Test
    fun `signing in looks as in its pictures in Bengali`() = pictures.assertUnchanged("sign-in-bn")

    @Test
    fun `signing in looks as in its pictures in German at the largest text`() = pictures.assertUnchanged("sign-in-text-200")

    @Test
    fun `signing in looks as in its pictures on a phone's side`() = pictures.assertUnchanged("sign-in-on-its-side")

    @Test
    fun `Apple's questions look as in their pictures by day`() = pictures.assertUnchanged("apple-day")

    @Test
    fun `Apple's questions look as in their pictures by night`() = pictures.assertUnchanged("apple-night")

    @Test
    fun `Apple's questions look as in their pictures in German at the largest text`() = pictures.assertUnchanged("apple-text-200")

    @Test
    fun `AI services look as in their pictures by day`() = pictures.assertUnchanged("ai-services-day")

    @Test
    fun `AI services look as in their pictures by night`() = pictures.assertUnchanged("ai-services-night")

    @Test
    fun `AI services look as in their pictures in Bengali`() = pictures.assertUnchanged("ai-services-bn")

    @Test
    fun `AI services look as in their pictures in German at the largest text`() = pictures.assertUnchanged("ai-services-text-200")

    @Test
    fun `signing out looks as in its pictures by day`() = pictures.assertUnchanged("sign-out-day")

    @Test
    fun `signing out looks as in its pictures by night`() = pictures.assertUnchanged("sign-out-night")

    @Test
    fun `signing out looks as in its pictures in German at the largest text`() = pictures.assertUnchanged("sign-out-text-200")

    @Test
    fun `deleting the account looks as in its pictures by day`() = pictures.assertUnchanged("delete-account-day")

    @Test
    fun `deleting the account looks as in its pictures by night`() = pictures.assertUnchanged("delete-account-night")

    @Test
    fun `deleting the account looks as in its pictures in German at the largest text`() = pictures.assertUnchanged("delete-account-text-200")

    @Test
    fun `deleting the account looks as in its pictures in Bengali`() = pictures.assertUnchanged("delete-account-bn")

    @Test
    fun `deleting the account looks as in its pictures in a wide window`() = pictures.assertUnchanged("delete-account-wide")

    @Test
    fun `the plan looks as in its pictures`() = pictures.assertUnchanged("plan")

    @Test
    fun `blocked people look as in their pictures by day`() = pictures.assertUnchanged("blocked-day")

    @Test
    fun `blocked people look as in their pictures by night`() = pictures.assertUnchanged("blocked-night")

    @Test
    fun `blocked people look as in their pictures in Bengali`() = pictures.assertUnchanged("blocked-bn")

    @Test
    fun `blocked people look as in their pictures in German at the largest text`() = pictures.assertUnchanged("blocked-text-200")

    @Test
    fun `there is a picture of each and of nothing else, and together they weigh less than 6,3 MB`() =
        pictures.assertComplete(heaviest = 6_300_000)
}
