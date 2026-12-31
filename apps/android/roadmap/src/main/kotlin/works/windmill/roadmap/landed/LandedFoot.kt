package works.windmill.roadmap.landed

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.delay
import works.windmill.design.theme.largeText
import works.windmill.roadmap.board.FootCapsule
import works.windmill.roadmap.board.FootDoor
import works.windmill.roadmap.board.LeadingFoot
import works.windmill.roadmap.board.OwnStepActs
import works.windmill.roadmap.board.atLeast
import works.windmill.roadmap.kept.LandedStep

// How long the foot tells of one step before it tells of the next.
private val TOLD_FOR = 6.seconds

// What the foot has to tell, in the place of all else that it offers.
internal class Telling(
    val landed: LandedStep,
    val onSeen: () -> Unit,
    val onPassed: () -> Unit,
    val onOpen: () -> Unit,
)

// Nothing new is told while something lies over the page.
@Composable
internal fun Landings.telling(acts: OwnStepActs): Telling? {
    val roadmap = acts.roadmap
    val isUncovered = LocalWindowInfo.current.isWindowFocused
    val landed = inFoot ?: next(roadmap.landed).takeIf { isUncovered } ?: return null

    return Telling(
        landed,
        onSeen = { tellInFoot(landed, roadmap, acts.work) },
        onPassed = ::leaveFoot,
        onOpen = {
            leaveFoot()
            acts.open(landed.step)
        },
    )
}

// A tap opens the page of the step.
@Composable
internal fun LandedFoot(telling: Telling, door: FootDoor?) {
    val landed = telling.landed
    val stands = LocalAccessibilityManager.current.atLeast(TOLD_FOR)
    val said = said(landed)

    LaunchedEffect(landed) {
        telling.onSeen()
        delay(stands)
        telling.onPassed()
    }

    LeadingFoot(door, step = null) {
        FootCapsule(
            Modifier.clickable(role = Role.Button, onClick = telling.onOpen).semantics {
                contentDescription = said
                liveRegion = LiveRegionMode.Polite
            },
        ) {
            Column(Modifier.weight(1f).clearAndSetSemantics { }) {
                Text(
                    heading(landed),
                    color = MaterialTheme.colorScheme.onSurface,
                    overflow = TextOverflow.Ellipsis,
                    maxLines = if (largeText) 3 else 2,
                    style = MaterialTheme.typography.titleMedium,
                )
                Text(
                    detail(landed),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    overflow = TextOverflow.Ellipsis,
                    maxLines = if (largeText) 6 else 3,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
        }
    }
}
