package works.windmill.roadmap.board

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.material3.Icon
import androidx.compose.material3.InputChip
import androidx.compose.material3.InputChipDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.Hold
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.IconButtonStyle
import works.windmill.design.acts.SearchField
import works.windmill.design.bars.Foot
import works.windmill.design.bars.WideAct
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuHead
import works.windmill.design.over.MenuItem
import works.windmill.design.theme.Space
import works.windmill.design.theme.widest
import works.windmill.roadmap.Finding
import works.windmill.roadmap.R
import works.windmill.roadmap.colour
import works.windmill.roadmap.counted
import works.windmill.roadmap.kept.Chosen
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.Kind
import works.windmill.roadmap.kindName

// What stands at the foot of a Board that is only read: the wide door, a search where there is much to search, and the plus of
// whoever can add to it.
@Composable
internal fun BoardFoot(door: FootDoor?, onFind: (() -> Unit)?, plus: @Composable () -> Unit) = RestingFoot(door) {
    if (onFind != null) IconButton(Design.drawable.search, stringResource(R.string.find), onFind, style = IconButtonStyle.Neutral)
    plus()
}

// A way that stands in every foot of a roadmap: alone and wide, or round beside what else is there. It may be about a step.
interface FootDoor {
    @Composable
    fun Wide(step: String?)

    @Composable
    fun Round(step: String?)
}

// The foot while nothing is under way: the wide door, where there is one, and what is round beside it.
@Composable
internal fun RestingFoot(door: FootDoor?, round: @Composable RowScope.() -> Unit) = Foot {
    if (door == null) {
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(Space.close, Alignment.End), content = round)
    } else {
        WideAct({ door.Wide(step = null) }, round = round)
    }
}

// The foot while it leads to one step, with the door round beside that.
@Composable
internal fun LeadingFoot(door: FootDoor?, step: String?, way: @Composable () -> Unit) = Foot {
    if (door == null) way() else WideAct(way) { door.Round(step) }
}

// Round at its ends, also where large words stand in it on many lines.
private val FootShape = RoundedCornerShape(30.dp)

