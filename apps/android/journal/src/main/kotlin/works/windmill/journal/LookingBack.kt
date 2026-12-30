package works.windmill.journal

import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import java.time.LocalDate
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import works.windmill.design.over.SheetHeight

// The sheet with the echoes of a page, and the one answer that a person gives to all of them. The screen shows an answer
// at once, and takes it back where the service did not get it. It outlives the screen, as Writing does.
class LookingBack(private val echoes: Echoes, private val scope: CoroutineScope) {
    // The page whose echoes the sheet holds, also while it goes down.
    var day by mutableStateOf<LocalDate?>(null)
        private set

    var height by mutableStateOf(SheetHeight.Down)
        private set

    // The phone shows echoes for the first time, so the sheet says what they are.
    var introduces by mutableStateOf(false)
        private set

    // The last *Not useful* did not reach the service, and the person has not closed the sentence that says so.
    var hasFailed by mutableStateOf(false)
        private set

    val arrivedOn get() = echoes.arrivedOn

    // The answers on their way to the service, by the page they are about.
    private val answers = mutableStateMapOf<LocalDate, Verdict>()

    // The page and the earlier day of every echo that was shown since the journal came to the front.
    private val shown = mutableSetOf<Pair<LocalDate, LocalDate>>()

    fun on(day: LocalDate): List<Echo> = when (answers[day]) {
        null -> echoes.on(day)
        Verdict.Useful -> echoes.on(day).map { it.copy(isUseful = true) }
        Verdict.NotUseful -> emptyList()
    }

    fun isAnswering(day: LocalDate) = day in answers

    fun arrivalSeen() = echoes.arrivalSeen()

    suspend fun watch() {
        shown.clear()
        echoes.watch()
    }

    // The count of a page opens its echoes and closes them. The first ones are introduced as what echoes the words of today.
    fun pressCount(day: LocalDate, tonight: LocalDate) {
        if (day == this.day && height != SheetHeight.Down) return close()

        scope.launch {
            introduces = day == tonight && echoes.areFirst()
            this@LookingBack.day = day
            height = SheetHeight.Half
            echoes.arrivalSeen()
            echoes.tell(EchoStep.Opened)
        }
    }

    // From the bar that a followed echo leaves in the sheet's place.
    fun reopen(day: LocalDate) {
        this.day = day
        height = SheetHeight.Half
    }

    // The sheet came to rest at another height, by a hand or because its window has no room for half of it.
    fun rest(height: SheetHeight) {
        when (height) {
            SheetHeight.Down -> close()
            SheetHeight.Half -> this.height = height
            SheetHeight.Full -> {
                this.height = height
                echoes.tell(EchoStep.OpenedInFull)
            }
        }
    }

    fun close() {
        if (height == SheetHeight.Down) return

        letDown()
        echoes.tell(EchoStep.Closed)
    }

    // Nobody closed it: what it held is gone.
    fun letDown() {
        height = SheetHeight.Down
    }

    // The sheet makes way for the page of the echo. Nobody waits until the service knows of it.
    fun follow(echo: Echo) {
        val day = day ?: return

        letDown()
        introduces = false
        echoes.tell(EchoStep.Followed)
        scope.launch { echoes.followed(echo, from = day) }
    }

    fun goBack() = echoes.tell(EchoStep.WentBack)

    fun show(echo: Echo) {
        val day = day ?: return

        if (shown.add(day to echo.day)) echoes.tell(EchoStep.Shown)
    }

    // *Useful* is said once, and a page that takes an answer already takes no other.
    fun answer(verdict: Verdict) {
        val day = day ?: return
        val isSaid = verdict == Verdict.Useful && on(day).all(Echo::isUseful)
        if (isAnswering(day) || isSaid) return

        answers[day] = verdict
        if (verdict == Verdict.NotUseful) {
            hasFailed = false
            letDown()
        }

        scope.launch {
            val isTaken = echoes.answer(day, verdict)
            if (answers.remove(day) == Verdict.NotUseful) hasFailed = !isTaken
        }
    }

    fun acknowledge() {
        hasFailed = false
    }

    // Whoever saw these echoes has signed out. What becomes of their last answer is said to nobody else.
    fun letGo() {
        letDown()
        day = null
        introduces = false
        hasFailed = false
        answers.clear()
        shown.clear()
    }
}
