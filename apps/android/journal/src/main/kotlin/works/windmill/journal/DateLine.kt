package works.windmill.journal

import android.icu.text.DateFormat
import android.icu.util.TimeZone
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import java.time.LocalDate
import java.time.LocalTime
import java.time.ZoneOffset
import java.util.Date
import java.util.Locale

// A page's day in capitals, with the names of its language in the order that it writes them: SAT 26 SEP.
@Composable
fun DateLine(day: LocalDate, modifier: Modifier = Modifier) {
    val language = LocalConfiguration.current.locales[0]
    val line = stringResource(
        R.string.date_line,
        day.named(DateFormat.ABBR_WEEKDAY, language),
        day.dayOfMonth.toString(),
        day.named(DateFormat.ABBR_MONTH, language),
    )

    Text(
        line.uppercase(language),
        modifier = modifier.semantics { heading() },
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.labelMedium,
    )
}

private fun LocalDate.named(part: String, language: Locale): String {
    val names = DateFormat.getInstanceForSkeleton(part, language)
    names.timeZone = TimeZone.GMT_ZONE

    return names.format(Date.from(atTime(LocalTime.NOON).toInstant(ZoneOffset.UTC)))
}
