package works.windmill.coach.field

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldLineLimits
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.unit.dp
import works.windmill.coach.R
import works.windmill.coach.Shown
import works.windmill.coach.decoded
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.IconButtonStyle
import works.windmill.design.acts.Progress
import works.windmill.design.acts.ProgressSize
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuItem
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText

private val PhotoSide = 56.dp

// The most lines that show at once. More of them scroll, so the conversation keeps its place.
private const val MOST_LINES = 5
private const val MOST_LARGE_LINES = 3

// What stands at the end of the field. One that is none has no button.
internal class FieldActs(
    val isAnsweringHere: Boolean,
    val isStopping: Boolean,
    val maySend: Boolean,
    val onPhoto: ((PhotoSource) -> Unit)?,
    val onEnlarge: (String) -> Unit,
    val onSend: (() -> Unit)?,
    val onStop: (() -> Unit)?,
)

// A photo and words for Coach. While an answer is written here the next question is typed, and Stop stands where Send was.
@Composable
internal fun CoachField(
    question: TypedQuestion,
    hint: String,
    sources: List<PhotoSource>,
    acts: FieldActs,
    interactions: MutableInteractionSource,
    focus: FocusRequester,
    modifier: Modifier = Modifier,
) {
    val isOpen = question.stands == TypedQuestion.Stands.Here

    Surface(
        modifier.fillMaxWidth(),
        RoundedCornerShape(28.dp),
        color = MaterialTheme.colorScheme.secondaryContainer,
        contentColor = MaterialTheme.colorScheme.onSurface,
    ) {
        Column(Modifier.padding(Space.hair)) {
            PhotoBeside(question, isOpen, acts.onEnlarge)

            Row(verticalAlignment = Alignment.Bottom) {
                PhotoMenu(sources, acts.onPhoto.takeIf { isOpen && question.photo !is TypedPhoto.Preparing })
                Words(question, hint, isOpen, interactions, Modifier.weight(1f).focusRequester(focus))

                if (acts.isAnsweringHere) {
                    acts.onStop?.let { IconButton(Design.drawable.stop_filled, stringResource(R.string.stop_response), it, enabled = !acts.isStopping) }
                } else {
                    acts.onSend?.let {
                        val says = stringResource(R.string.send_to_coach)
                        IconButton(Design.drawable.arrow_upward, says, it, style = IconButtonStyle.Send, enabled = isOpen && acts.maySend)
                    }
                }
            }
        }
    }
}

@Composable
private fun Words(question: TypedQuestion, hint: String, isOpen: Boolean, interactions: MutableInteractionSource, modifier: Modifier) {
    val style = MaterialTheme.typography.bodyLarge

    BasicTextField(
        question.words,
        modifier.semantics { contentDescription = hint },
        enabled = isOpen,
        textStyle = style.copy(color = MaterialTheme.colorScheme.onSurface),
        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences),
        lineLimits = TextFieldLineLimits.MultiLine(maxHeightInLines = if (largeText) MOST_LARGE_LINES else MOST_LINES),
        interactionSource = interactions,
        cursorBrush = SolidColor(MaterialTheme.colorScheme.primary),
        decorator = { words ->
            Box(Modifier.heightIn(min = 48.dp).padding(horizontal = Space.close, vertical = Space.line), Alignment.CenterStart) {
                if (question.words.text.isEmpty()) Text(hint, color = MaterialTheme.colorScheme.onSurfaceVariant, style = style)
                words()
            }
        },
    )
}

@Composable
private fun PhotoMenu(sources: List<PhotoSource>, onPhoto: ((PhotoSource) -> Unit)?) {
    var isOpen by remember { mutableStateOf(false) }

    Box {
        IconButton(Design.drawable.add, stringResource(R.string.add_photo), { isOpen = true }, enabled = onPhoto != null)

        Menu(isOpen, onDismiss = { isOpen = false }) {
            for (source in sources) {
                MenuItem(
                    stringResource(source.words),
                    onClick = {
                        isOpen = false
                        onPhoto?.invoke(source)
                    },
                    source.symbol,
                )
            }
        }
    }
}

// The photo as it will be sent, with its way out at its corner.
@Composable
private fun PhotoBeside(question: TypedQuestion, isOpen: Boolean, onEnlarge: (String) -> Unit) {
    val photo = question.photo
    if (photo == TypedPhoto.None) return

    Box(Modifier.padding(start = Space.line, top = Space.line)) {
        Box(
            Modifier.size(PhotoSide).clip(MaterialTheme.shapes.small).background(MaterialTheme.colorScheme.surfaceContainerLow),
            Alignment.Center,
        ) {
            when (photo) {
                TypedPhoto.None -> Unit
                is TypedPhoto.Preparing -> {
                    val says = stringResource(R.string.preparing_photo)
                    Box(Modifier.semantics { contentDescription = says }) { Progress(ProgressSize.Line) }
                }
                is TypedPhoto.Here -> ChosenPhoto(photo) { onEnlarge(photo.asked.id) }
            }
        }

        if (photo is TypedPhoto.Here && isOpen) {
            IconButton(
                Design.drawable.cancel_filled,
                stringResource(R.string.remove_photo),
                question::removePhoto,
                Modifier.align(Alignment.TopEnd).offset(x = Space.group, y = -Space.group),
            )
        }
    }
}

@Composable
private fun ChosenPhoto(photo: TypedPhoto.Here, onEnlarge: () -> Unit) {
    val side = with(LocalDensity.current) { PhotoSide.roundToPx() }
    val shown by produceState<Shown>(Shown.Waiting, photo) { value = photo.bytes?.let { decoded(it, side) } ?: Shown.Absent }

    when (val shown = shown) {
        is Shown.Here -> Image(
            shown.picture,
            stringResource(R.string.photo),
            Modifier.size(PhotoSide).clickable(onClickLabel = stringResource(R.string.enlarge_photo), onClick = onEnlarge),
            contentScale = ContentScale.Crop,
        )
        Shown.Absent -> Icon(painterResource(Design.drawable.photo_library), stringResource(R.string.photo))
        Shown.Waiting -> {}
    }
}
