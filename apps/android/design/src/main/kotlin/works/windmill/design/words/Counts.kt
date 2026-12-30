package works.windmill.design.words

import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalConfiguration
import java.text.DecimalFormat
import java.text.DecimalFormatSymbols
import java.util.Locale

// A count as the person's language groups it, in Latin digits.
@Composable
fun number(count: Int): String {
    val language = DecimalFormatSymbols.getInstance(LocalConfiguration.current.locales[0])
    val latin = DecimalFormatSymbols(Locale.ROOT).apply { groupingSeparator = language.groupingSeparator }

    return DecimalFormat("#,##0", latin).format(count)
}
