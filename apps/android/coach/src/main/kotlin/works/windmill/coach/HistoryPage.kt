package works.windmill.coach

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import works.windmill.coach.R
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuItem
import works.windmill.design.pages.PageColumn
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead
import works.windmill.design.rows.SwipedRow
import works.windmill.design.state.LoadingPage
import works.windmill.design.state.StatePage
import works.windmill.design.state.UnreadPage
import works.windmill.design.theme.Space
import works.windmill.design.theme.isTablet
import works.windmill.design.words.Dates

// Rows are read from the moment so many at a time, as they are scrolled to.
private const val CHUNK = 32

private const val DOT = " · "

@Composable
fun HistoryButton(pages: TalkPages) =
    IconButton(Design.drawable.history, stringResource(R.string.conversation_history), { pages.turn(OpenTalk::withHistory) })

@Composable
fun NewChatButton(pages: TalkPages) =
    IconButton(Design.drawable.edit_square, stringResource(R.string.new_chat), { pages.show(null) })

// Shows only some of the conversations: which, and what the title opens to choose others.
class Narrowed(val by: String?, val choices: @Composable (isOpen: Boolean, onClose: () -> Unit) -> Unit)

// Every conversation, the one last spoken in first.
@Composable
fun HistoryPage(place: TalkPlace<*>, conversations: Read<Conversations>, narrowed: Narrowed? = null) {
    PageColumn(
        bar = { HistoryBar(place.pages, narrowed) },
        snackbar = place.snackbar,
    ) { inside ->
        Box(Modifier.fillMaxSize().padding(inside), Alignment.Center) {
            when (conversations) {
                Read.Waiting -> LoadingPage()
                Read.Unread -> UnreadPage(stringResource(place.words.notRead), place.work::readAgain)
                is Read.Told -> {
                    val told = conversations.value
                    if (told.count == 0 && told.isWhole) NoConversations() else Rows(told, place)
                    DeleteQuestion(told, place)
                }
            }
        }
    }
}

@Composable
private fun HistoryBar(pages: TalkPages, narrowed: Narrowed?) {
    var isOpen by rememberSaveable { mutableStateOf(false) }

    Box {
        TopBar(
            stringResource(R.string.conversation_history),
            line = narrowed?.by,
            onTitle = narrowed?.let { { isOpen = true } },
            lead = { BackButton { pages.turn(OpenTalk::back) } },
        ) { NewChatButton(pages) }

        Box(Modifier.align(Alignment.BottomStart).padding(start = 52.dp)) { narrowed?.choices(isOpen) { isOpen = false } }
    }
}

// What is asked before a conversation goes, and what goes with it.
@Composable
private fun DeleteQuestion(conversations: Conversations, place: TalkPlace<*>) {
    val pages = place.pages
    val asked = place.open.deleting?.let(conversations::place) ?: return
    val row = conversations.window(asked, 1)?.singleOrNull() ?: return

    Dialog(
        stringResource(R.string.delete_conversation_question),
        yes = Answer(stringResource(R.string.delete_conversation), destroys = true) {
            pages.turn { copy(deleting = null) }
            place.work.delete(row.id)
        },
        onNo = { pages.turn { copy(deleting = null) } },
        text = listOfNotNull(row.goesWithIt?.words(), stringResource(Design.string.cannot_undo_this)).joinToString(" "),
        no = stringResource(Design.string.cancel),
    )
}

@Composable
private fun NoConversations() {
    StatePage(
        Design.drawable.forum,
        stringResource(R.string.no_conversations_yet),
        words = stringResource(if (isTablet) R.string.conversations_listed_on_device else R.string.conversations_listed_on_phone),
    )
}

@Composable
private fun Rows(conversations: Conversations, place: TalkPlace<*>) {
    val dates = place.dates
    val scroll = rememberLazyListState()
    val chunks = remember(conversations) { mutableMapOf<Int, List<ConversationRow>?>() }

    fun row(at: Int): ConversationRow? =
        chunks.getOrPut(at / CHUNK) { conversations.window(at / CHUNK * CHUNK, CHUNK) }?.getOrNull(at % CHUNK)

    LazyColumn(
        Modifier.fillMaxSize().fade(scroll),
        scroll,
        contentPadding = PaddingValues(start = Space.side, top = Space.close, end = Space.side, bottom = Space.group),
        verticalArrangement = Arrangement.spacedBy(RowGap),
    ) {
        if (!conversations.isWhole) item("still syncing") { NotAllHere(place) }

        fun rows(from: Int, count: Int) = items(count, key = { row(from + it)?.id ?: (from + it) }) { at ->
            row(from + at)?.let {
                Box(Modifier.animateItem()) { Row(it, RowPlace.at(at, count), dates, place.pages) }
            }
        }
        rows(0, conversations.current)
        if (conversations.current < conversations.count) {
            item("others") { SectionHead(stringResource(R.string.other_conversations), Modifier.animateItem(), voice = HeadVoice.Quiet) }
            rows(conversations.current, conversations.count - conversations.current)
        }
    }
}

// One that is being answered cannot be deleted.
@Composable
private fun Row(row: ConversationRow, place: RowPlace, dates: Dates, pages: TalkPages) {
    var isHeld by rememberSaveable { mutableStateOf(false) }
    val mayGo = row.comesTo != ComesTo.Answering
    val delete = { pages.turn { copy(deleting = row.id) } }

    val shown = @Composable {
        ListRow(
            RowWords(
                row.title.ifBlank { stringResource(R.string.conversation) },
                listOfNotNull(row.about?.words(), row.comesTo.words()).joinToString(DOT).ifEmpty { null },
                meta = row.lastSaidAt?.let { dates.spoken(dates.day(it)) },
                shortened = true,
            ),
            voice = RowVoice.Body,
            place = place,
            acts = RowActs(onTap = { pages.show(row.id) }, onHold = if (mayGo) ({ isHeld = true }) else null),
        )
    }
    if (mayGo) SwipedRow(place, onAway = delete, comesBack = true, row = shown) else shown()

    Menu(isHeld, onDismiss = { isHeld = false }, atEnd = true) {
        MenuItem(
            stringResource(R.string.delete_conversation),
            onClick = {
                isHeld = false
                delete()
            },
            symbol = Design.drawable.delete,
            destroys = true,
        )
    }
}

// Nobody can say yet that there is no more.
@Composable
internal fun NotAllHere(place: TalkPlace<*>, modifier: Modifier = Modifier) = QuietWords(
    stringResource(place.words.notAllHere),
    modifier.padding(start = Space.side, top = Space.close, end = Space.side),
)
