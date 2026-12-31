package works.windmill.app

import java.time.LocalDate
import works.windmill.core.EchoOrigin as HeldOrigin
import works.windmill.core.HeldEchoes
import works.windmill.core.HeldJournal
import works.windmill.core.HeldPages
import works.windmill.core.JournalAnswer
import works.windmill.core.JournalEnd
import works.windmill.core.LaneName
import works.windmill.journal.DayPage
import works.windmill.journal.EarlierPages
import works.windmill.journal.Echo
import works.windmill.journal.EchoOrigin
import works.windmill.journal.Tonight

// The journal in the phone's store.
class StoredJournal(private val phone: PhoneDevice) : JournalStore {
    private val lane = phone.lane(LaneName.JOURNAL)

    override suspend fun today(): LocalDate = phone.today()?.let(LocalDate::parse) ?: LocalDate.now()

    override suspend fun read(): JournalMoment? {
        val read = lane.ask { it.journal() }
        phone.tell(read.turn)

        return read.room?.let { Moment(it, read.offersKeep, read.showsInk) }
    }

    override suspend fun keepNoteShown() = phone.tell(lane.ask { it.keepInkShown() })

    // A write goes to the journal that was on the screen, whoever has signed in since.
    private inner class Moment(
        private val held: HeldJournal,
        override val offersKeep: Boolean,
        private val showsInk: Boolean,
    ) : JournalMoment {
        override val refusedDays = held.refusedDays().map(LocalDate::parse).toSet()

        override fun tonight(today: LocalDate): Tonight {
            val tonight = checkNotNull(held.tonight(today.toString())) { "a day of Kotlin's is none of the journal's" }

            return Tonight(DayPage(today, tonight.page.words), tonight.offersPlaceholder, tonight.isFirstOpen, showsInk)
        }

        override fun earlier(before: LocalDate): EarlierPages {
            return Earlier(checkNotNull(held.earlier(before.toString())) { "a day of Kotlin's is none of the journal's" })
        }

        override fun words(day: LocalDate): String = held.page(day.toString())?.words.orEmpty()

        override fun noEchoes(): HeldEchoes? = held.noEchoes()

        override fun echoes(day: LocalDate, known: HeldEchoes): List<Echo> = held.echoes(day.toString(), known).map { echo ->
            val origin = when (echo.origin) {
                HeldOrigin.TYPED -> EchoOrigin.Typed
                HeldOrigin.SPOKEN -> EchoOrigin.Spoken
                HeldOrigin.COPIED -> EchoOrigin.Copied
            }

            val place = echo.start.toInt() until echo.end.toInt()

            Echo(LocalDate.parse(echo.day), echo.words, place, origin, echo.isUseful)
        }

        override suspend fun save(day: LocalDate, words: String, over: String): WriteEnd =
            end(lane.ask { it.savePage(held, day.toString(), words, over) })

        override suspend fun delete(day: LocalDate): WriteEnd = end(lane.ask { it.deletePage(held, day.toString()) })

        override suspend fun declineKeep() = phone.tell(lane.ask { it.declineKeep(held) })

        private fun end(answer: JournalAnswer): WriteEnd {
            phone.tell(answer.turn)

            return when (answer.end) {
                JournalEnd.DONE -> if (LaneName.JOURNAL in answer.turn.changed) WriteEnd.Written else WriteEnd.StoodAlready
                JournalEnd.TOO_LONG -> WriteEnd.TooLong
                JournalEnd.NOT_WRITTEN -> WriteEnd.NotWritten
                JournalEnd.NOT_KNOWN -> WriteEnd.NotKnown
            }
        }
    }

    private class Earlier(private val pages: HeldPages) : EarlierPages {
        override val count = pages.count().toInt()

        override fun page(at: Int): DayPage {
            val page = pages.window(first = at.toUInt(), count = 1u).single()

            return DayPage(LocalDate.parse(page.day), page.words)
        }
    }
}
