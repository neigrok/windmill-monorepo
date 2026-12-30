package works.windmill.design.acts

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.ButtonGroupDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.ToggleButton
import androidx.compose.material3.ToggleButtonDefaults
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.design.theme.Space
import works.windmill.design.theme.fitting
import works.windmill.design.theme.widest

// On both sides of a name.
private val NameSide = 20.dp

// Two forms of one thing, of which one always holds. Each name stands in one line, and both are as large as there is room.
@Composable
fun TwoChoices(
    first: String,
    second: String,
    isSecond: Boolean,
    onChoose: (isSecond: Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    val style = MaterialTheme.typography.labelLarge
    val taken = widest(listOf(first), style) + widest(listOf(second), style)

    BoxWithConstraints(modifier) {
        // A hair is left, for each width is rounded up to a whole pixel.
        val names = style.fitting(maxWidth - NameSide * 4 - ButtonGroupDefaults.ConnectedSpaceBetween - Space.hair, taken)

        Row(Modifier.selectableGroup(), Arrangement.spacedBy(ButtonGroupDefaults.ConnectedSpaceBetween)) {
            for (at in listOf(false, true)) {
                val shapes = when (at) {
                    false -> ButtonGroupDefaults.connectedLeadingButtonShapes()
                    true -> ButtonGroupDefaults.connectedTrailingButtonShapes()
                }

                ToggleButton(
                    checked = at == isSecond,
                    onCheckedChange = { onChoose(at) },
                    modifier = Modifier.heightIn(min = 40.dp).semantics { role = Role.RadioButton },
                    shapes = shapes,
                    colors = ToggleButtonDefaults.colors(
                        containerColor = MaterialTheme.colorScheme.secondaryContainer,
                        contentColor = MaterialTheme.colorScheme.onSurfaceVariant,
                        checkedContainerColor = MaterialTheme.colorScheme.primaryContainer,
                        checkedContentColor = MaterialTheme.colorScheme.onSurface,
                    ),
                    contentPadding = PaddingValues(horizontal = NameSide, vertical = 10.dp),
                ) { Text(if (at) second else first, style = names) }
            }
        }
    }
}

// One thing that holds or does not. The row around it says what, and takes the tap.
@Composable
fun OnOff(on: Boolean, enabled: Boolean = true) {
    Switch(checked = on, onCheckedChange = null, enabled = enabled)
}
