package works.windmill.platform.i18n

import android.icu.text.PluralRules
import android.os.Bundle
import android.os.Parcel
import androidx.compose.material3.Text
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.compose.ui.test.onNodeWithText
import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import works.windmill.platform.R
import works.windmill.platform.spelled

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35])
class WordsTests {
    @get:Rule val compose = createComposeRule()

    private val counts = listOf(0, 1, 2, 3, 4, 5, 11, 12, 21, 22, 25, 100, 101, 102, 111, 1_000_001)

    private fun deleted(count: Int): String =
        if (count == 1) "1 change on this phone hasn’t been confirmed by your account. It is deleted too."
        else "${"%,d".format(Locale.US, count)} changes on this phone haven’t been confirmed by your account. They are deleted too."

    private fun counted(count: Int) = Words.Counted(R.plurals.platform_delete_unconfirmed_changes, count, listOf(count))

    // A system language the app does not ship falls back to English, and so do its plural categories.
    @Test fun aPluralReadsInEnglishUnderEveryLanguageTheAppDoesNotShip() {
        for (system in listOf("en-rUS", "ar", "ar-rEG", "uk", "pl", "ja", "b+sr+Latn")) {
            RuntimeEnvironment.setQualifiers(system)
            val context = RuntimeEnvironment.getApplication()
            assertEquals(system, counts.map(::deleted), counts.map { context.pluralString(R.plurals.platform_delete_unconfirmed_changes, it, it) })
            assertEquals(system, counts.map(::deleted), counts.map { counted(it).spelled() })
        }
    }

    @Test fun theSystemsOwnRulesWouldSayOneChangeForTwentyOneInUkrainian() {
        RuntimeEnvironment.setQualifiers("uk")
        val resources = RuntimeEnvironment.getApplication().resources
        assertEquals(
            "21 change on this phone hasn’t been confirmed by your account. It is deleted too.",
            resources.getQuantityString(R.plurals.platform_delete_unconfirmed_changes, 21, "21"),
        )
    }

    // A shipped language picks its own categories, whatever words its forms hold: under Russian, 21 takes the form 1 takes
    // and 25 the form 5 takes, where English rules would give 21 the form of 2.
    @Test fun aShippedLanguagePicksItsOwnPluralCategories() {
        RuntimeEnvironment.setQualifiers("ru")
        val context = RuntimeEnvironment.getApplication()
        val rules = PluralRules.forLocale(Locale.forLanguageTag("ru"))
        val sample = mapOf("one" to 1, "few" to 2, "many" to 5)
        fun said(count: Int) = context.pluralString(R.plurals.platform_delete_unconfirmed_changes, count, "N")
        assertEquals(counts.map { said(sample.getValue(rules.select(it.toDouble()))) }, counts.map(::said))
        assertEquals(listOf("one", "one", "few", "many"), listOf(1, 21, 22, 25).map { rules.select(it.toDouble()) })
    }

    @Test fun aComposedPluralReadsInEnglishUnderArabic() {
        RuntimeEnvironment.setQualifiers("ar")
        compose.setContent {
            Text(pluralString(R.plurals.platform_sign_out_unconfirmed_changes, 21, 21.toString()))
        }
        compose.onNodeWithText(
            "21 changes haven’t been confirmed by your account yet. Keep them on this phone until you sign in again, or discard them from this phone.",
        ).assertExists()
    }

    @Test fun wordsInsideAMessageAreSpelledFirstAndPlainTextStandsAsWritten() {
        assertEquals("Ada Lovelace · Cancel · 2 changes on this phone haven’t been confirmed by your account. They are deleted too.",
            listOf(Words.Plain("Ada Lovelace"), Words.Message(R.string.platform_cancel), counted(2)).joined().spelled())
        assertEquals("Ada Lovelace", listOf(Words.Plain("Ada Lovelace")).joined().spelled())
        assertNull(emptyList<Words>().joined())
        assertEquals("100% synced", Words.Plain("100% synced").spelled())
    }

    // Saved state carries Words through a Bundle and a Parcel; what comes back is equal and says the same.
    @Test fun wordsComeBackFromSavedStateAsTheyWent() {
        val said = listOf(
            Words.Plain("Ada Lovelace"),
            Words.Message(R.string.platform_cancel),
            counted(21),
            Words.Message(R.string.platform_words_joined, listOf(Words.Plain("Ada Lovelace"), Words.Message(R.string.platform_words_joined, listOf(counted(1), "kept")))),
        )
        for (words in said) {
            val parcel = Parcel.obtain()
            parcel.writeBundle(Bundle().apply { putSerializable("words", words) })
            parcel.setDataPosition(0)
            val back = parcel.readBundle(Words::class.java.classLoader)!!.getSerializable("words", Words::class.java)
            parcel.recycle()
            assertEquals(words, back)
            assertEquals(words.spelled(), back.spelled())
        }
    }
}
