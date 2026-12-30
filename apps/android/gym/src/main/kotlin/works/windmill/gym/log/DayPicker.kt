package works.windmill.gym.log

import android.content.res.Configuration
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DatePicker
import androidx.compose.material3.DatePickerDefaults
import androidx.compose.material3.DatePickerDialog
import androidx.compose.material3.DisplayMode
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.SelectableDates
import androidx.compose.material3.Text
import androidx.compose.material3.rememberDatePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.stringResource
import java.time.Duration
import java.time.LocalDate
import java.util.Locale
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.theme.Space
import works.windmill.design.theme.onItsSide
import works.windmill.gym.R

private val DayLength = Duration.ofDays(1).toMillis()

// Material counts a day by its midnight in UTC.
private val LocalDate.utcMs get() = toEpochDay() * DayLength

// Material's own calendar, up to today. On a phone that lies on its side there is no room for a month, so the day is typed.
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun DayPicker(day: LocalDate, today: LocalDate, onChoose: (LocalDate) -> Unit, onClose: () -> Unit) {
    CompositionLocalProvider(LocalConfiguration provides inLatinDigits(LocalConfiguration.current)) {
        val picked = rememberDatePickerState(
            initialSelectedDateMillis = day.utcMs,
            yearRange = DatePickerDefaults.YearRange.first..today.year,
            initialDisplayMode = if (onItsSide) DisplayMode.Input else DisplayMode.Picker,
            selectableDates = remember(today) { Until(today) },
        )
        val chosen = picked.selectedDateMillis

        DatePickerDialog(
            onDismissRequest = onClose,
            confirmButton = {
                Button(
                    stringResource(R.string.use_date),
                    onClick = { chosen?.let { onChoose(LocalDate.ofEpochDay(it / DayLength)) } },
                    style = ButtonStyle.Text,
                    size = ButtonSize.Small,
                    state = if (chosen == null) ButtonState.Disabled else ButtonState.Enabled,
                )
            },
            dismissButton = {
                Button(stringResource(Design.string.cancel), onClose, style = ButtonStyle.Text, size = ButtonSize.Small)
            },
        ) {
            // Material would guess the colour of its words from the dialog's ground, which it shares with another role.
            CompositionLocalProvider(LocalContentColor provides MaterialTheme.colorScheme.onSurface) {
                DatePicker(
                    picked,
                    Modifier.verticalScroll(rememberScrollState()),
                    dateFormatter = remember { DatePickerDefaults.dateFormatter(selectedDateSkeleton = "EEEMMMd") },
                    colors = DatePickerDefaults.colors(headlineContentColor = MaterialTheme.colorScheme.onSurface),
                    title = {
                        Text(
                            stringResource(R.string.weigh_in_date),
                            Modifier.padding(start = Space.group, top = Space.side, end = Space.line),
                            style = MaterialTheme.typography.labelLarge,
                        )
                    },
                )
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
private class Until(private val last: LocalDate) : SelectableDates {
    override fun isSelectableDate(utcTimeMillis: Long) = utcTimeMillis <= last.utcMs

    override fun isSelectableYear(year: Int) = year <= last.year
}

// The numbers of the calendar are written as all others in the app.
@Composable
private fun inLatinDigits(phone: Configuration): Configuration = remember(phone) {
    val latin = Locale.Builder().setLocale(phone.locales[0]).setUnicodeLocaleKeyword("nu", "latn").build()
    Configuration(phone).apply { setLocale(latin) }
}
