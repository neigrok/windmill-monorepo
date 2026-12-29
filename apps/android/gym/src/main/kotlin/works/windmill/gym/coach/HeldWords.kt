package works.windmill.gym.coach

import androidx.annotation.DrawableRes
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.CustomAccessibilityAction
import androidx.compose.ui.semantics.customActions
import androidx.compose.ui.semantics.semantics
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuItem

// Something to do with words that a finger holds.
internal class HeldAct(val words: String, @DrawableRes val symbol: Int, val act: () -> Unit)

// Words that open a menu while a finger holds them. TalkBack has the same acts by their names. `onHeld` hears that the menu
// is open, and that it has closed.
@Composable
internal fun HeldWords(
    acts: List<HeldAct>,
    modifier: Modifier = Modifier,
    atEnd: Boolean = false,
    onHeld: (Boolean) -> Unit = {},
    words: @Composable () -> Unit,
) {
    var isHeld by remember { mutableStateOf(false) }
    val haptics = LocalHapticFeedback.current

    fun hold(holds: Boolean) {
        isHeld = holds
        onHeld(holds)
    }

    Box(
        modifier
            .pointerInput(Unit) {
                detectTapGestures(
                    onLongPress = {
                        haptics.performHapticFeedback(HapticFeedbackType.LongPress)
                        hold(true)
                    },
                )
            }
            .semantics(mergeDescendants = true) {
                customActions = acts.map { held ->
                    CustomAccessibilityAction(held.words) {
                        held.act()
                        true
                    }
                }
            },
    ) {
        words()
        Menu(isHeld, onDismiss = { hold(false) }, atEnd = atEnd) {
            for (held in acts) {
                MenuItem(
                    held.words,
                    onClick = {
                        hold(false)
                        held.act()
                    },
                    symbol = held.symbol,
                )
            }
        }
    }
}
