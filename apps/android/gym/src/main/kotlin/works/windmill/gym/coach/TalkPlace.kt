package works.windmill.gym.coach

import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import works.windmill.design.words.Dates
import works.windmill.design.words.rememberDates
import works.windmill.gym.coach.field.PhotoSources

// All that the pages of a conversation share, from the side of the room it stands in.
class TalkPlace<P : AnswerPart>(
    val talks: Talks<P>,
    val work: TalkWork,
    val calls: CoachCalls,
    val pages: TalkPages,
    val words: CoachWords,
    val sources: PhotoSources,
    val inSight: PartsInSight<P>,
    val snacks: SnackbarHostState,
    val snackbar: @Composable () -> Unit,
) {
    val open = pages.talk
}

internal val TalkPlace<*>.dates: Dates
    @Composable get() = rememberDates(talks.today)
