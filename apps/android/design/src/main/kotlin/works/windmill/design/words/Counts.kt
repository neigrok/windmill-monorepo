package works.windmill.design.words

import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalConfiguration
import java.math.BigDecimal
import java.text.DecimalFormat
import java.text.DecimalFormatSymbols
import java.text.NumberFormat
import java.util.Currency
import java.util.Locale

// A count as the person's language groups it, in Latin digits.
@Composable
fun number(count: Int): String {
    val language = DecimalFormatSymbols.getInstance(LocalConfiguration.current.locales[0])
    val latin = DecimalFormatSymbols(Locale.ROOT).apply { groupingSeparator = language.groupingSeparator }

    return DecimalFormat("#,##0", latin).format(count)
}

// A price as the person's language writes it, in Latin digits. A currency that this phone does not know goes by its letters.
@Composable
fun price(amount: BigDecimal, currency: String): String {
    val known = Currency.getAvailableCurrencies().find { it.currencyCode == currency } ?: return "${amount.toPlainString()} $currency"
    val language = LocalConfiguration.current.locales[0]

    val written = NumberFormat.getCurrencyInstance(language) as? DecimalFormat ?: return "${amount.toPlainString()} $currency"
    written.currency = known
    written.maximumFractionDigits = known.defaultFractionDigits.coerceAtLeast(0)
    written.minimumFractionDigits = written.maximumFractionDigits
    written.decimalFormatSymbols = written.decimalFormatSymbols.apply { zeroDigit = '0' }

    return written.format(amount)
}
