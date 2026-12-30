package works.windmill.gallery

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.Dp
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.TwoAnswers
import works.windmill.design.over.PassingLine
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowWords
import works.windmill.design.theme.Space

// One part of the design in all its forms, or a part that comes over the page, which stands open from the start in a
// window as high as it needs. It is drawn alike by every machine, unless it is marked: then its pixels may be a step of
// a colour off, and none two.
class Sheet(
    val name: String,
    val window: Dp? = null,
    val layers: Int = if (window == null) 0 else 1,
    val content: @Composable () -> Unit,
)

val sheets: List<Sheet> = themeSheets + actsSheets + barsSheets + rowsSheets + overSheets + stateSheets

// Parts one above another inside a page's sides.
@Composable
internal fun InColumn(content: @Composable () -> Unit) {
    Column(
        modifier = Modifier.fillMaxWidth().padding(Space.side),
        verticalArrangement = Arrangement.spacedBy(Space.close),
    ) { content() }
}

// The parts that take another form at large text, one of each. It is looked at only where they change.
val largeForms = Sheet("Large forms") {
    Column {
        TopBar(
            "Learn to sail",
            line = "Under way since the spring, 3 of 14 steps done",
            onTitle = {},
            lead = { BackButton {} },
        )
        InColumn {
            ListRow(RowWords("Tie a bowline", "Unlocks Leave the dock", "1 to go"), acts = RowActs(onTap = {}))
            PassingLine(Said("Couldn’t load", actionLabel = "Try again"))
        }
        Foot {
            TwoAnswers(
                no = { Button("Reject", {}) },
                yes = { Button("Apply", {}, style = ButtonStyle.Filled) },
            )
        }
    }
}
