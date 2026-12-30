package works.windmill.gym.nottaken

import androidx.compose.foundation.layout.Column
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.TimeInput
import androidx.compose.material3.TimePicker
import androidx.compose.material3.TimePickerDialog
import androidx.compose.material3.rememberTimePickerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import java.time.LocalDate
import java.time.LocalDateTime
import java.time.LocalTime
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.theme.largeText
import works.windmill.design.theme.onItsSide
import works.windmill.design.words.Dates
import works.windmill.gym.R
import works.windmill.gym.log.DayPicker

private enum class Picker { Day, Time }

internal class MomentPickers(val onDay: () -> Unit, val onTime: () -> Unit)

// Material's calendar and clock over an instant, each opened by itself and leaving the other's part as it is.
@Composable
internal fun rememberMomentPickers(at: LocalDateTime, today: LocalDate, onChoose: (LocalDateTime) -> Unit): MomentPickers {
    var open by rememberSaveable { mutableStateOf<Picker?>(null) }

    val choose = { chosen: LocalDateTime ->
        open = null
        onChoose(chosen)
    }
    when (open) {
        Picker.Day -> DayPicker(at.toLocalDate(), today, onChoose = { choose(it.atTime(at.toLocalTime())) }, onClose = { open = null })
        Picker.Time -> ClockPicker(at.toLocalTime(), onChoose = { choose(at.toLocalDate().atTime(it)) }, onClose = { open = null })
        null -> Unit
    }

    return MomentPickers(onDay = { open = Picker.Day }, onTime = { open = Picker.Time })
}

// On a phone that lies on its side there is no room for a dial, and in large text it would not fit, so the time is typed.
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun ClockPicker(time: LocalTime, onChoose: (LocalTime) -> Unit, onClose: () -> Unit) {
    val picked = rememberTimePickerState(time.hour, time.minute, Dates.hasWholeDay(LocalContext.current))

    val use = @Composable {
        Button(
            stringResource(R.string.use_time),
            onClick = { onChoose(LocalTime.of(picked.hour, picked.minute)) },
            style = ButtonStyle.Text,
            size = ButtonSize.Small,
        )
    }
    val cancel = @Composable {
        Button(stringResource(Design.string.cancel), onClose, style = ButtonStyle.Text, size = ButtonSize.Small)
    }

    // Material sets its two buttons side by side at any width, where a long word in large text would break letter by letter.
    val stacked = largeText
    TimePickerDialog(
        onDismissRequest = onClose,
        confirmButton = {
            if (stacked) {
                Column(horizontalAlignment = Alignment.End) {
                    use()
                    cancel()
                }
            } else {
                use()
            }
        },
        dismissButton = cancel.takeUnless { stacked },
        title = {},
    ) { if (onItsSide || largeText) TimeInput(picked) else TimePicker(picked) }
}
