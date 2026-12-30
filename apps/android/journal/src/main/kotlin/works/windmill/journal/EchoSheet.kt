package works.windmill.journal

import androidx.annotation.DrawableRes
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import java.time.LocalDate
import works.windmill.design.bars.fade
import works.windmill.design.over.SheetHeight
import works.windmill.design.over.StandingSheet
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.SectionHead
import works.windmill.design.theme.RESTING
import works.windmill.design.theme.Space

// The echoes of a page, to be read beside it, and by their years once the sheet is full. A tap on one opens its page. The
// answer to them stands at the foot while they scroll.
@Composable
fun EchoSheet(lookingBack: LookingBack, tonight: LocalDate, onFollow: (Echo) -> Unit) {
    val day = lookingBack.day ?: return
    val echoes = lookingBack.on(day)

    // It goes down with what it held.
    var held by remember(day) { mutableStateOf(echoes) }
    if (echoes.isNotEmpty()) held = echoes
    LaunchedEffect(day, echoes.isEmpty()) {
        if (echoes.isEmpty()) lookingBack.letDown()
    }

    StandingSheet(stringResource(R.string.from_your_journal), lookingBack.height, lookingBack::rest) {
        key(day) {
            Passages(
                held,
                byYear = lookingBack.height == SheetHeight.Full,
                tonight.year,
                lookingBack.introduces,
                onShown = lookingBack::show,
                onFollow,
                Modifier.weight(1f),
            )
        }
        Verdicts(held.all(Echo::isUseful), isResting = lookingBack.isAnswering(day), onAnswer = lookingBack::answer)
    }
}

@Composable
private fun Passages(
    echoes: List<Echo>,
    byYear: Boolean,
    thisYear: Int,
    introduces: Boolean,
    onShown: (Echo) -> Unit,
    onFollow: (Echo) -> Unit,
    modifier: Modifier,
) {
    val list = rememberLazyListState()
    val sides = pageSides

    LazyColumn(
        modifier.fillMaxWidth().fade(list, MaterialTheme.colorScheme.surfaceContainerLow),
        state = list,
        contentPadding = PaddingValues(top = Space.close, bottom = Space.group),
    ) {
        if (introduces) {
            item(INTRODUCTION) {
                Text(
                    stringResource(R.string.older_lines),
                    Modifier.padding(start = sides, top = Space.hair, end = sides, bottom = Space.close),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
        }

        // A head belongs to the first passage of its year, so what stands at the top stays there as the heads come.
        itemsIndexed(echoes, key = { _, echo -> echo.day.toString() }) { at, echo ->
            val year = echo.day.year
            val isFirstOfYear = echoes.getOrNull(at - 1)?.day?.year != year
            LaunchedEffect(echo.day) { onShown(echo) }

            Column {
                if (byYear && isFirstOfYear) {
                    SectionHead(year.toString(), Modifier.padding(horizontal = sides - Space.side), HeadVoice.Quiet)
                }
                Passage(
                    echo,
                    namedYear = if (byYear) year else thisYear,
                    Modifier
                        .clickable(onClickLabel = stringResource(R.string.open_page), role = Role.Button) { onFollow(echo) }
                        .padding(horizontal = sides),
                )
            }
        }
    }
}

// The year stands beside a date where nothing around it names it.
@Composable
private fun Passage(echo: Echo, namedYear: Int, modifier: Modifier) {
    val quiet = MaterialTheme.colorScheme.onSurfaceVariant
    val heard = echo.day.inFull()

    Column(
        modifier.fillMaxWidth().padding(vertical = 10.dp).semantics(mergeDescendants = true) { },
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Text(
            echo.day.stamp(namedYear),
            Modifier.semantics { contentDescription = heard },
            color = MaterialTheme.colorScheme.primary,
            style = MaterialTheme.typography.labelMedium,
        )
        Text(echo.words, style = MaterialTheme.typography.bodyLarge)
        when (echo.origin) {
            EchoOrigin.Typed -> Unit
            EchoOrigin.Spoken -> Text(stringResource(R.string.from_your_voice_note), color = quiet, style = MaterialTheme.typography.bodyMedium)
            EchoOrigin.Copied -> Text(stringResource(R.string.something_copied), color = quiet, style = MaterialTheme.typography.bodyMedium)
        }
    }
}

@Composable
private fun Verdicts(isUseful: Boolean, isResting: Boolean, onAnswer: (Verdict) -> Unit) {
    FlowRow(Modifier.fillMaxWidth(), Arrangement.spacedBy(Space.close, Alignment.CenterHorizontally)) {
        VerdictButton(
            stringResource(R.string.useful),
            if (isUseful) works.windmill.design.R.drawable.thumb_up_filled else works.windmill.design.R.drawable.thumb_up,
            isResting,
            onClick = { onAnswer(Verdict.Useful) },
            Modifier.semantics { selected = isUseful },
            isChosen = isUseful,
        )
        VerdictButton(
            stringResource(R.string.not_useful),
            works.windmill.design.R.drawable.thumb_down,
            isResting,
            onClick = { onAnswer(Verdict.NotUseful) },
        )
    }
}

@Composable
private fun VerdictButton(
    words: String,
    @DrawableRes symbol: Int,
    isResting: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    isChosen: Boolean = false,
) {
    val ink = if (isChosen) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant

    TextButton(
        onClick,
        modifier,
        enabled = !isResting,
        colors = ButtonDefaults.textButtonColors(contentColor = ink, disabledContentColor = ink.copy(alpha = RESTING)),
        contentPadding = PaddingValues(horizontal = Space.side, vertical = 10.dp),
    ) {
        Icon(painterResource(symbol), contentDescription = null, Modifier.size(20.dp))
        Spacer(Modifier.width(Space.close))
        Text(words, style = MaterialTheme.typography.labelLarge)
    }
}

private const val INTRODUCTION = "introduction"
