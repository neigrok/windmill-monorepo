package works.windmill.roadmap.steps

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.KeyboardActionHandler
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import works.windmill.design.acts.Field
import works.windmill.design.over.BottomSheet
import works.windmill.design.over.SheetHead
import works.windmill.design.theme.Space
import works.windmill.roadmap.AboutPage
import works.windmill.roadmap.R
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.StepEdit

// What a step is, apart from its texts: its name, its kind, the steps on both of its sides and its links. What is picked is
// written at once, and the name as its field is left or the sheet is closed. One that could not be written stays unsaved on
// the step's page.
@Composable
fun StepDetails(step: String, roadmap: OpenRoadmap, work: RoadmapWork, pages: RoadmapPages) {
    val edit = openStep(roadmap, step, work, onGone = { pages.forgetStep(step) })
    val details = pages.open.details
    val isOpen = details != null && details.list == null && pages.open.about == null

    val leaveName = {
        if (edit.name.text.isBlank()) edit.name.letGo()
        edit.saveName()
    }

    BottomSheet(
        isOpen,
        onClose = {
            leaveName()
            pages.closeDetails()
        },
    ) {
        SheetHead(stringResource(R.string.details))

        Column(Modifier.verticalScroll(rememberScrollState()).navigationBarsPadding().padding(bottom = Space.side)) {
            val page = edit.page ?: return@Column

            NameField(edit, work.store.limits.stepTitle, onLeave = leaveName)
            StepPlaces(
                page,
                roadmap,
                hasOthers = roadmap.counts.total > 1,
                onList = pages::openList,
                onKinds = { pages.openAbout(AboutPage.Kinds) },
                onChange = { work.change(roadmap.id, step, it) },
            )
        }
    }
}

@Composable
private fun NameField(edit: StepEdit, longest: Int, onLeave: () -> Unit) {
    val focus = LocalFocusManager.current
    var isFocused by remember { mutableStateOf(false) }

    Column(Modifier.padding(horizontal = Space.group)) {
        Field(
            edit.name.field,
            stringResource(R.string.name),
            Modifier.onFocusChanged {
                if (isFocused && !it.isFocused) onLeave()
                isFocused = it.isFocused
            },
            inputTransformation = oneLine(longest),
            keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences, imeAction = ImeAction.Done),
            onKeyboardAction = KeyboardActionHandler { focus.clearFocus() },
        )
        edit.nameNow?.let { OvertakenLine(it) }
        if (edit.isUnsaved) RefusalLine(stringResource(R.string.words_not_saved))
    }
}
