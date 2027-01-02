package works.windmill.gym.coach

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.SnackbarDuration
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.launch
import works.windmill.coach.CoachFoot
import works.windmill.coach.CoachWords
import works.windmill.coach.Conversation
import works.windmill.coach.HistoryButton
import works.windmill.coach.HistoryPage
import works.windmill.coach.OpenTalk
import works.windmill.coach.OverField
import works.windmill.coach.OverTalk
import works.windmill.coach.Read
import works.windmill.coach.TalkPage
import works.windmill.coach.TalkPlace
import works.windmill.coach.field.PhotoSource
import works.windmill.coach.read
import works.windmill.coach.told
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.pages.PageColumn
import works.windmill.design.pages.whileOpen
import works.windmill.design.rows.RowPlace
import works.windmill.gym.R
import works.windmill.gym.coach.field.FirstSteps
import works.windmill.gym.coach.field.Greeting
import works.windmill.gym.coach.notes.DeleteNoteQuestion
import works.windmill.gym.coach.notes.told
import works.windmill.gym.coach.proposal.ProposalActs
import works.windmill.gym.coach.proposal.ProposalPage
import works.windmill.gym.coach.proposal.ProposalReader
import works.windmill.gym.coach.proposal.ProposalRow
import works.windmill.gym.coach.proposal.applied
import works.windmill.gym.coach.proposal.isRemoval
import works.windmill.gym.coach.proposal.name
import works.windmill.gym.coach.proposal.overRoutines
import works.windmill.gym.coach.proposal.rejected
import works.windmill.gym.coach.proposal.words
import works.windmill.gym.routines.clock
import works.windmill.gym.workout.Workout
import works.windmill.gym.workout.WorkoutRules
import works.windmill.gym.workout.gymNotRead
import works.windmill.gym.workout.rememberNow
import works.windmill.gym.workout.secondsBetween
import works.windmill.gym.workout.words

// Everything that Coach's pages share, from the room's side.
internal class CoachPlace(
    val coach: Coach,
    val pages: CoachPages,
    val talk: TalkPlace<GymPart>,
    val reader: ProposalReader,
    val isWorkoutOpen: Boolean,

    // Whether Coach says first who it is.
    val greets: Boolean,

    // Begins a routine without Coach. None while one is being edited.
    val onBuildOwn: (() -> Unit)?,

    // None while a page is open that a routine cannot lie over.
    val onRoutine: ((String) -> Unit)?,
) {
    val open = pages.open
    val talks = coach.talks

    // What is said to a proposal, on its card and on its page alike. A routine goes only after a question.
    val answers = ProposalActs(
        coach.work.decision,
        onApply = { if (it.isRemoval) pages.askRemoval(it.id) else coach.work.decide(it, Verdict.Apply) },
        onReject = { coach.work.decide(it, Verdict.Dismiss) },
    )
}

// Coach says who it is until something was asked, to whoever is not signed in or has no routine yet.
@Composable
internal fun greets(coach: Coach, talk: OpenTalk, hasRoutines: Boolean, isInSight: Boolean): Boolean {
    val isNew = talk.conversation == null && (!coach.calls.isSignedIn || !hasRoutines)
    val asked = read(coach.talks, "greeting", isInSight && isNew) { conversations() }.told

    return isNew && asked?.isWhole == true && asked.count == 0
}

// What Coach's pages say of the gym.
internal val gymCoachWords: CoachWords
    @Composable get() = CoachWords(
        hint = stringResource(R.string.ask_about_training),
        notRead = gymNotRead,
        notAllHere = R.string.history_needs_a_connection,
        needsSignIn = R.string.coach_needs_sign_in,
        needsConnection = R.string.coach_needs_connection,
        stillReadable = R.string.log_still_readable,
        readTwiceCountsOnce = R.string.workout_read_twice_counts_once,
        stillArriving = R.string.log_still_arriving,
    )

@Composable
internal fun RowScope.CoachBarActs(place: CoachPlace) {
    IconButton(Design.drawable.sticky_note_2, stringResource(R.string.notes), place.pages::openNotes)
    HistoryButton(place.pages)
}

// The conversation in sight, or Coach's first words.
@Composable
internal fun CoachTab(place: CoachPlace, talk: Read<Conversation<GymPart>>?) {
    val pages = place.pages
    val onKeep = place.coach.onKeep
    val shown = remember(talk, onKeep == null) {
        if (talk is Read.Told && onKeep != null) Read.Told(OnThisPhone(talk.value)) else talk
    }
    val acts = GymPartActs(
        place.reader,
        place.isWorkoutOpen,
        place.answers,
        onReview = { pages.openReview(it.id) },
        place.onRoutine,
        onNote = { pages.write(NoteDraft.over(it)) },
        onKeep,
    )

    TalkPage(place.talk, shown, greeting = { if (place.greets) Greeting() }) { GymPartView(it, acts) }
}

// The field under it, and over that how one begins with Coach.
@Composable
internal fun CoachTabFoot(place: CoachPlace, talk: Read<Conversation<GymPart>>?) {
    val firstSteps = @Composable { field: OverField ->
        if (!field.isTyping) FirstSteps(onScreenshot = { field.onPhoto(PhotoSource.Library) }, place.onBuildOwn)
    }

    CoachFoot(place.talk, talk, over = firstSteps.takeIf { place.greets })
}

