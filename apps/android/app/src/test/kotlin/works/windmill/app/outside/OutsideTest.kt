package works.windmill.app.outside

import android.app.Application
import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Intent
import android.content.pm.ShortcutManager
import androidx.savedstate.serialization.decodeFromSavedState
import java.time.Duration
import java.time.Instant
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import works.windmill.app.GymKeeper
import works.windmill.app.LibraryRules
import works.windmill.app.LibraryWorkoutRules
import works.windmill.app.R
import works.windmill.app.StoredGym
import works.windmill.app.StoredGymCoach
import works.windmill.app.UnsteadyGym
import works.windmill.app.behind.BehindService
import works.windmill.app.behind.WorkBehind
import works.windmill.app.libraryWeights
import works.windmill.app.phoneDevice
import works.windmill.app.sharesNothing
import works.windmill.gym.GymWay
import works.windmill.gym.outside.WorkoutCard
import works.windmill.gym.routines.Kept
import works.windmill.gym.routines.PlanLine
import works.windmill.gym.routines.RoutineSave
import works.windmill.gym.routines.SetTarget
import works.windmill.gym.workout.Lift
import works.windmill.gym.workout.NewSet
import works.windmill.gym.workout.Outcome
import works.windmill.gym.workout.Place
import works.windmill.gym.workout.Workout
import works.windmill.gym.workout.WorkoutRules
import works.windmill.gym.workout.WorkoutStore

// Over the library and a store of its own, as in the app. What Android shows is asked of Android.
@RunWith(RobolectricTestRunner::class)
class OutsideTest {
    @get:Rule
    val phone = TemporaryFolder()

    private val app: Application = RuntimeEnvironment.getApplication()
    private val manager = app.getSystemService(NotificationManager::class.java)

    // How much later it is than the phone's clock says. A person rests, and a test does not wait.
    private var later = Duration.ofMinutes(1)

    // One process of the app. It has read nothing until it is asked to.
    private inner class Process(scope: CoroutineScope) {
        private val device = phoneDevice(phone.root)
        val store = UnsteadyGym(StoredGym(device))
        val notice = NoticeKeeper(device, device.Lane())
        val outside = Outside(app, LibraryRules, notice, device::now)
        private val rules = object : WorkoutRules by LibraryWorkoutRules(device) {
            override fun now(): Instant = device.now().plus(later)
        }
        val gym = GymKeeper(store, StoredGymCoach(device), LibraryRules, rules, ::libraryWeights, outside, { sharesNothing(scope) }, scope)
        val acts = OutsideActs(gym, outside, notice)

        val work: WorkoutStore get() = checkNotNull(gym.gym?.workouts).work.store
        val open: Workout? get() = checkNotNull(gym.gym?.workouts).open

        // Answers the workout.
        suspend fun start(vararg lines: PlanLine): String {
            gym.readOnce()
            val id = checkNotNull(gym.newRoutineId())
            assertEquals(Kept.Made, gym.save(RoutineSave(null, id, "Big day", lines.toList(), emptyList())))

            return (work.start(id) as Outcome.Made).workout
        }
    }

    private val squats = PlanLine("back-squat", List(2) { SetTarget(reps = 5, loadKg = 80.0) }, restSeconds = 90)
    private val rows = PlanLine("bench-press", listOf(SetTarget(reps = 8, loadKg = 40.0)))

    private val notification: Notification? get() = shadowOf(manager).allNotifications.singleOrNull()

    private fun Notification.said(what: String) = extras.getCharSequence(what)?.toString()

    // Its title, its words, its actions and the words beside the app's name.
    private val shown: List<Any?>?
        get() = notification?.run {
            listOf(
                said(Notification.EXTRA_TITLE),
                said(Notification.EXTRA_BIG_TEXT),
                actions.map { "${it.title}" },
                said(Notification.EXTRA_SUB_TEXT),
            )
        }

    private val logSet: PendingIntent get() = checkNotNull(notification).actions.first().actionIntent

    // What a tap on it brings to the receiver.
    private val PendingIntent.card: WorkoutCard
        get() {
            val written = shadowOf(this).savedIntent.getBundleExtra("card")

            return decodeFromSavedState(WorkoutCard.serializer(), checkNotNull(written))
        }
    private val card get() = logSet.card

