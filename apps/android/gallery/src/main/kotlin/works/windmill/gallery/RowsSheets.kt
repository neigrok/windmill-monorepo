package works.windmill.gallery

import androidx.annotation.DrawableRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Icon
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import works.windmill.design.R
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead

internal val rowsSheets = listOf(
    Sheet("Row", sameEverywhere = false) { InColumn { Rows() } },
    Sheet("Section head") { Heads() },
)

@Composable
private fun Rows() {
    val acts = RowActs(onTap = {}, holdSays = "More", onHold = {})
    val group = listOf(
        RowWords("Read the wind", "Unlocks Leave the dock"),
        RowWords("Tie a bowline", "Unlocks Leave the dock", "1 to go"),
        RowWords("Lernen, das Boot bei auflandigem Wind sicher vom Steg zu bringen", "Schaltet Segel setzen frei"),
        RowWords("Name the parts of the boat", meta = "2 to go"),
    )

    Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
        group.forEachIndexed { index, words ->
            ListRow(words, place = RowPlace.at(index, group.size), acts = acts, lead = { Symbol(R.drawable.flag) })
        }
    }

    ListRow(
        RowWords("Appearance", "System"),
        voice = RowVoice.Body,
        trail = { Symbol(R.drawable.more_vert, size = 20) },
        acts = acts,
    )
    ListRow(
        RowWords("Reef the sail", "After Leave the dock"),
        voice = RowVoice.Quiet,
        lead = { Symbol(R.drawable.flag, size = 20) },
    )
    ListRow(RowWords("Raise the sail", "Held by a finger"), place = RowPlace.Lifted, acts = acts)
    ListRow(RowWords("Account", "jane@example.com"), voice = RowVoice.Body, place = RowPlace.Bare, acts = acts)
    ListRow(RowWords("A long name that is cut where every row opens its own page", shortened = true), acts = acts)
}

@Composable
private fun Symbol(@DrawableRes symbol: Int, size: Int = 24) {
    Icon(painterResource(symbol), contentDescription = null, Modifier.size(size.dp))
}

@Composable
private fun Heads() {
    Column {
        SectionHead("Up next", count = "4")
        SectionHead("Done", voice = HeadVoice.Quiet, count = "12") {
            Button("Clear", {}, style = ButtonStyle.Text, size = ButtonSize.Small)
        }
        SectionHead("Als Nächstes, sobald der Wind nachlässt", count = "4")
    }
}
