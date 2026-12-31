package works.windmill.journal

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.sp
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.theme.Space

// Why the page above it is not kept or not the newest yet, for as long as that is so. To try a page that is too long again
// would change nothing, so that one says what does. Where it `comesIntoSight` by itself, it moves the page to it.
@Composable
fun NotKept(trouble: Writing.Trouble, comesIntoSight: Boolean, onTryAgain: (() -> Unit)? = null) {
    val place = remember { BringIntoViewRequester() }
    val tablet = LocalConfiguration.current.smallestScreenWidthDp >= 600
    val sentence = when (trouble) {
        Writing.Trouble.PageFull -> R.string.page_full
        Writing.Trouble.NotWritten -> R.string.page_not_saved
        Writing.Trouble.NotRead -> R.string.journal_not_read
        Writing.Trouble.NotBackedUp -> if (tablet) R.string.page_not_backed_up_on_device else R.string.page_not_backed_up
    }

    LaunchedEffect(trouble, comesIntoSight) {
        if (comesIntoSight) place.bringIntoView()
    }

    Column(Modifier.bringIntoViewRequester(place)) {
        Row(horizontalArrangement = Arrangement.spacedBy(Space.close)) {
            Icon(
                painterResource(works.windmill.design.R.drawable.error),
                contentDescription = null,
                modifier = Modifier.size(with(LocalDensity.current) { 20.sp.toDp() }),
                tint = MaterialTheme.colorScheme.onSurface,
            )
            Text(
                stringResource(sentence),
                modifier = Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                color = MaterialTheme.colorScheme.onSurface,
                style = MaterialTheme.typography.bodyMedium,
            )
        }

        if (onTryAgain != null) {
            // Its words, and not the ground they are pressed on, stand in line with the page's.
            Button(
                stringResource(works.windmill.design.R.string.try_again),
                onTryAgain,
                modifier = Modifier.offset(x = -Space.side),
                style = ButtonStyle.Text,
                size = ButtonSize.Small,
            )
        }
    }
}
