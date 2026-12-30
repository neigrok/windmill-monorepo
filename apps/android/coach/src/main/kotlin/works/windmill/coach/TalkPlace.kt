package works.windmill.coach

import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import works.windmill.coach.field.PhotoSources
import works.windmill.design.words.Dates
import works.windmill.design.words.rememberDates

// All that the pages of a conversation share, from the side of the room it stands in.
class TalkPlace<P : AnswerPart>(
    val talks: Talks<P>,
    val work: TalkWork,
    val calls: CoachCalls,
    val pages: TalkPages,
    // Where one writes on. None for as long as nobody knows what the conversation in sight is about.
    val field: FieldKey?,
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
