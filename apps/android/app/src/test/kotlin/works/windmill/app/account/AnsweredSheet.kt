package works.windmill.app.account

import works.windmill.system.GoogleAnswer
import works.windmill.system.GoogleSheet

// Google's sheet with a test in the place of its person.
internal class AnsweredSheet(var answer: suspend (String) -> GoogleAnswer) : GoogleSheet {
    var timesForgotten = 0
        private set

    override suspend fun ask(nonce: String): GoogleAnswer = answer(nonce)

    override suspend fun forget() {
        timesForgotten += 1
    }
}
