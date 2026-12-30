package works.windmill.gym.coach

import android.content.ClipData
import android.os.Build
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.launch
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.rows.RowPlace
import works.windmill.design.state.LoadingPage
import works.windmill.design.state.StatePage
import works.windmill.design.theme.Space
import works.windmill.gym.R
import works.windmill.gym.coach.answer.words
import works.windmill.gym.coach.field.Greeting
import works.windmill.gym.coach.field.PhotoSources
import works.windmill.gym.coach.notes.DeleteNoteQuestion
import works.windmill.gym.coach.notes.told
import works.windmill.gym.coach.proposal.CardsInSight
import works.windmill.gym.coach.proposal.ProposalActs
import works.windmill.gym.coach.proposal.ProposalPage
import works.windmill.gym.coach.proposal.ProposalReader
import works.windmill.gym.coach.proposal.ProposalRow
import works.windmill.gym.coach.proposal.RemovalQuestion
import works.windmill.gym.coach.proposal.ReviewActs
import works.windmill.gym.coach.proposal.applied
import works.windmill.gym.coach.proposal.isRemoval
import works.windmill.gym.coach.proposal.overRoutines
import works.windmill.gym.coach.proposal.rejected
import works.windmill.gym.coach.proposal.words
import works.windmill.gym.log.LogDates
import works.windmill.gym.log.logDates
import works.windmill.gym.routines.Numbers
import works.windmill.gym.routines.PageColumn
import works.windmill.gym.routines.QuietLine
import works.windmill.gym.routines.clock
import works.windmill.gym.whileOpen
import works.windmill.gym.workout.NotRead
import works.windmill.gym.workout.Workout
import works.windmill.gym.workout.WorkoutRules
import works.windmill.gym.workout.rememberNow
import works.windmill.gym.workout.secondsBetween
import works.windmill.gym.workout.words

// Everything that Coach's pages share, from the room's side.
internal class CoachPlace(
    val coach: Coach,
    val pages: CoachPages,
    val snacks: SnackbarHostState,
    val snackbar: @Composable () -> Unit,
    val reader: ProposalReader,
    val cards: CardsInSight,
    val isWorkoutOpen: Boolean,
    val numbers: Numbers,
    val sources: PhotoSources,

    // Whether the gym holds nothing yet that Coach could build on, or nobody is signed in.
    private val isNew: Boolean,

    // Begins a routine without Coach. None while one is being edited.
    val onBuildOwn: (() -> Unit)?,

    // None while a page is open that a routine cannot lie over.
    val onRoutine: ((String) -> Unit)?,
) {
    val open = pages.open
    val talks = coach.talks
    val greets = open.conversation == null && isNew
}

internal val CoachPlace.dates: LogDates
    @Composable get() = logDates(talks.today)

@Composable
internal fun RowScope.CoachBarActs(place: CoachPlace) {
    IconButton(Design.drawable.sticky_note_2, stringResource(R.string.notes), place.pages::openNotes)
    IconButton(Design.drawable.history, stringResource(R.string.conversation_history), place.pages::openHistory)
}

// The conversation in sight, or Coach's first words.
@Composable
internal fun CoachTab(place: CoachPlace, talk: Read<Conversation>?) {
    val id = place.open.conversation
    when (place.coach.calls.stands) {
        CoachStands.Open -> Unit
        CoachStands.AccountChanges -> return AlonePage(Design.drawable.sync, R.string.account_is_changing, R.string.question_is_kept)
        // What was said with it before is still read.
        CoachStands.Absent -> if (id == null) return AlonePage(Design.drawable.warning, R.string.no_coach_here, R.string.log_still_readable)
    }

    when (talk) {
        null -> if (place.greets) Greeting()
        Read.Waiting -> LoadingPage()
        Read.Unread -> NotReadHere(place.coach.work::readAgain)
        is Read.Told -> key(id) { Talk(talk.value, place) }
    }
}

@Composable
private fun AlonePage(@DrawableRes symbol: Int, @StringRes title: Int, @StringRes words: Int) =
    Box(Modifier.fillMaxSize(), Alignment.Center) { StatePage(symbol, stringResource(title), words = stringResource(words)) }

