package works.windmill.roadmap.landed

import androidx.compose.runtime.Composable
import androidx.compose.ui.res.stringResource
import java.time.LocalDate
import works.windmill.design.words.Dates
import works.windmill.roadmap.R
import works.windmill.roadmap.kept.LandedStep
import works.windmill.roadmap.kept.Meeting
import works.windmill.roadmap.listed
import works.windmill.roadmap.stepTitle

@Composable
internal fun heading(landed: LandedStep): String = when (landed.meeting) {
    is Meeting.Follows -> stringResource(R.string.landed, stepTitle(landed.title))
    Meeting.CameBack -> stringResource(R.string.came_back, stepTitle(landed.title))
}

@Composable
internal fun detail(landed: LandedStep): String = when (val meeting = landed.meeting) {
    is Meeting.Follows -> stringResource(R.string.follows_now, titles(meeting.followed))
    Meeting.CameBack -> stringResource(R.string.edited_while_removed)
}

// Both as one sentence.
@Composable
internal fun said(landed: LandedStep): String = when (val meeting = landed.meeting) {
    is Meeting.Follows -> stringResource(R.string.landed_and_follows, stepTitle(landed.title), titles(meeting.followed))
    Meeting.CameBack -> stringResource(R.string.came_back_and_was_edited, stepTitle(landed.title))
}

// On the step's own page, which has room for why.
@Composable
internal fun explained(landed: LandedStep, dates: Dates): String {
    val meeting = landed.meeting as? Meeting.Follows ?: return said(landed)

    val deleted = if (meeting.removed.size == 1) R.string.deleted_before_landing else R.string.several_deleted_before_landing
    val why = stringResource(deleted, titles(meeting.removed), titles(meeting.followed))
    val madeAt = meeting.madeAt ?: return why

    return stringResource(R.string.made_here, dates.short(LocalDate.ofInstant(madeAt, dates.zone)), why)
}

@Composable
private fun titles(steps: List<String?>): String = listed(steps.map { stepTitle(it) })
