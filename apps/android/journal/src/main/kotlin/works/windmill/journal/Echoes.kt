package works.windmill.journal

import java.time.LocalDate

// Words of an earlier day that a page echoes.
data class Echo(val day: LocalDate, val words: String, val origin: EchoOrigin, val isUseful: Boolean)

// How the words came into the journal. Copied ones are somebody else's.
enum class EchoOrigin { Typed, Spoken, Copied }

// What a person says of all the echoes of a page at once.
enum class Verdict { Useful, NotUseful }

// What a person does with the sheet of echoes, for whoever counts it.
enum class EchoStep { Opened, Shown, OpenedInFull, Closed }

// What the service has found in the pages.
interface Echoes {
    // The page that new ones have come to, until somebody has seen it.
    val arrivedOn: LocalDate?

    // Those of a page, the newest first.
    fun on(day: LocalDate): List<Echo>

    fun arrivalSeen()

    // Asks the service for them while the journal is in front, until it is cancelled.
    suspend fun watch()

    // Whether the phone shows its first ones now, which is so once.
    suspend fun areFirst(): Boolean

    // Whether the service took the answer.
    suspend fun answer(day: LocalDate, verdict: Verdict): Boolean

    fun tell(step: EchoStep)
}