// Coach over the workout: a page without tabs, whose bar says which set waits and how long the rest has been.
@Composable
internal fun CoachOverWorkout(place: CoachPlace, talk: Read<Conversation<GymPart>>?, workout: Workout?, movement: String?, rules: WorkoutRules) {
    PageColumn(
        bar = {
            val current = workout?.movement(movement)
            val set = current?.let { "${stringResource(R.string.set_number, "${it.current.number}")} · ${it.offer.words(place.reader.numbers)}" }
            val now by rememberNow(rules, workout?.lastSetAt ?: workout?.startedAt ?: rules.now())
            val rest = workout?.lastSetAt?.let { clock(secondsBetween(it, now)) }
            val target = current?.restSeconds?.let { " / ${clock(it)}" }

            TopBar(
                set ?: workout?.routine ?: stringResource(R.string.workout),
                line = rest?.let { it + target.orEmpty() },
                lead = { BackButton(place.pages::goBack) },
            ) { CoachBarActs(place) }
        },
        snackbar = place.talk.snackbar,
        foot = { CoachTabFoot(place, talk) },
    ) { inside -> Box(Modifier.padding(inside)) { CoachTab(place, talk) } }
}

@Composable
internal fun CoachHistory(place: CoachPlace) =
    HistoryPage(place.talk, read(place.talks, "history", place.open.talk.isHistory) { conversations() })

// What waits on the person's routines, as rows over them.
@Composable
internal fun proposalRows(place: CoachPlace, isInSight: Boolean): List<@Composable () -> Unit> {
    val read = read(place.talks, "proposals", isInSight) { proposals() }
    val waiting = remember(read, place.reader.program) { read.told?.overRoutines(place.reader.program).orEmpty() }

    return waiting.mapIndexed<Proposal, @Composable () -> Unit> { at, proposal ->
        { ProposalRow(proposal, place.reader.dates, RowPlace.at(at, waiting.size)) { place.pages.openReview(proposal.id) } }
    }
}

@Composable
internal fun CoachReviewPage(place: CoachPlace) {
    val id = whileOpen(place.open.review) ?: return
    val read = read(place.talks, id, place.open.review != null) { proposals() }

    ProposalPage(
        id,
        read,
        place.reader,
        place.answers,
        place.isWorkoutOpen,
        onReadAgain = place.talk.work::readAgain,
        onBack = place.pages::goBack,
        place.talk.snackbar,
    )
}

// What a person is asked before their routine goes, whether they said yes on the card or on the page.
@Composable
private fun RemovalQuestion(place: CoachPlace) {
    val id = place.open.removing ?: return
    val read = read(place.talks, id, isInSight = true) { proposals() }
    val proposal = read.told?.find(id)?.takeIf { it.standing == ProposalStanding.Waiting } ?: return
    val routine = proposal.target.name()

    Dialog(
        stringResource(R.string.remove_question, routine),
        yes = Answer(stringResource(R.string.remove_routine), destroys = true) {
            place.pages.askRemoval(null)
            place.coach.work.decide(proposal, Verdict.Apply)
        },
        onNo = { place.pages.askRemoval(null) },
        text = stringResource(R.string.suggested_this, proposal.author.words(), routine),
        no = stringResource(Design.string.cancel),
    )
}

// What a person is asked before a note or a routine goes, and what they must know of a proposal and of a note afterwards.
@Composable
@Suppress("DEPRECATION")
internal fun OverCoach(place: CoachPlace) {
    val view = LocalView.current
    val pages = place.pages
    val snacks = place.talk.snacks
    val scope = rememberCoroutineScope()

    OverTalk(place.talk)
    DeleteNoteQuestion(place)
    RemovalQuestion(place)

    val outcome = place.coach.work.outcome
    val told = when (outcome) {
        is CoachWork.Outcome.Decided -> outcome.told()
        is CoachWork.Outcome.OfNote -> outcome.told()
        CoachWork.Outcome.NoNoteBegun -> stringResource(R.string.gym_not_saved)
        null -> null
    }

    LaunchedEffect(outcome) {
        // What is done closes its page, and the one that it was opened from says what became of it.
        when (outcome) {
            is CoachWork.Outcome.Decided -> if (outcome.end == Ended.Done && place.open.review == outcome.act.proposal.id) pages.closeReview()
            is CoachWork.Outcome.OfNote -> if (outcome.end == Ended.Done && place.open.note?.id == outcome.act.id) pages.closeNote()
            CoachWork.Outcome.NoNoteBegun -> Unit
            null -> return@LaunchedEffect
        }

        // What was said of an earlier try is no longer so.
        snacks.currentSnackbarData?.dismiss()

        // What a card in sight says itself is told to TalkBack alone. A live region on the card would speak for every decided card in sight, as the conversation opens and as a page over it goes.
        val isOnItsCard = outcome is CoachWork.Outcome.Decided && outcome.end == Ended.Done &&
            place.talk.inSight.has { it is GymPart.Proposed && it.proposal.id == outcome.act.proposal.id }
        when {
            told == null -> Unit
            isOnItsCard -> view.announceForAccessibility(told)
            else -> scope.launch { snacks.showSnackbar(told, duration = SnackbarDuration.Long) }
        }
        place.coach.work.take(outcome)
    }
}

// What a person must be told of a decision.
@Composable
private fun CoachWork.Outcome.Decided.told(): String = when (end) {
    Ended.Done -> when (act.verdict) {
        Verdict.Apply -> act.proposal.applied()
        Verdict.Dismiss -> act.proposal.rejected()
    }
    Ended.NotWritten -> stringResource(R.string.gym_not_saved)
    is Ended.Refused -> act.proposal.words(end.why)
}
