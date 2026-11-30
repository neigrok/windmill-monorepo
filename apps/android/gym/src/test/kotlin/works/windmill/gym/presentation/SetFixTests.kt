package works.windmill.gym.presentation

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import works.windmill.gym.spelled
import works.windmill.gym.string
import works.windmill.gym.R

// A fix names ONLY what it changes, because a set has no concurrency guard: a sheet that wrote its
// whole state would silently clobber a note another device wrote while it stood open. `note = ""`
// clears a note.
//
// The set note's own bytes are pinned here beside it — the bound and the counter. Every one of those
// is a byte assertion and not a shape assertion, because a rewording is the drift they exist to fail
// the build over.
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class SetFixTests {
    private val stored = TrainingSet(
        id = "set_1",
        exerciseId = "bench-press",
        weightKg = 82.5,
        reps = 5,
        note = "felt heavy",
        completedAtMs = 1_000,
    )

    @Test
    fun aSheetOpenedAndClosedWithNothingTouchedNamesNothing() {
        val fix = SetFix(stored, weightKg = 82.5, reps = 5, note = "felt heavy")

        assertEquals(SetFix(), fix)
        assertFalse(fix.moves(stored))
        assertEquals(stored, fix.corrected(stored))
    }

    @Test
    fun onlyTheFieldThatMovedIsNamed() {
        val fix = SetFix(stored, weightKg = 85.0, reps = 5, note = "felt heavy")

        assertEquals(SetFix(weightKg = 85.0), fix)
        assertEquals("nothing else moved", stored.copy(weightKg = 85.0), fix.corrected(stored))
    }

    @Test
    fun clearingANoteNamesAnEmptyNote() {
        val fix = SetFix(stored, weightKg = 82.5, reps = 5, note = "")

        assertEquals(SetFix(note = ""), fix)
        assertEquals(stored.copy(note = ""), fix.corrected(stored))
    }

    @Test
    fun everyFieldAtOnceIsOneFix() {
        val fix = SetFix(stored, weightKg = 100.0, reps = 3, note = "back-off")

        assertEquals(SetFix(100.0, 3, "back-off"), fix)
        assertEquals(stored.copy(weightKg = 100.0, reps = 3, note = "back-off"), fix.corrected(stored))
    }

    // A weight that moves less than the ladder's own grid did not move.
    @Test
    fun theWeightIsReadOnTheLaddersGridAndNotOffRawDoubles() {
        val drifted = SetFix(stored, weightKg = 82.5000001, reps = 5, note = "felt heavy")
        assertEquals(SetFix(), drifted)
    }

    // An owed correction is the one place a whole row is restated: the phone's copy must land on the
    // account entire, so a note the lifter cleared on this device is named rather than omitted.
    @Test
    fun anOwedCorrectionRestatesTheWholeStoredRowRatherThanADiff() {
        assertEquals(SetFix(82.5, 5, ""), SetFix(stored.copy(note = "")))
    }

    @Test
    fun theNoteBoundIsCountedInBytesAndNotInCharacters() {
        val ascii = "a".repeat(SetNote.maxBytes)
        assertFalse(SetNote.overlong(ascii))
        assertTrue(SetNote.overlong(ascii + "a"))

        // Four bytes each: 1000 of them is exactly the bound, and 1001 is over it while `length`
        // still says 2002 — well under 4000 by the count a naive check would make.
        val emoji = "🏋".repeat(1_000)
        assertFalse(SetNote.overlong(emoji))
        assertTrue(SetNote.overlong(emoji + "🏋"))
        assertTrue("and a length check would have let it through",
            (emoji + "🏋").length < SetNote.maxBytes)
    }

    @Test
    fun theSessionRowPrintsTheNoteAndNothingWhereThereIsNone() {
        assertEquals("felt heavy", SetNote.printed("  felt heavy "))
        assertNull(SetNote.printed(""))
        assertNull("a note of nothing but spaces is not a note", SetNote.printed("   "))
    }

    // Said in the shape the notes bound already ships — `a note runs to 500 bytes` — rather than a
    // complaint about what was typed. It states the rule, so a lifter knows what to type instead.
    @Test
    fun anOverlongSetNoteIsRefusedWithTheRuleAndNotWithAComplaint() {
        assertEquals("A set note runs to 4000 bytes.", string(R.string.gym_fix_note_too_long))
        assertEquals(4000, SetNote.maxBytes)
        assertFalse("it never scolds", string(R.string.gym_fix_note_too_long).contains("too long"))
        assertTrue("and the bound it names is the bound it keeps",
            SetNote.overlong("a".repeat(SetNote.maxBytes + 1)))
        assertFalse(SetNote.overlong("a".repeat(SetNote.maxBytes)))
    }

    // D10. A byte counter over its bound goes alarm WHEREVER it is drawn — the note editor already
    // does it, and the set note is the same shape one screen away. One room may not draw two rules
    // for one shape.
    @Test
    fun theSetNoteCounterIsTheNoteEditorsCounterOneScreenAway() {
        assertNull("chrome only in the last fifth", SetNote.counter("a".repeat(3_199)))
        assertEquals("3200 of 4000 bytes", SetNote.counter("a".repeat(3_200)).spelled())
        assertEquals("4000 of 4000 bytes", SetNote.counter("a".repeat(4_000)).spelled())
        assertEquals("4001 of 4000 bytes", SetNote.counter("a".repeat(4_001)).spelled())

        assertEquals("the threshold is the last fifth of the bound, as the editor's is",
            SetNote.maxBytes * 4 / 5, SetNote.counterFrom)
        assertEquals("the editor's own counter, past its own bound", "501 of 500 bytes",
            Notes.bytesCounter("b".repeat(501)).spelled())
        assertEquals("and the same words one screen away", "4001 of 4000 bytes",
            SetNote.counter("b".repeat(4_001)).spelled())

        assertEquals("counted in bytes and not in characters — one emoji is four",
            "3200 of 4000 bytes", SetNote.counter("🏋".repeat(800)).spelled())
        assertTrue("and the counter and the refusal flip on the SAME byte",
            (3_995..4_005).all {
                (SetNote.counter("a".repeat(it)).spelled()!!.startsWith("${it} of") &&
                    SetNote.overlong("a".repeat(it)) == (it > SetNote.maxBytes))
            })
    }
}
