package works.windmill.roadmap.folders

import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import kotlinx.serialization.Serializable
import works.windmill.design.R as Design
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.Field
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.roadmap.R
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.kept.Folder
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.Roadmaps
import works.windmill.roadmap.kept.listing
import works.windmill.roadmap.refusalWords
import works.windmill.roadmap.steps.oneLine

// The name of a folder as it is typed: of the one that is renamed, or of a new one, which may be made for a roadmap.
@Serializable
data class FolderNaming(
    val folder: Folder? = null,
    val roadmap: String? = null,
    val typed: String = folder?.name.orEmpty(),
    val refusal: Refusal? = null,
) {
    val canBeSaved get() = typed.isNotBlank()

    // What was wrong with a name is said until another one is typed.
    fun with(words: String) = if (words == typed) this else copy(typed = words, refusal = null)

    // None once the folder is deleted. A new one whose roadmap is deleted is made empty.
    fun following(roadmaps: Roadmaps): FolderNaming? {
        if (folder == null) return copy(roadmap = roadmap?.takeIf { roadmaps.listing(it) != null })

        return roadmaps.standing(folder)?.let { copy(folder = it) }
    }
}

@Composable
internal fun FolderNameDialog(naming: FolderNaming, work: RoadmapWork, pages: RoadmapPages) {
    val name = rememberTextFieldState(naming.typed)
    val focus = remember { FocusRequester() }
    val isNew = naming.folder == null
    val save = {
        val typed = naming.with(name.text.toString())
        when {
            !typed.canBeSaved -> Unit
            typed.folder == null -> work.createFolder(typed.typed, typed.roadmap)
            else -> work.renameFolder(typed.folder, typed.typed)
        }
    }

    LaunchedEffect(Unit) {
        focus.requestFocus()
        snapshotFlow { name.text.toString() }.collect(pages::typeFolderName)
    }

    Dialog(
        title = stringResource(if (isNew) R.string.new_folder else R.string.rename_folder),
        yes = Answer(
            stringResource(if (isNew) R.string.create else R.string.rename),
            state = if (naming.canBeSaved) ButtonState.Enabled else ButtonState.Disabled,
            act = save,
        ),
        onNo = pages::closeFolderNaming,
        no = stringResource(Design.string.cancel),
        field = {
            Field(
                name,
                stringResource(R.string.name),
                Modifier.focusRequester(focus),
                error = naming.refusal?.let { refusalWords(it) },
                inputTransformation = oneLine(work.store.limits.folderName),
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences, imeAction = ImeAction.Done),
                onKeyboardAction = { save() },
            )
        },
    )
}