// A wide way in the foot that has words of its own. What a touch does and what TalkBack says of it stand in `use`.
@Composable
internal fun FootCapsule(use: Modifier, words: @Composable RowScope.() -> Unit) {
    Row(
        Modifier
            .fillMaxWidth()
            .clip(FootShape)
            .background(MaterialTheme.colorScheme.secondaryContainer)
            .then(use)
            .heightIn(min = 56.dp)
            .padding(horizontal = Space.group, vertical = Space.close),
        horizontalArrangement = Arrangement.spacedBy(Space.close),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        words()
        Icon(
            painterResource(Design.drawable.chevron_right),
            contentDescription = null,
            Modifier.size(20.dp),
            tint = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

// Makes a step, and offers a second way to when a finger is held on it.
@Composable
internal fun Plus(onNew: () -> Unit, onPaste: () -> Unit) {
    var isMenuOpen by rememberSaveable { mutableStateOf(false) }

    Box {
        IconButton(
            Design.drawable.add,
            stringResource(R.string.new_step),
            onNew,
            style = IconButtonStyle.Neutral,
            hold = Hold(stringResource(R.string.open_menu)) { isMenuOpen = true },
        )
        Menu(isMenuOpen, onDismiss = { isMenuOpen = false }, atEnd = true) {
            MenuItem(
                stringResource(R.string.new_step),
                onClick = {
                    isMenuOpen = false
                    onNew()
                },
                symbol = Design.drawable.add,
            )
            MenuItem(
                stringResource(R.string.paste_steps),
                onClick = {
                    isMenuOpen = false
                    onPaste()
                },
                symbol = Design.drawable.assignment,
            )
        }
    }
}

// The search in the foot's place, over the keyboard. The kind that was picked stands in the field before the words.
@Composable
fun FindFoot(finding: Finding, kinds: List<Kind>, onFind: (Finding) -> Unit, onClose: () -> Unit) {
    val typed = rememberTextFieldState(finding.words)
    val latest by rememberUpdatedState(finding)
    val find by rememberUpdatedState(onFind)
    val field = remember { FocusRequester() }
    val kind = kinds.find { it.hue == finding.kind }

    LaunchedEffect(typed) {
        field.requestFocus()
        snapshotFlow { typed.text.toString() }.collect { if (it != latest.words) find(latest.copy(words = it)) }
    }

    Foot {
        Row(horizontalArrangement = Arrangement.spacedBy(Space.close), verticalAlignment = Alignment.CenterVertically) {
            SearchField(
                typed,
                hint = stringResource(R.string.find_a_step).takeIf { kind == null },
                Modifier.weight(1f).focusRequester(field),
                within = kind?.let { { KindChip(it, onRemove = { onFind(finding.copy(kind = null)) }) } },
                clearSymbol = Design.drawable.cancel_filled,
            )
            IconButton(Design.drawable.close, stringResource(Design.string.close), onClose, style = IconButtonStyle.Neutral)
        }
    }
}

@Composable
private fun KindChip(kind: Kind, onRemove: () -> Unit) {
    InputChip(
        selected = false,
        onClick = onRemove,
        label = { Text(kindName(kind)) },
        leadingIcon = { Icon(painterResource(Design.drawable.disc), contentDescription = null, tint = kind.hue.colour) },
        trailingIcon = { Icon(painterResource(Design.drawable.close), stringResource(Design.string.clear)) },
        shape = MaterialTheme.shapes.large,
        colors = InputChipDefaults.inputChipColors(
            containerColor = MaterialTheme.colorScheme.surfaceContainerLow,
            labelColor = MaterialTheme.colorScheme.onSurface,
            trailingIconColor = MaterialTheme.colorScheme.onSurfaceVariant,
        ),
        border = null,
    )
}

// What can be done to the steps that are ticked. The symbols give way first where both do not fit on a line, and then the
// line does.
@Composable
fun ChoiceFoot(chosen: Chosen, kinds: List<Kind>, isBusy: Boolean, onRecolour: (Hue) -> Unit, onDelete: () -> Unit) {
    var isMenuOpen by rememberSaveable { mutableStateOf(false) }
    val can = if (chosen.count > 0 && !isBusy) ButtonState.Enabled else ButtonState.Disabled

    val recolour = stringResource(R.string.recolor)
    val delete = counted(R.plurals.delete_steps, chosen.count)
    val type = MaterialTheme.typography.titleMedium
    val words = widest(listOf(recolour), type) + widest(listOf(delete), type)

    Foot {
        BoxWithConstraints {
            // Each button has 24 dp at both of its sides, and a symbol takes 32.
            val left = maxWidth - Space.close - Space.group * 4 - words
            val hasSymbols = left >= 64.dp

            val first = @Composable { modifier: Modifier ->
                Box(modifier) {
                    Button(
                        recolour,
                        onClick = { isMenuOpen = true },
                        Modifier.fillMaxWidth().takeIf { left < 0.dp } ?: Modifier,
                        state = can,
                        symbol = Design.drawable.palette.takeIf { hasSymbols },
                    )
                    KindsMenu(isMenuOpen, chosen, kinds, onDismiss = { isMenuOpen = false }) { hue ->
                        isMenuOpen = false
                        onRecolour(hue)
                    }
                }
            }
            val second = @Composable { modifier: Modifier ->
                Button(delete, onDelete, modifier, state = can, symbol = Design.drawable.delete.takeIf { hasSymbols })
            }

            if (left >= 0.dp) {
                Row(horizontalArrangement = Arrangement.spacedBy(Space.close)) {
                    first(Modifier)
                    second(Modifier.weight(1f))
                }
            } else {
                Column(verticalArrangement = Arrangement.spacedBy(Space.close)) {
                    first(Modifier.fillMaxWidth())
                    second(Modifier.fillMaxWidth())
                }
            }
        }
    }
}

@Composable
private fun KindsMenu(isOpen: Boolean, chosen: Chosen, kinds: List<Kind>, onDismiss: () -> Unit, onPick: (Hue) -> Unit) {
    val kind = chosen.kind
    val worn = if (kind != null) kindName(kind) else counted(R.plurals.count_of_kinds, chosen.kinds)

    Menu(isOpen, onDismiss) {
        MenuHead("${counted(R.plurals.count_of_steps, chosen.count)} · $worn")
        for (choice in kinds) {
            MenuItem(kindName(choice), onClick = { onPick(choice.hue) }, symbol = Design.drawable.disc, tint = choice.hue.colour)
        }
    }
}