    private val both = listOf("Log set", "Open")

    @Test
    fun `sets are logged by processes that have just begun, each once, and the card walks on to the next movement`() = runBlocking {
        val workout = Process(this).start(squats, rows)
        assertEquals(listOf("80\u00A0kg × 5", "Back Squat · Set 1 of 2", both, "Big day"), shown)
        val tapped = logSet
        val first = tapped.card

        Process(this).acts.log(first)
        assertEquals(first, tapped.card)
        assertEquals(listOf("80\u00A0kg × 5", "Back Squat · Set 2 of 2\nRest target 1:30", both, "Big day"), shown)

        // A second tap on the card as it was, and one that lands on the next card as it comes.
        later = Duration.ZERO
        Process(this).acts.log(first)
        Process(this).acts.log(card)
        assertEquals("Back Squat · Set 2 of 2\nRest target 1:30", shown?.get(1))

        // What is logged already is not said to have failed.
        later = Duration.ofMinutes(1)
        Process(this).acts.log(first)
        assertEquals("80\u00A0kg × 5", shown?.first())

        Process(this).acts.log(card)
        assertEquals(listOf("40\u00A0kg × 8", "Bench Press · Set 1 of 1", both, "Big day"), shown)

        val opened = Process(this)
        opened.gym.readOnce()
        val lifted = checkNotNull(opened.open).movements.map { movement -> movement.logged.map { it.lift } }
        assertEquals(listOf(List(2) { Lift(80.0, 5) }, emptyList()), lifted)
        assertEquals(workout, opened.open?.id)
    }

    @Test
    fun `a card that is old by now logs nothing, and says so where the workout goes on`() = runBlocking {
        val process = Process(this)
        val workout = process.start(squats)
        val old = card

        val other = NewSet("back-squat", 1, Lift(90.0, 3))
        assertEquals(Outcome.Made(workout), process.work.log(workout, other, movesOn = false))
        process.acts.log(old)
        val changed = listOf("Nothing logged", "The workout changed. Check the current set.", listOf("Open"), "Big day")
        assertEquals(changed, shown)
        assertEquals(1, process.open?.countOfSets)

        // As the app is opened the card tells what stands again.
        process.gym.readNow()
        assertEquals("90\u00A0kg × 3", shown?.first())

        assertEquals(Outcome.Made(workout), process.work.finish(workout))
        assertEquals(null, shown)
        Process(this).acts.log(old)
        process.acts.log(old)
        assertEquals(null, shown)
    }

    @Test
    fun `a set that could not be written is said to be not logged, and may be tried again`() = runBlocking {
        Process(this).start(squats)
        val tapped = card
        val again = listOf("Nothing logged", "Gym could not save this change. Try again.", both, "Big day")

        val shut = Process(this)
        shut.store.opens = false
        shut.acts.log(tapped)
        assertEquals(again, shown)

        shut.store.opens = true
        shut.store.writes = false
        shut.acts.log(tapped)
        assertEquals(again, shown)

        Process(this).acts.log(card)
        assertEquals(listOf("80\u00A0kg × 5", "Back Squat · Set 2 of 2\nRest target 1:30", both, "Big day"), shown)
    }

    @Test
    fun `what is changed on the rack is what the card shows and logs`() = runBlocking {
        val process = Process(this)
        val workout = process.start(squats, rows)

        process.work.keepPlace(workout, Place("bench-press", isHidden = true), NewSet("bench-press", 1, Lift(42.5, 6)))
        assertEquals(listOf("42.5\u00A0kg × 6", "Bench Press · Set 1 of 1"), shown?.take(2))

        Process(this).acts.log(card)
        process.gym.readNow()
        assertEquals(listOf(Lift(42.5, 6)), process.open?.movement("bench-press")?.logged?.map { it.lift })
    }

    @Test
    fun `a card that was swiped away stays away for its workout alone, and comes again when it is asked for`() = runBlocking {
        val process = Process(this)
        val workout = process.start(squats)
        manager.cancelAll()
        process.acts.swipedAway(workout)

        val next = Process(this)
        next.gym.readOnce()
        assertEquals(listOf(null, true), listOf(shown, next.notice.isOffIn(workout)))

        next.notice.switchedOn()
        next.outside.redraw()
        assertEquals("80\u00A0kg × 5", shown?.first())

        next.acts.swipedAway(workout)
        assertEquals(Outcome.Made(workout), next.work.finish(workout))
        next.work.start(routine = null)
        assertEquals(listOf("Free workout", "Pick a movement in the app.", listOf("Open"), null), shown)
    }

