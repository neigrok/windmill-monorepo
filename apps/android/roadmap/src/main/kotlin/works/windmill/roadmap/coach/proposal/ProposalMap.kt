package works.windmill.roadmap.coach.proposal

import androidx.annotation.StringRes
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.unit.dp
import works.windmill.coach.Read
import works.windmill.coach.read
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.state.LoadingPage
import works.windmill.design.state.StatePage
import works.windmill.design.state.StateSymbol
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.graph.MapGround
import works.windmill.roadmap.graph.MapView
import works.windmill.roadmap.kept.Mark
import works.windmill.roadmap.kept.Marks

// The roadmap as a map with what the proposal does to it. A roadmap that takes it no more is drawn as it stands.
@Composable
internal fun ProposalMap(proposal: OpenProposal, onChanges: () -> Unit) {
    val scope = rememberCoroutineScope()
    val view = remember(proposal.id) { MapView(kept = null, scope) }
    val says = "${stringResource(R.string.graph)}, ${proposal.read.title()}"

    when (val drawn = read(proposal, proposal.id, isInSight = true) { graph() }) {
        Read.Waiting -> LoadingPage()
        Read.Unread -> Box(Modifier.fillMaxSize(), Alignment.Center) {
            StatePage(StateSymbol.Unread, stringResource(R.string.roadmap_not_loaded)) { Button(stringResource(R.string.changes), onChanges) }
        }
        is Read.Told -> Column(Modifier.fillMaxSize()) {
            val marks = drawn.value.marks

            // Each change is a line of its own in the list beside this, which says more of it than a mark does.
            Box(Modifier.weight(1f).clearAndSetSemantics { contentDescription = says }) {
                MapGround(drawn.value.map, view, covered = PaddingValues(Space.side), marks = marks)
            }
            Legend(marks)
        }
    }
}

// What each mark means that is there to be seen.
@Composable
private fun Legend(marks: Marks) {
    val isOn = { mark: Mark -> mark in marks.steps }

    FlowRow(
        Modifier.fillMaxWidth().padding(horizontal = Space.side, vertical = Space.line).clearAndSetSemantics { },
        Arrangement.spacedBy(Space.side, Alignment.CenterHorizontally),
        Arrangement.spacedBy(Space.close),
    ) {
        if (isOn(Mark.Comes)) LegendWord(R.string.added) { LegendBadge(Design.drawable.add) }
        if (isOn(Mark.Changes)) LegendWord(R.string.changed) { LegendBadge(Design.drawable.edit) }
        if (isOn(Mark.Goes) || Mark.Goes in marks.links) LegendWord(R.string.removed) { LegendBadge(Design.drawable.remove, isQuiet = true) }
        if (Mark.Comes in marks.links) LegendWord(R.string.new_link) { LegendLink() }
    }
}

@Composable
private fun LegendWord(@StringRes words: Int, mark: @Composable () -> Unit) {
    Row(horizontalArrangement = Arrangement.spacedBy(Space.hair), verticalAlignment = Alignment.CenterVertically) {
        mark()
        Text(stringResource(words), color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodySmall)
    }
}

@Composable
private fun LegendBadge(symbol: Int, isQuiet: Boolean = false) {
    val colours = MaterialTheme.colorScheme

    Box(Modifier.size(16.dp).background(if (isQuiet) colours.onSurfaceVariant else colours.primary, CircleShape), Alignment.Center) {
        Icon(painterResource(symbol), contentDescription = null, Modifier.size(12.dp), colours.surface)
    }
}

@Composable
private fun LegendLink() {
    val accent = MaterialTheme.colorScheme.primary

    Canvas(Modifier.size(width = 22.dp, height = 16.dp)) {
        val dashes = PathEffect.dashPathEffect(floatArrayOf(4.dp.toPx(), 4.dp.toPx()))
        val inset = 1.dp.toPx()
        val middle = size.height / 2
        drawLine(accent, Offset(inset, middle), Offset(size.width - inset, middle), 2.dp.toPx(), StrokeCap.Round, dashes)
    }
}
