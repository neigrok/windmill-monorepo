package works.windmill.roadmap.deleting

import android.icu.text.ListFormatter
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import works.windmill.design.R as Design
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.words.number
import works.windmill.roadmap.R
import works.windmill.roadmap.counted
import works.windmill.roadmap.kept.Belongings
import works.windmill.roadmap.kept.Deletion
import works.windmill.roadmap.kept.Openers
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.roadmapTitle
import works.windmill.roadmap.stepTitle

// Asks once before anything is deleted, by its name or its number, and tells all that goes with it.
@Composable
internal fun DeletionQuestion(work: RoadmapWork) {
    val deletion = work.asked ?: return
    val haptics = LocalHapticFeedback.current

    LaunchedEffect(deletion) { haptics.performHapticFeedback(HapticFeedbackType.LongPress) }

    val title = when (deletion) {
        is Deletion.OfStep -> stringResource(R.string.delete_question, stepTitle(deletion.title))
        is Deletion.OfSteps -> counted(R.plurals.delete_steps_question, deletion.chosen.count)
        is Deletion.OfRoadmap -> stringResource(R.string.delete_question, roadmapTitle(deletion.title))
        is Deletion.OfFolder -> stringResource(R.string.delete_question, deletion.folder.name)
    }
    val yes = when (deletion) {
        is Deletion.OfStep -> stringResource(R.string.delete_step)
        is Deletion.OfSteps -> counted(R.plurals.delete_steps, deletion.chosen.count)
        is Deletion.OfRoadmap -> stringResource(R.string.delete_roadmap)
        is Deletion.OfFolder -> if (deletion.roadmaps.isEmpty()) {
            stringResource(R.string.delete_folder)
        } else {
            counted(R.plurals.delete_roadmaps_too, deletion.roadmaps.size)
        }
    }
    val confirm = { chosen: Deletion ->
        haptics.performHapticFeedback(HapticFeedbackType.Confirm)
        work.confirm(chosen)
    }

    // The roadmaps of a folder can stay.
    val lesser = (deletion as? Deletion.OfFolder)?.takeIf { it.roadmaps.isNotEmpty() }?.folderOnly
    val other = lesser?.let { Answer(stringResource(R.string.delete_folder_only)) { confirm(it) } }

    Dialog(
        title = title,
        yes = Answer(yes, destroys = true) { confirm(deletion) },
        onNo = work::cancel,
        text = cost(deletion),
        no = stringResource(Design.string.cancel),
        other = other,
    )
}

// What goes, what is left behind without it, and that it is for good.
@Composable
private fun cost(deletion: Deletion): String {
    val goes = when (deletion) {
        is Deletion.OfStep -> listOf(belongings(deletion.belongings))
        is Deletion.OfSteps -> listOf(roadmaps(deletion))
        is Deletion.OfRoadmap -> listOf(deletion.openers?.let { "${alsoRemoved(it)}." })
        is Deletion.OfFolder -> {
            val roadmaps = deletion.roadmaps.size
            val openers = deletion.openers ?: 0
            listOf(
                if (deletion.hasGuide) stringResource(R.string.its_guide_goes) else null,
                if (roadmaps > 0) counted(R.plurals.keep_roadmaps_or_not, roadmaps) else null,
                if (openers > 0) counted(R.plurals.also_removes_steps_elsewhere, openers) else null,
            )
        }
    }
    val words = if (deletion.losesWords) stringResource(R.string.unsaved_words_go) else null
    val left = when (deletion) {
        is Deletion.OfStep -> deletion.openers?.let { leftWithout(it) }
        is Deletion.OfSteps, is Deletion.OfRoadmap, is Deletion.OfFolder -> null
    }

    return (goes + words + left + stringResource(Design.string.cannot_undo_this)).filterNotNull().joinToString(" ")
}

@Composable
private fun belongings(own: Belongings): String? {
    val subtree = own.subtree
    val things = listOfNotNull(
        when {
            subtree == null || subtree.steps == 0 -> null
            subtree.steps == null -> stringResource(R.string.subtree)
            else -> counted(R.plurals.count_of_steps, subtree.steps)
        },
        if (own.hasNote) stringResource(R.string.its_note) else null,
        if (own.subtasks > 0) counted(R.plurals.count_of_subtasks, own.subtasks) else null,
        if (own.links > 0) counted(R.plurals.count_of_links, own.links) else null,
    )
    if (things.isEmpty()) return null

    val listed = ListFormatter.getInstance(LocalConfiguration.current.locales[0]).format(things)
    val isOne = things.size == 1 && (subtree?.steps ?: 1) == 1 && own.subtasks <= 1 && own.links <= 1
    return stringResource(if (isOne) R.string.it_goes else R.string.they_go, listed)
}