// The conversation that is open, read once for all that draws it. None has begun where it is none, and one that is gone
// gives way: it was deleted here or on another phone, or sent by an earlier version.
@Composable
internal fun openTalk(place: CoachPlace, isInSight: Boolean): Read<Conversation>? {
    val id = place.open.conversation ?: return null
    // Where nobody knows which conversation grows it may be this one.
    val growing = place.coach.calls.awaited?.takeIf { it.conversation == null || it.conversation == id }
    val read = read(place.talks, id, isInSight, growing?.textWrites) { conversation(id) }
    val isPaused = place.coach.calls.isPaused
    val shown: Read<Conversation> = remember(read, isPaused) { if (read is Read.Told && isPaused) Read.Told(Unanswered(read.value)) else read }
    val isGone = read.told?.let { it.isWhole && it.title == null } == true

    LaunchedEffect(isGone) { if (isGone) place.pages.dropConversation() }
    return shown
}

// A conversation in which nothing goes on until its person has signed in again: what arrived of an answer is all there is.
private class Unanswered(private val conversation: Conversation) : Conversation by conversation {
    override fun window(first: Int, size: Int) = conversation.window(first, size)?.map { message ->
        val isUnderWay = message is Message.Answer && message.standing is Standing.Working

        if (isUnderWay) message.copy(standing = Standing.Interrupted) else message
    }
}

@Composable
private fun NotReadHere(onReadAgain: () -> Unit) = Box(Modifier.fillMaxSize(), Alignment.Center) { NotRead(onReadAgain) }

@Composable
private fun Talk(conversation: Conversation, place: CoachPlace) {
    val open = place.open
    val pages = place.pages
    val transcript = remember { Transcript() }
    val scroll = rememberSaveable(saver = LazyListState.Saver) { LazyListState() }
    val copy = rememberCopy(place.snacks)
    val openLink = rememberOpenLink(place.snacks)

    val calls = place.coach.calls
    val items = remember(conversation, open.messages, open.selecting, calls.onSignIn == null, calls.onKeepRoutines == null) {
        transcript.items(conversation, open.messages, open.selecting, canSignIn = calls.onSignIn != null, canKeep = calls.onKeepRoutines != null)
    }

    when {
        items == null -> NotReadHere(place.coach.work::readAgain)
        items.isEmpty() -> if (!conversation.isWhole) QuietLine(stringResource(R.string.history_needs_a_connection), Modifier.padding(Space.side))
        else -> TranscriptList(
            conversation,
            items,
            open.selecting,
            place.talks,
            place.dates,
            scroll,
            TranscriptActs(
                onOlder = { if (open.messages < conversation.count) pages.showOlder() },
                onLink = openLink,
                onCopy = copy,
                onSelect = pages::select,
                onSteps = pages::openSteps,
                onPhoto = pages::openPhoto,
                proposals = ProposalPlace(
                    place.reader,
                    place.isWorkoutOpen,
                    ProposalActs(
                        isBusy = place.coach.work.decision != null,
                        onReview = { pages.openReview(it.id) },
                        onReject = { place.coach.work.decide(it, Verdict.Dismiss) },
                    ),
                ),
                onRoutine = place.onRoutine,
                onNote = { pages.write(NoteDraft.over(it)) },
                onReport = calls.onReport?.let { { answer -> pages.openReport(answer.id) } },
                onSignIn = calls.onSignIn,
                onKeep = calls.onKeepRoutines,
            ),
        )
    }

    place.cards.Follow(items.orEmpty(), scroll)
    remember(conversation) { conversation.newestAnswer }?.let { SaysItsEnd(it, items.orEmpty()) }

    val answer = whileOpen(open.steps) ?: return
    val steps = read(place.talks, answer, open.steps != null) { conversation.steps(answer) }
    WhatCoachRead(open.steps != null, steps, place.dates, place.coach.work::readAgain, pages::closeSteps)
}

// TalkBack reads an answer once it has ended, and whole, for its words come by pieces.
@Composable
@Suppress("DEPRECATION")
private fun SaysItsEnd(answer: Message.Answer, items: List<TalkItem>) {
    val view = LocalView.current
    val awaited = remember { mutableStateOf<String?>(null) }
    val isUnderWay = answer.standing.isUnderWay
    val ending = answer.standing.ending()

    LaunchedEffect(answer.id, isUnderWay) {
        if (isUnderWay) {
            awaited.value = answer.id
            return@LaunchedEffect
        }
        if (awaited.value != answer.id) return@LaunchedEffect

        awaited.value = null
        val written = items.filterIsInstance<TalkItem.Written>().filter { it.answer.id == answer.id }.map { it.block.words }
        view.announceForAccessibility((written + listOfNotNull(ending)).joinToString("\n"))
    }
}

