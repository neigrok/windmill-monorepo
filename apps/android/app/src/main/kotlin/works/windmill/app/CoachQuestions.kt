package works.windmill.app

import works.windmill.coach.AnswerReport
import works.windmill.coach.AskedPicture
import works.windmill.coach.FieldKey
import works.windmill.coach.KeptPicture
import works.windmill.coach.field.QuestionField
import works.windmill.core.AccountDoorCall
import works.windmill.core.CoachTurn
import works.windmill.core.Device

// What a person has to say to a product's Coach, or about it.
interface CoachQuestions {
    suspend fun question(field: FieldKey): QuestionMoment?

    // The call that reports an answer with its question and what the person adds. None where it is not here.
    suspend fun report(report: AnswerReport): AccountDoorCall?
}

// What was typed and chosen in a field when it was opened.
interface QuestionMoment {
    val text: String
    val picture: KeptPicture?

    // In the place of all that was kept before. Nothing typed and no picture empties it.
    suspend fun keep(text: String, picture: AskedPicture?): QuestionEnd

    // Sends what is kept in it, in a conversation or in one that it begins where none is named. None where nothing was begun,
    // and the question is in its field still.
    fun begin(device: Device, conversation: String?, account: String?): CoachTurn?
}

enum class QuestionEnd { Kept, NotWritten, NotKnown }

// A field as a page writes in it.
class KeptQuestion(private val store: CoachQuestions, private val field: FieldKey, private val opened: QuestionMoment) : QuestionField {
    override val text get() = opened.text
    override val picture get() = opened.picture

    // Nothing else shows what is typed, so no product is read again at each letter.
    override suspend fun keep(text: String, picture: AskedPicture?): Boolean = when (opened.keep(text, picture)) {
        QuestionEnd.Kept -> true
        QuestionEnd.NotWritten -> false
        QuestionEnd.NotKnown -> isKept(text, picture)
    }

    private suspend fun isKept(text: String, picture: AskedPicture?): Boolean {
        val now = store.question(field) ?: return false

        return now.text == text && now.picture?.id == picture?.id
    }
}
