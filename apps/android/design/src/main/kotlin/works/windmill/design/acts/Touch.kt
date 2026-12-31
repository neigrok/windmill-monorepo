package works.windmill.design.acts

import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.hapticfeedback.HapticFeedback
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalHapticFeedback

// What a hand feels, by what it is told. Android keeps still where a person has switched touches off.
class Touch(private val haptics: HapticFeedback) {
    // What was asked for is done and kept.
    fun done() = haptics.performHapticFeedback(HapticFeedbackType.Confirm)

    // It is not done, and the page says why.
    fun refused() = haptics.performHapticFeedback(HapticFeedbackType.Reject)

    // One further: a notch, a place in an order, the next of several.
    fun step() = haptics.performHapticFeedback(HapticFeedbackType.SegmentTick)

    // What was waited for has come by itself.
    fun due() = haptics.performHapticFeedback(HapticFeedbackType.ContextClick)

    // What a held finger asked for, or a question before a deletion, rises over the page.
    fun rises() = haptics.performHapticFeedback(HapticFeedbackType.LongPress)
}

@Composable
fun rememberTouch(): Touch {
    val haptics = LocalHapticFeedback.current

    return remember(haptics) { Touch(haptics) }
}