// Android says that something is copied by itself, from its version 13 on.
@Composable
private fun rememberCopy(snacks: SnackbarHostState): (String) -> Unit {
    val clipboard = LocalClipboard.current
    val scope = rememberCoroutineScope()
    val copied = stringResource(R.string.copied)

    return remember(clipboard, snacks, copied) {
        { words ->
            scope.launch {
                clipboard.setClipEntry(ClipEntry(ClipData.newPlainText("", words)))
                if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) snacks.showSnackbar(copied)
            }
        }
    }
}

@Composable
private fun rememberOpenLink(snacks: SnackbarHostState): (String) -> Unit {
    val browser = LocalUriHandler.current
    val scope = rememberCoroutineScope()
    val noneOpensIt = stringResource(R.string.no_app_opens_link)

    return remember(browser, snacks, noneOpensIt) {
        { address ->
            try {
                browser.openUri(address)
            } catch (_: IllegalArgumentException) {
                scope.launch { snacks.showSnackbar(noneOpensIt) }
            }
        }
    }
}

// Coach over the workout: a page without tabs, whose bar says which set waits and how long the rest has been.
@Composable
internal fun CoachOverWorkout(place: CoachPlace, talk: Read<Conversation>?, workout: Workout?, movement: String?, rules: WorkoutRules) {
    PageColumn(
        bar = {
            val current = workout?.movement(movement)
            val set = current?.let { "${stringResource(R.string.set_number, "${it.current.number}")} · ${it.offer.words(place.numbers)}" }
            val now by rememberNow(rules, workout?.lastSetAt ?: workout?.startedAt ?: rules.now())
            val rest = workout?.lastSetAt?.let { clock(secondsBetween(it, now)) }
            val target = current?.restSeconds?.let { " / ${clock(it)}" }

            TopBar(
                set ?: workout?.routine ?: stringResource(R.string.workout),
                line = rest?.let { it + target.orEmpty() },
                lead = { BackButton(place.pages::goBack) },
            ) { CoachBarActs(place) }
        },
        snackbar = place.snackbar,
        foot = { CoachFoot(place, talk) },
    ) { inside -> Box(Modifier.padding(inside)) { CoachTab(place, talk) } }
}

@Composable
internal fun CoachHistoryPage(place: CoachPlace) {
    val pages = place.pages
    val read = read(place.talks, "history", place.open.isHistory) { conversations() }

    HistoryPage(
        read,
        place.talks,
        place.dates,
        HistoryActs(
            onOpen = pages::openConversation,
            onNew = { pages.openConversation(null) },
            onDelete = pages::ask,
            onReadAgain = place.coach.work::readAgain,
            onBack = pages::goBack,
        ),
        place.snackbar,
    )
}

@Composable
internal fun CoachPhotoPage(place: CoachPlace) {
    whileOpen(place.open.photo)?.let { PhotoPage(it, place.talks, place.pages::goBack) }
}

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
    val pages = place.pages
    val work = place.coach.work
    val read = read(place.talks, id, place.open.review != null) { proposals() }

    ProposalPage(
        id,
        read,
        place.reader,
        ReviewActs(
            underWay = work.decision?.verdict,
            onApply = { if (it.isRemoval) pages.askRemoval(true) else work.decide(it, Verdict.Apply) },
            onReject = { work.decide(it, Verdict.Dismiss) },
            onReadAgain = work::readAgain,
            onBack = pages::goBack,
        ),
        place.snackbar,
    )

    val asked = read.told?.find(id)?.takeIf { place.open.isRemovalAsked && it.standing == ProposalStanding.Waiting } ?: return
    RemovalQuestion(
        asked,
        onRemove = {
            pages.askRemoval(false)
            work.decide(asked, Verdict.Apply)
        },
        onNo = { pages.askRemoval(false) },
    )
}