@Composable
private fun roadmaps(deletion: Deletion.OfSteps): String? {
    if (deletion.roadmaps == 0) return null
    if (deletion.roadmaps == 1) return stringResource(R.string.roadmap_goes_with_them, roadmapTitle(deletion.owned))
    return counted(R.plurals.roadmaps_go_with_them, deletion.roadmaps)
}

// Who holds the steps that open what is deleted: named where one, two or the first two can be.
private sealed interface Holders {
    class One(val name: String) : Holders

    class Two(val first: String, val second: String) : Holders

    class More(val first: String, val second: String, val others: Int) : Holders

    data object Another : Holders

    class Unnamed(val roadmaps: Int) : Holders
}

private val Openers.holders: Holders
    get() = when {
        roadmaps == 1 && named.size == 1 -> Holders.One(named[0])
        roadmaps == 1 -> Holders.Another
        roadmaps == 2 && named.size == 2 -> Holders.Two(named[0], named[1])
        roadmaps > 2 && named.size >= 2 -> Holders.More(named[0], named[1], roadmaps - 2)
        else -> Holders.Unnamed(roadmaps)
    }

// The steps elsewhere that open a step's roadmap stay, and lead nowhere.
@Composable
private fun leftWithout(openers: Openers): String? {
    if (openers.steps == 0) return null
    val steps = openers.steps
    val deep = openers.openSubtrees

    return when (val who = openers.holders) {
        is Holders.One -> if (steps == 1) {
            stringResource(if (deep) R.string.left_one_deep else R.string.left_one, who.name)
        } else {
            sentence(if (deep) R.plurals.left_in_one_deep else R.plurals.left_in_one, steps, who.name)
        }
        is Holders.Two -> sentence(if (deep) R.plurals.left_in_two_deep else R.plurals.left_in_two, steps, who.first, who.second)
        is Holders.More -> if (deep) {
            val those = counted(R.plurals.left_in_more_deep_steps, steps)
            stringResource(R.string.left_in_more_deep, those, who.first, who.second, counted(R.plurals.left_in_more_deep_more, who.others))
        } else {
            val those = counted(R.plurals.left_in_more_steps, steps)
            stringResource(R.string.left_in_more, those, who.first, who.second, counted(R.plurals.left_in_more_more, who.others))
        }
        Holders.Another -> if (steps == 1) {
            stringResource(if (deep) R.string.left_another_one_deep else R.string.left_another_one)
        } else {
            sentence(if (deep) R.plurals.left_in_another_deep else R.plurals.left_in_another, steps)
        }
        is Holders.Unnamed -> if (deep) {
            val those = counted(R.plurals.left_in_unnamed_deep_steps, steps)
            stringResource(R.string.left_in_unnamed_deep, those, counted(R.plurals.left_in_unnamed_deep_roadmaps, who.roadmaps))
        } else {
            val those = counted(R.plurals.left_in_unnamed_steps, steps)
            stringResource(R.string.left_in_unnamed, those, counted(R.plurals.left_in_unnamed_roadmaps, who.roadmaps))
        }
    }
}

// The steps elsewhere that open a roadmap go with it.
@Composable
private fun alsoRemoved(openers: Openers): String {
    val steps = openers.steps
    val deep = openers.openSubtrees

    return when (val who = openers.holders) {
        is Holders.One -> if (steps == 1) {
            stringResource(if (deep) R.string.also_one_deep else R.string.also_one, who.name)
        } else {
            sentence(if (deep) R.plurals.also_in_one_deep else R.plurals.also_in_one, steps, who.name)
        }
        is Holders.Two -> sentence(if (deep) R.plurals.also_in_two_deep else R.plurals.also_in_two, steps, who.first, who.second)
        is Holders.More -> if (deep) {
            val those = counted(R.plurals.also_in_more_deep_steps, steps)
            stringResource(R.string.also_in_more_deep, those, who.first, who.second, counted(R.plurals.also_in_more_deep_more, who.others))
        } else {
            val those = counted(R.plurals.also_in_more_steps, steps)
            stringResource(R.string.also_in_more, those, who.first, who.second, counted(R.plurals.also_in_more_more, who.others))
        }
        Holders.Another -> if (steps == 1) {
            stringResource(if (deep) R.string.also_another_one_deep else R.string.also_another_one)
        } else {
            sentence(if (deep) R.plurals.also_in_another_deep else R.plurals.also_in_another, steps)
        }
        is Holders.Unnamed -> if (deep) {
            val those = counted(R.plurals.also_in_unnamed_deep_steps, steps)
            stringResource(R.string.also_in_unnamed_deep, those, counted(R.plurals.also_in_unnamed_deep_roadmaps, who.roadmaps))
        } else {
            val those = counted(R.plurals.also_in_unnamed_steps, steps)
            stringResource(R.string.also_in_unnamed, those, counted(R.plurals.also_in_unnamed_roadmaps, who.roadmaps))
        }
    }
}

@Composable
private fun sentence(words: Int, steps: Int, vararg others: String): String =
    pluralStringResource(words, steps, number(steps), *others)
