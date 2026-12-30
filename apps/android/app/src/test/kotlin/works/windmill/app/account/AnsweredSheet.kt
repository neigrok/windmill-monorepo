package works.windmill.app.account

import kotlinx.coroutines.Job
import works.windmill.system.GoogleAnswer
import works.windmill.system.GoogleSheet

// Google's sheet with a test in the place of its person.
internal class AnsweredSheet(var answer: suspend (String) -> GoogleAnswer) : GoogleSheet {
    var timesForgotten = 0
        private set

    // Until when Google's services do not say that they have forgotten.
    var forgetsAt: Job? = null

    override suspend fun ask(nonce: String): GoogleAnswer = answer(nonce)

    override suspend fun forget() {
        timesForgotten += 1
        forgetsAt?.join()
    }
}