// The question before a conversation is deleted, and what one must know of it afterwards.
@Composable
@Suppress("DEPRECATION")
internal fun OverCoach(place: CoachPlace) {
    val view = LocalView.current
    val pages = place.pages
    val work = place.coach.work
    val scope = rememberCoroutineScope()
    val notDeleted = stringResource(R.string.conversation_not_deleted)

    place.open.deleting?.let { conversation ->
        Dialog(
            stringResource(R.string.delete_conversation_question),
            yes = Answer(stringResource(R.string.delete_conversation), destroys = true) {
                pages.ask(null)
                work.delete(conversation)
            },
            onNo = { pages.ask(null) },
            text = stringResource(R.string.cannot_undo_this),
            no = stringResource(R.string.cancel_deletion),
        )
    }

    DeleteNoteQuestion(place)
    ReportQuestion(place)

    val answer = work.answer
    val told = when (answer) {
        is CoachWork.Answer.Deleted -> notDeleted.takeIf { !answer.isGone }
        is CoachWork.Answer.Decided -> answer.told()
        is CoachWork.Answer.OfNote -> answer.told()
        CoachWork.Answer.NoNoteBegun -> stringResource(R.string.gym_not_saved)
        is CoachWork.Answer.Reported -> answer.told(isOpen = place.open.report?.answer == answer.report.answer)
        is CoachWork.Answer.Begun, null -> null
    }

    LaunchedEffect(answer) {
        if (answer == null) return@LaunchedEffect

        // What is done closes its page, and the one that it was opened from says what became of it.
        when (answer) {
            is CoachWork.Answer.Decided ->
                if (answer.outcome == Ended.Done && place.open.review == answer.act.proposal.id) pages.closeReview()
            is CoachWork.Answer.OfNote -> if (answer.outcome == Ended.Done && place.open.note?.id == answer.act.id) pages.closeNote()
            is CoachWork.Answer.Begun -> pages.beginConversation(answer.conversation)
            is CoachWork.Answer.Reported -> pages.endReport(answer.report.answer, answer.trouble)
            is CoachWork.Answer.Deleted, CoachWork.Answer.NoNoteBegun -> Unit
        }

        // What was said of an earlier try is no longer so, except of another conversation.
        val isSilent = answer is CoachWork.Answer.Deleted && answer.isGone
        if (!isSilent) place.snacks.currentSnackbarData?.dismiss()

        // What a card in sight says itself is told to TalkBack alone. A live region on the card would speak for every decided card in sight, as the conversation opens and as a page over it goes.
        val isOnItsCard = answer is CoachWork.Answer.Decided && answer.outcome == Ended.Done && place.cards.has(answer.act.proposal.id)
        when {
            told == null -> Unit
            isOnItsCard -> view.announceForAccessibility(told)
            else -> scope.launch { place.snacks.showSnackbar(told, duration = SnackbarDuration.Long) }
        }
        work.take(answer)
    }
}

// What a person adds to a report stays with it for as long as it is open, through a turn of the phone too.
@Composable
private fun ReportQuestion(place: CoachPlace) {
    val report = place.open.report ?: return
    val conversation = place.open.conversation ?: return
    val onReport = place.coach.calls.onReport ?: return

    key(report.answer) {
        val words = rememberTextFieldState()

        ReportDialog(
            words,
            report.trouble,
            place.coach.work.isReporting,
            place.numbers,
            onSend = { place.coach.work.report(AnswerReport(conversation, report.answer, words.text.toString()), onReport) },
            onNo = place.pages::closeReport,
        )
    }
}

// Where its question still stands, that says itself what went wrong.
@Composable
private fun CoachWork.Answer.Reported.told(isOpen: Boolean): String? = when (trouble) {
    null -> stringResource(R.string.report_taken)
    ReportTrouble.NoConnection, ReportTrouble.NotTaken -> stringResource(trouble.words).takeIf { !isOpen }
}

// What a person must be told of a decision.
@Composable
private fun CoachWork.Answer.Decided.told(): String = when (outcome) {
    Ended.Done -> when (act.verdict) {
        Verdict.Apply -> act.proposal.applied()
        Verdict.Dismiss -> act.proposal.rejected()
    }
    Ended.NotWritten -> stringResource(R.string.gym_not_saved)
    is Ended.Refused -> act.proposal.words(outcome.why)
}
