package works.windmill.system

// What came of Google's own sheet.
sealed interface GoogleAnswer {
    // What Google signed of who the person is. Its text form says nothing, so that no report and no log can hold it.
    class Statement(val token: String) : GoogleAnswer

    data object Closed : GoogleAnswer

    // The phone has no Google account or no Google services. Nothing went wrong.
    data object NotOnPhone : GoogleAnswer

    // The sheet did not come to its end.
    data object Failed : GoogleAnswer
}

// Google's own sheet, over whatever is on the screen.
interface GoogleSheet {
    // The nonce goes to Google exactly as it is.
    suspend fun ask(nonce: String): GoogleAnswer

    // Whoever chose an account here has left, and nobody is taken for them.
    suspend fun forget()
}