    @Test
    fun `the card is silent, ends with the workout, and shows a locked phone that hides the routine and the clock alone`() = runBlocking {
        val process = Process(this)
        process.start(squats)
        val card = checkNotNull(notification)
        val public = card.publicVersion
        val since = checkNotNull(process.open).startedAt.toEpochMilli()

        val hidden = listOf(public.said(Notification.EXTRA_TITLE), public.said(Notification.EXTRA_TEXT), public.actions, public.`when`)
        assertEquals(listOf("Big day", null, null, since), hidden)
        assertEquals(Notification.VISIBILITY_PRIVATE, card.visibility)
        assertEquals(List(2) { true }, listOf(card, public).map { it.extras.getBoolean(Notification.EXTRA_SHOW_CHRONOMETER) })

        val channel = manager.getNotificationChannel(card.channelId)
        assertEquals(listOf(null, false, 3), listOf(channel.sound, channel.shouldVibrate(), channel.importance))
        assertTrue(card.flags and Notification.FLAG_ONGOING_EVENT != 0 && card.flags and Notification.FLAG_ONLY_ALERT_ONCE != 0)
        assertTrue("${card.timeoutAfter} ms", card.timeoutAfter in 1..Duration.ofHours(4).toMillis())
    }

    @Test
    fun `the launcher offers the routine at hand, and the workout while one is under way`() = runBlocking {
        val shortcuts = app.getSystemService(ShortcutManager::class.java)
        fun offered() = shortcuts.dynamicShortcuts.map { "${it.shortLabel}" to Way.asked(checkNotNull(it.intent), null) }

        val process = Process(this)
        val workout = process.start(squats)
        assertEquals(listOf("Open workout" to Way.InGym(GymWay.OpenWorkout(workout))), offered())

        assertEquals(Outcome.Made(workout), process.work.finish(workout))
        val routine = checkNotNull(process.gym.gym).program.routines.single()
        assertEquals(listOf("Start Big day" to Way.InGym(GymWay.Start(routine.id))), offered())

        assertTrue(process.gym.delete(routine.id))
        assertEquals(emptyList<Any>(), offered())
    }

    // A phone keeps these for as long as the app is on it: the icon and the tile where a person put them, a shortcut that they pinned, what they chose for the notification, the job that waits for the network. Under another name each of them is gone, or somebody else's.
    @Test
    fun `what a phone knows by its name keeps the name it had in the first version`() = runBlocking {
        Process(this).start(squats)

        val icon = checkNotNull(app.packageManager.getLaunchIntentForPackage(app.packageName)?.component)
        val classes = listOf(icon.className, WorkoutTile::class.java.name, BehindService::class.java.name)
        assertEquals(
            listOf("works.windmill.app.MainActivity", "works.windmill.app.outside.WorkoutTile", "works.windmill.app.behind.BehindService"),
            classes,
        )
        assertEquals("workout" to 1, notification?.channelId to WorkBehind.NUMBER)

        val fixed = app.resources.getXml(R.xml.shortcuts)
        while (fixed.name != "shortcut") fixed.next()
        val moving = app.getSystemService(ShortcutManager::class.java).dynamicShortcuts.single()
        val ids = listOf(fixed.getAttributeValue("http://schemas.android.com/apk/res/android", "shortcutId"), moving.id)
        assertEquals(listOf("write", "gym"), ids)

        fun pinned(action: String) = Intent("works.windmill.app.$action").setClassName(app, "works.windmill.app.FromOutside").putExtra("id", "first")
        val led = listOf("WRITE_TONIGHT", "OPEN_WORKOUT", "START_ROUTINE", "ROUTINES").map { Way.asked(pinned(it), null) }
        val ways = listOf(GymWay.OpenWorkout("first"), GymWay.Start("first"), GymWay.Routines).map(Way::InGym)
        assertEquals(listOf(Way.WriteTonight) + ways, led)
    }
}
