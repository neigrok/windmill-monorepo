package works.windmill.design.acts

import androidx.compose.foundation.layout.Arrangement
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

// Two forms of one thing, of which one always holds.
@Composable
fun TwoChoices(
    first: String,
    second: String,
    isSecond: Boolean,
    onChoose: (isSecond: Boolean) -> Unit,
    modifier: Modifier = Modifier,
) {
    Row(modifier.selectableGroup(), Arrangement.spacedBy(ButtonGroupDefaults.ConnectedSpaceBetween)) {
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
                contentPadding = PaddingValues(horizontal = 20.dp, vertical = 10.dp),
            ) { Text(if (at) second else first, style = MaterialTheme.typography.labelLarge) }
        }
    }
}

// One thing that holds or does not. The row around it says what, and takes the tap.
@Composable
fun OnOff(on: Boolean) {
    Switch(checked = on, onCheckedChange = null)
}
