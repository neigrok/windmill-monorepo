package works.windmill.coach

import android.content.ClipData
import android.os.Build
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.ClipEntry
import androidx.compose.ui.platform.LocalClipboard
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import kotlinx.coroutines.launch
import works.windmill.coach.R
import works.windmill.coach.answer.AnswerLinks
import works.windmill.coach.answer.AnswerNames
import works.windmill.coach.answer.words
import works.windmill.design.R as Design
import works.windmill.design.over.Answer
import works.windmill.design.pages.whileOpen
import works.windmill.design.state.LoadingPage
import works.windmill.design.state.StatePage
import works.windmill.design.state.UnreadPage
import works.windmill.design.theme.Space

// The conversation in sight, or Coach's first words. A `part` is drawn by the product that has it, and so is what one of
// the `names` in an answer leads to.
@Composable
fun <P : AnswerPart> TalkPage(
    place: TalkPlace<P>,
    talk: Read<Conversation<P>>?,
    greeting: @Composable () -> Unit = {},
    names: AnswerNames? = null,
    onName: (String) -> Unit = {},
    part: @Composable (P) -> Unit,
) {
    val id = place.open.conversation
    when (place.calls.stands) {
        CoachStands.Open -> Unit
        CoachStands.AccountChanges -> return AlonePage(Design.drawable.sync, R.string.account_is_changing, R.string.question_is_kept)
        // What was said with it before is still read.
        CoachStands.Absent -> if (id == null) return AlonePage(Design.drawable.warning, R.string.no_coach_here, place.words.stillReadable)
    }

    when (talk) {
        null -> greeting()
        Read.Waiting -> LoadingPage()
        Read.Unread -> NotReadHere(place)
        is Read.Told -> key(id) {
            val openAddress = rememberOpenAddress(place.snacks)
            val openName by rememberUpdatedState(onName)
            val links = remember(names, openAddress) { AnswerLinks(names, openAddress, onName = { openName(it) }) }
            Talk(talk.value, place, links, part)
        }
    }
}

@Composable
private fun AlonePage(@DrawableRes symbol: Int, @StringRes title: Int, @StringRes words: Int) =
    Box(Modifier.fillMaxSize(), Alignment.Center) { StatePage(symbol, stringResource(title), words = stringResource(words)) }

@Composable
private fun NotReadHere(place: TalkPlace<*>) =
    Box(Modifier.fillMaxSize(), Alignment.Center) { UnreadPage(stringResource(place.words.notRead), place.work::readAgain) }

// The conversation that is open, read once for all that draws it. None has begun where it is none, and one that is gone
// gives way: it was deleted here or on another phone, or sent by an earlier version.
@Composable
fun <P : AnswerPart> openTalk(place: TalkPlace<P>, isInSight: Boolean): Read<Conversation<P>>? {
    val id = place.open.conversation ?: return null
    // Where nobody knows which conversation grows it may be this one.
    val growing = place.calls.awaited?.takeIf { it.conversation == null || it.conversation == id }
    val read = read(place.talks, id, isInSight, growing?.textWrites) { conversation(id) }
    val isPaused = place.calls.isPaused
    val shown: Read<Conversation<P>> = remember(read, isPaused) { if (read is Read.Told && isPaused) Read.Told(Unanswered(read.value)) else read }
    val isGone = read.told?.let { it.isWhole && it.title == null } == true

    LaunchedEffect(isGone) { if (isGone) place.pages.turn(OpenTalk::dropped) }
    return shown
}

// A conversation in which nothing goes on until its person has signed in again: what arrived of an answer is all there is.
private class Unanswered<P : AnswerPart>(private val conversation: Conversation<P>) : Conversation<P> by conversation {
    override fun window(first: Int, size: Int) = conversation.window(first, size)?.map { message ->
        val isUnderWay = message is Message.Answer && message.standing is Standing.Working

        if (isUnderWay) message.copy(standing = Standing.Interrupted) else message
    }
}

@Composable
private fun <P : AnswerPart> Talk(conversation: Conversation<P>, place: TalkPlace<P>, links: AnswerLinks, part: @Composable (P) -> Unit) {
    val open = place.open
    val pages = place.pages
    val transcript = remember { Transcript() }
    val scroll = rememberSaveable(saver = LazyListState.Saver) { LazyListState() }
    val copyWords = rememberCopy(place.snacks)

    val calls = place.calls
    val items = remember(conversation, open.messages, open.selecting, calls.onSignIn == null) {
        transcript.items(conversation, open.messages, open.selecting, canSignIn = calls.onSignIn != null)
    }

    when {
        items == null -> NotReadHere(place)
        items.isEmpty() -> if (!conversation.isWhole) NotAllHere(place, Modifier.padding(Space.side))
        else -> TranscriptList(
            conversation,
            items,
            open.selecting,
            place.talks,
            place.dates,
            scroll,
            TranscriptActs(
                onOlder = { if (open.messages < conversation.count) pages.turn(OpenTalk::withOlder) },
                links = links,
                onCopy = copyWords,
                onSelect = { answer -> pages.turn { copy(selecting = answer) } },
                onSteps = { answer -> pages.turn { copy(steps = answer) } },
                onPhoto = { id -> pages.turn { copy(photo = id) } },
                onReport = calls.onReport?.let { { answer -> pages.turn { copy(report = OpenReport(answer)) } } },
                onSignIn = calls.onSignIn,
            ),
            part = part,
        )
    }

    place.inSight.Follow(items.orEmpty(), scroll)
    remember(conversation) { conversation.newestAnswer }?.let { SaysItsEnd(it, items.orEmpty()) }

    val answer = whileOpen(open.steps) ?: return
    val steps = read(place.talks, answer, open.steps != null) { conversation.steps(answer) }
    WhatCoachRead(open.steps != null, steps, place) { pages.turn { copy(steps = null) } }
}

// TalkBack reads an answer once it has ended, and whole, for its words come by pieces.
@Composable
@Suppress("DEPRECATION")
private fun SaysItsEnd(answer: Message.Answer<*>, items: List<TalkItem<*>>) {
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
private fun rememberOpenAddress(snacks: SnackbarHostState): (String) -> Unit {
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
