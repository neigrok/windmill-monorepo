package works.windmill.gym.coach

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

// What a person asks of a store, one act after another in the order they were asked for, and what came of each until a
// screen has taken it. The same act is not asked for twice at once, so a second tap does nothing a second time.
class AskedActs<Act : Any, Outcome : Any>(private val scope: CoroutineScope) {
    var underWay by mutableStateOf(emptyList<Act>())
        private set

    private var outcomes by mutableStateOf(emptyList<Outcome>())
    private val turns = Mutex()

    // The oldest that no screen has taken yet.
    val outcome: Outcome? get() = outcomes.firstOrNull()

    fun <A : Act> ask(act: A, perform: suspend (A) -> Outcome) {
        if (act in underWay) return

        underWay += act
        scope.launch {
            val outcome = turns.withLock { perform(act) }
            underWay -= act
            tell(outcome)
        }
    }

    // The same words are not said twice in a row.
    fun tell(outcome: Outcome) {
        if (outcome !in outcomes) outcomes += outcome
    }

    fun take(outcome: Outcome) {
        outcomes -= outcome
    }
}
