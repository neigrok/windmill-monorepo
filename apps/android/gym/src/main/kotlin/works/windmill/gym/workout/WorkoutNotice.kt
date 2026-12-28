package works.windmill.gym.workout

import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.IconButton
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.theme.Space
import works.windmill.gym.R

// The workout's notification, as far as the workout itself has to speak of it: whether its person is asked to have one, and
// whether they have swiped it away.
class WorkoutNotice(
    val isAsked: Boolean,
    val isOff: Boolean,
    // The question has been seen in this workout.
    val onAsked: () -> Unit,
    val onShow: () -> Unit,
    val onDecline: () -> Unit,
)

// The one line of ours before the system's own question. It grows with its words.
@Composable
internal fun NoticeQuestion(notice: WorkoutNotice, modifier: Modifier = Modifier) {
    LaunchedEffect(Unit) { notice.onAsked() }

    Surface(
        modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.large,
        color = MaterialTheme.colorScheme.secondaryContainer,
        contentColor = MaterialTheme.colorScheme.onSurface,
    ) {
        Row(
            Modifier.heightIn(min = 56.dp).padding(start = Space.side, top = Space.hair, end = Space.hair, bottom = Space.hair),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(painterResource(Design.drawable.notifications), contentDescription = null, tint = MaterialTheme.colorScheme.primary)
            Text(
                stringResource(R.string.show_on_lock_screen_question),
                Modifier.weight(1f).padding(start = Space.line),
                style = MaterialTheme.typography.bodyMedium,
            )
            Button(stringResource(R.string.show), notice.onShow, style = ButtonStyle.Text, size = ButtonSize.Small)
            IconButton(Design.drawable.close, stringResource(Design.string.close), notice.onDecline)
        }
    }
}

// Swiped away, the notification is only turned off, and here is the way back to it.
@Composable
internal fun NoticeOffRow(onShow: () -> Unit) = ListRow(
    place = RowPlace.Bare,
    voice = RowVoice.Body,
    lead = {
        Icon(
            painterResource(Design.drawable.notifications),
            contentDescription = null,
            Modifier.padding(end = Space.hair),
            tint = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    },
    trail = { Button(stringResource(R.string.show), onShow, style = ButtonStyle.Text, size = ButtonSize.Small) },
) {
    Text(
        stringResource(R.string.notification_off),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyLarge,
    )
}
