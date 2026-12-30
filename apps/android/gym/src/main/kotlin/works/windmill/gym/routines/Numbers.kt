package works.windmill.gym.routines

import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalConfiguration
import java.text.DecimalFormat
import java.text.DecimalFormatSymbols
import java.util.Locale

private const val MINUS = '−'

// Loads as a person's language writes them, in Latin digits, and as they are typed. A keyboard may have only the other
// language's decimal mark, so either is taken for the one that is shown.
class Numbers(locale: Locale, private val decimals: Int) {
    private val theirs = DecimalFormatSymbols.getInstance(locale)
    val mark = theirs.decimalSeparator

    private val format = latin("0")
    private val sum = latin("#,##0")

    private fun latin(pattern: String) = DecimalFormat(pattern).apply {
        decimalFormatSymbols = DecimalFormatSymbols(Locale.ROOT).apply {
            decimalSeparator = mark
            groupingSeparator = theirs.groupingSeparator
        }
        maximumFractionDigits = decimals
    }

    fun load(kg: Double): String = format.format(kg).replace('-', MINUS)

    // 102.5 kg, which no line's end takes apart.
    fun load(kg: Double, unit: String): String = "${load(kg)}\u00A0$unit"

    // By how much a key changes a load: +2.5.
    fun step(kg: Double): String = if (kg > 0) "+${load(kg)}" else load(kg)

    // The kilograms of a whole workout, with a mark at the thousands.
    fun volume(kg: Double): String = sum.format(kg)

    // None where no number is typed yet: an empty field is no load, and never a load of 0.
    fun typedLoad(text: String): Double? =
        text.replace(MINUS, '-').replace(mark, '.').toDoubleOrNull()?.plus(0.0)

    // Takes no letter that would make something else than a load of it.
    fun loadInput(longest: Int, isSigned: Boolean): InputTransformation {
        val sign = if (isSigned) "$MINUS?" else ""
        val fits = Regex("$sign\\d{0,$longest}(\\Q$mark\\E\\d{0,$decimals})?")

        return InputTransformation {
            for (at in 0 until length) {
                val shown = when (charAt(at)) {
                    ',', '.' -> mark
                    '-' -> MINUS
                    else -> continue
                }
                if (charAt(at) != shown) replace(at, at + 1, shown.toString())
            }
            if (!fits.matches(asCharSequence())) revertAllChanges()
        }
    }
}

// A count that is typed, whatever else the keyboard has.
internal fun countInput(longest: Int) = InputTransformation {
    if (length > longest || !asCharSequence().all { it in '0'..'9' }) revertAllChanges()
}

@Composable
internal fun numbers(limits: Limits): Numbers {
    val locale = LocalConfiguration.current.locales[0]

    return remember(locale, limits) { Numbers(locale, limits.loadDecimals) }
}
