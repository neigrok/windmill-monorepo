package works.windmill.shell

import androidx.annotation.PluralsRes
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import works.windmill.core.CountedWork
import works.windmill.core.LaneName
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog

// The products the question names, in the order it names them, each with what an account holds of it.
private enum class Known(val lane: LaneName, @StringRes val words: Int) {
    Training(LaneName.GYM, R.string.known_training),
    Pages(LaneName.JOURNAL, R.string.known_pages),
    Roadmaps(LaneName.ROADMAP, R.string.known_roadmaps),
}

// The records the question names, in the order it names them. A product that holds none of these counts its changes.
private enum class Named(val type: String, @PluralsRes val counted: Int) {
    Workouts("session", R.plurals.held_workouts),
    Routines("routine", R.plurals.held_routines),
    WeighIns("weighin", R.plurals.held_weigh_ins),
    Movements("exercise", R.plurals.held_movements),
    Notes("note", R.plurals.held_notes),
    Pages("page", R.plurals.held_pages),
    Roadmaps("tree", R.plurals.held_roadmaps),
    Conversations("coachThread", R.plurals.held_conversations),
}

// What the journal remembers of its own first evening, which nobody made.
private const val FIRST_EVENING = "journalState"

private class Phrase(val count: Int, val words: String)

// What becomes of the work that was made before a person signed in. That of `joining` joins the account whatever they
// answer, and is named for that. What is discarded is gone for good, so that is asked once more. Back is the last answer
// of each.
@Composable
fun JoinQuestion(
    asked: List<CountedWork>,
    joining: List<CountedWork>,
    isDiscarding: Boolean,
    onAdd: () -> Unit,
    onDiscarding: (Boolean) -> Unit,
    onDiscard: () -> Unit,
    onCancel: () -> Unit,
) {
    val parts = parts(asked)
    val work = listed(parts.map(Phrase::words))
    val isOne = parts.singleOrNull()?.count == 1
    val either = parts(joining).filter { it.count > 0 }.map(Phrase::words)
    val joins = if (either.isEmpty()) null else stringResource(R.string.either_way_joins, listed(either))
    fun with(sentence: String) = listOfNotNull(sentence, joins).joinToString("\n\n")

    if (isDiscarding) {
        Dialog(
            title = if (parts.size < 3) stringResource(R.string.discard_question, work) else stringResource(R.string.discard_all_question),
            yes = Answer(stringResource(R.string.discard_work), destroys = true, act = onDiscard),
            onNo = { onDiscarding(false) },
            text = with(
                when {
                    parts.size >= 3 -> stringResource(R.string.discards_these, work)
                    isOne -> stringResource(R.string.discards_it)
                    else -> stringResource(R.string.discards_them)
                },
            ),
            no = stringResource(R.string.cancel_discarding),
        )
        return
    }

    val known = listed(Known.entries.filter { known -> asked.any { it.lane == known.lane } }.map { stringResource(it.words) })
    Dialog(
        title = stringResource(R.string.add_to_your_account),
        yes = Answer(stringResource(R.string.add_work), act = onAdd),
        onNo = onCancel,
        text = with(stringResource(if (isOne) R.string.join_it_question else R.string.join_them_question, work, known)),
        no = stringResource(R.string.cancel_sign_in),
        other = Answer(stringResource(R.string.discard_work), destroys = true) { onDiscarding(true) },
    )
}

@Composable
private fun parts(works: List<CountedWork>): List<Phrase> =
    Known.entries.mapNotNull { known -> works.find { it.lane == known.lane } }.flatMap { parts(it) }

@Composable
private fun parts(work: CountedWork): List<Phrase> {
    val named = Named.entries.mapNotNull { named -> work.records[named.type]?.let { part(it.toInt(), named.counted) } }
    val drafts = work.drafts.toInt()
    val unsaved = if (drafts > 0) listOf(part(drafts, R.plurals.held_unsaved_changes)) else emptyList()

    val changes = work.records.filterKeys { it != FIRST_EVENING }.values.sum().toInt()
    val speaksOfChanges = named.isEmpty() && (changes > 0 || drafts == 0)
    val unnamed = if (speaksOfChanges) listOf(part(changes, R.plurals.held_changes)) else emptyList()

    return named + unnamed + unsaved
}

@Composable
private fun part(count: Int, @PluralsRes counted: Int) = Phrase(count, pluralStringResource(counted, count, count.toString()))

// *a*, *a and b*, *a, b and c*.
@Composable
private fun listed(parts: List<String>): String {
    if (parts.size < 2) return parts.joinToString()

    var before = parts.first()
    for (next in parts.subList(1, parts.lastIndex)) before = stringResource(R.string.list_so_far, before, next)

    return stringResource(R.string.list_of_last, before, parts.last())
}
