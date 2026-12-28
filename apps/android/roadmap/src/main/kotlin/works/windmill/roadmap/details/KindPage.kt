package works.windmill.roadmap.details

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import works.windmill.design.R as Design
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead
import works.windmill.design.theme.Space
import works.windmill.roadmap.R
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.RoomPage
import works.windmill.roadmap.colour
import works.windmill.roadmap.hueName
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.LegendKind
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.RoadmapAbout
import works.windmill.roadmap.kept.RoadmapChange
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kindName

// One kind: its name, what belongs to it, and its colour, each written as it is changed. A hue that another one wears says
// whose it is, and a free one takes the steps of this kind along.
@Composable
internal fun KindPage(
    kind: LegendKind,
    roadmap: OpenRoadmap,
    about: RoadmapAbout,
    work: RoadmapWork,
    pages: RoadmapPages,
    snackbar: @Composable () -> Unit,
) {
    val scroll = rememberLazyListState()
    val focus = LocalFocusManager.current
    val name = remember { FocusRequester() }
    val description = remember { FocusRequester() }
    val limits = work.store.limits
    val style = MaterialTheme.typography.bodyLarge

    var waitsForName by rememberSaveable { mutableStateOf(pages.open.about?.isKindNew == true) }
    LaunchedEffect(Unit) {
        if (waitsForName) name.requestFocus()
        waitsForName = false
    }

    val recolour = { hue: Hue ->
        focus.clearFocus()
        work.change(roadmap.id, RoadmapChange.RecolourKind(kind.key, hue)) { isMade ->
            if (isMade && pages.open.about?.kind == kind.key) pages.openKind(kind.key.copy(hue = hue))
        }
    }

    RoomPage(bar = { TopBar(kindName(kind.kind), lead = { BackButton(pages::closeKind) }) }, snackbar = snackbar) { inside ->
        LazyColumn(
            Modifier.fillMaxSize().padding(inside).fade(scroll),
            scroll,
            contentPadding = PaddingValues(Space.side, Space.close, Space.side, Space.side),
            verticalArrangement = Arrangement.spacedBy(RowGap),
        ) {
            item("name") {
                ListRow(RowPlace.Top, voice = RowVoice.Body) {
                    WrittenField(
                        kind.kind.name.orEmpty(),
                        stringResource(R.string.name),
                        style,
                        limits.kindName,
                        Modifier.focusRequester(name),
                        onNext = KeyboardActionHandler { description.requestFocus() },
                    ) { words, onEnd -> work.change(roadmap.id, RoadmapChange.NameKind(kind.key, words), onEnd) }
                }
            }
            item("description") {
                ListRow(RowPlace.Bottom, voice = RowVoice.Body) {
                    WrittenField(
                        kind.description,
                        stringResource(R.string.what_belongs_here),
                        style,
                        limits.kindDescription,
                        Modifier.focusRequester(description),
                        onNext = KeyboardActionHandler { focus.clearFocus() },
                    ) { words, onEnd -> work.change(roadmap.id, RoadmapChange.DescribeKind(kind.key, words), onEnd) }
                }
            }

            item("color") { SectionHead(stringResource(R.string.color), voice = HeadVoice.Quiet) }
            itemsIndexed(Hue.entries, key = { _, hue -> hue }) { at, hue ->
                val wearer = about.wearer(hue).takeIf { hue != kind.kind.hue }
                HueRow(hue, isWorn = hue == kind.kind.hue, wearer, RowPlace.at(at, Hue.entries.size), onPick = { recolour(hue) })
            }
        }
    }
}

@Composable
private fun HueRow(hue: Hue, isWorn: Boolean, wearer: LegendKind?, place: RowPlace, onPick: () -> Unit) {
    val taken = wearer?.let { other -> other.kind.name?.let { stringResource(R.string.in_use_by, it) } ?: stringResource(R.string.in_use) }

    ListRow(
        RowWords(stringResource(hueName(hue)), meta = taken),
        Modifier.semantics {
            role = Role.RadioButton
            selected = isWorn
        },
        voice = if (taken == null) RowVoice.Body else RowVoice.Quiet,
        place = place,
        acts = if (isWorn || taken != null) null else RowActs(onPick),
        lead = { Icon(painterResource(Design.drawable.disc), contentDescription = null, tint = hue.colour) },
        trail = if (!isWorn) null else ({
            Icon(painterResource(Design.drawable.check), contentDescription = null, tint = MaterialTheme.colorScheme.primary)
        }),
    )
}
