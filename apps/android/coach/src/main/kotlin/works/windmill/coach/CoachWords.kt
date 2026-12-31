package works.windmill.coach

import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import works.windmill.coach.R

// What is said of one product's Coach alone.
class CoachWords(
    // In a field where nothing is typed yet.
    val hint: String,
    @param:StringRes val notRead: Int,
    @param:StringRes val notAllHere: Int,
    @param:StringRes val needsSignIn: Int,
    @param:StringRes val needsConnection: Int,

    // In a Windmill without Coach.
    @param:StringRes val stillReadable: Int,

    // Under what an answer has read.
    @param:StringRes val readTwiceCountsOnce: Int,

    // Where a product asks nothing before all of it is here.
    @param:StringRes val stillArriving: Int = R.string.coach_did_not_answer,
)

@Composable
internal fun ComesTo.words(): String? = when (this) {
    ComesTo.Answering -> stringResource(R.string.answering)
    ComesTo.Interrupted -> stringResource(R.string.interrupted)
    ComesTo.Stopped -> stringResource(R.string.stopped)
    ComesTo.Draft -> stringResource(R.string.draft)
    is ComesTo.Made -> what.words()
    ComesTo.Words -> null
}

// How an answer ended, where it did not end whole.
@Composable
internal fun Standing.ending(): String? = when (this) {
    is Standing.Working, Standing.WorkingElsewhere, Standing.Whole -> null
    Standing.CutShort -> stringResource(R.string.answer_cut_short)
    Standing.Declined -> stringResource(R.string.answer_declined)
    Standing.Failed -> stringResource(R.string.answer_failed)
    Standing.Stopped -> stringResource(R.string.answer_stopped)
    Standing.Interrupted -> stringResource(R.string.answer_interrupted)
}
