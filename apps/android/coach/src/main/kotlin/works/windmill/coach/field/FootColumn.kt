package works.windmill.coach.field

import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.Layout
import androidx.compose.ui.layout.Placeable
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.offset
import works.windmill.design.theme.Space

// The field, what is told over it, and over that what is offered. The field takes the height that it needs, and what is told
// takes what that leaves. What is offered stands there only where there is room for all of it.
@Composable
internal fun FootColumn(offered: @Composable () -> Unit, told: @Composable () -> Unit, field: @Composable () -> Unit, modifier: Modifier = Modifier) {
    Layout(listOf(offered, told, field), modifier) { (offers, notices, fields), constraints ->
        val between = Space.close.roundToPx()
        val column = ArrayDeque<Placeable>()
        var room = constraints.copy(minHeight = 0)

        for (part in fields + notices) {
            val placed = part.measure(room)
            column.addFirst(placed)
            room = room.offset(vertical = -(placed.height + between))
        }
        for (offer in offers) {
            val placed = offer.measure(room.copy(maxHeight = Constraints.Infinity))
            if (placed.height <= room.maxHeight) column.addFirst(placed)
        }

        layout(constraints.maxWidth, column.sumOf { it.height } + between * (column.size - 1)) {
            var top = 0
            for (part in column) {
                part.placeRelative(0, top)
                top += part.height + between
            }
        }
    }
}
