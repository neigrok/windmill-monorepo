package works.windmill.app

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.coach.AskedPicture
import works.windmill.coach.FieldKey
import works.windmill.gym.coach.Ended
import works.windmill.gym.coach.NoteDraft
import works.windmill.gym.coach.NoteRefusal

class GymCoachKeeperTest {
    @get:Rule
    val phone = TemporaryFolder()

    // An editor may have been open for long, and the app ended under it, so the note is held against the text it began with.
    @Test
    fun `a note is not written over one that changed or went away while it was open`() = runBlocking {
        val device = phoneDevice(phone.root)
        val keeper = GymCoachKeeper(StoredGymCoach(device), NewestGym(StoredGym(device), NothingOutside), LibraryWorkoutRules(device)::now)
        suspend fun notes() = checkNotNull(checkNotNull(keeper.talks).notes()).all
        keeper.readAgain()

        val big = NoteDraft.new(checkNotNull(keeper.newNoteId()), hint = null).copy(text = "Big goal")
        assertEquals(Ended.Done, keeper.keep(big))

        val here = NoteDraft.over(notes().single()).copy(text = "Bigger goal")
        val elsewhere = NoteDraft.over(notes().single()).copy(text = "Other goal")
        assertEquals(Ended.Done, keeper.keep(elsewhere))
        assertEquals(Ended.Refused(NoteRefusal.ChangedElsewhere), keeper.keep(here))
        assertEquals(listOf("Other goal"), notes().map { it.text })

        val late = NoteDraft.over(notes().single()).copy(text = "Last goal")
        assertEquals(Ended.Done, keeper.deleteNote(big.id))
        assertEquals(Ended.Refused(NoteRefusal.Gone), keeper.keep(late))
        assertEquals(emptyList<String>(), notes().map { it.text })
    }

    // What was typed is nobody's but the conversation's, and its photo goes with it once.
    @Test
    fun `a question that is not sent is there again after the app was ended, with its photo`() = runBlocking {
        val chosen = AskedPicture.Chosen("a-photo-of-a-big-program", "image/png", byteArrayOf(1, 2), byteArrayOf(3))
        fun keeper() = phoneDevice(phone.root).let { GymCoachKeeper(StoredGymCoach(it), NewestGym(StoredGym(it), NothingOutside), LibraryWorkoutRules(it)::now) }

        val field = checkNotNull(keeper().question(FieldKey()))
        assertEquals(true, field.keep("Big goal", chosen))
        assertEquals(true, field.keep("Bigger goal", AskedPicture.Kept(chosen.id)))

        val again = checkNotNull(keeper().question(FieldKey()))
        assertEquals("Bigger goal" to listOf<Byte>(1, 2), again.text to again.picture?.bytes?.toList())
        assertEquals(true, again.keep("", picture = null))

        val emptied = checkNotNull(keeper().question(FieldKey()))
        assertEquals("" to null, emptied.text to emptied.picture)
    }
}
