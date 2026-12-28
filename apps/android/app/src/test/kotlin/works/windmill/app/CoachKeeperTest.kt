package works.windmill.app

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import works.windmill.gym.coach.Ended
import works.windmill.gym.coach.NoteDraft
import works.windmill.gym.coach.NoteRefusal

class CoachKeeperTest {
    @get:Rule
    val phone = TemporaryFolder()

    // An editor may have been open for long, and the app ended under it, so the note is held against the text it began with.
    @Test
    fun `a note is not written over one that changed or went away while it was open`() = runBlocking {
        val device = phoneDevice(phone.root)
        val keeper = CoachKeeper(StoredCoach(device), NewestGym(StoredGym(device), NothingOutside), LibraryWorkoutRules(device)::now)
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
}
