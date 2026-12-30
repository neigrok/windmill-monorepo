package works.windmill.gym.coach

import android.graphics.ImageDecoder
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import java.io.IOException
import java.nio.ByteBuffer
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import works.windmill.design.bars.BackButton
import works.windmill.design.pages.whileOpen
import works.windmill.design.state.LoadingPage
import works.windmill.design.theme.Space
import works.windmill.gym.R

private val Side = 132.dp

internal sealed interface Shown {
    data object Waiting : Shown

    data object Absent : Shown

    class Here(val picture: ImageBitmap) : Shown
}

// A picture that was sent stays on the phone that sent it, and another one says that it has none.
@Composable
private fun shown(id: String, talks: Talks<*>, side: Int): Shown {
    val shown by produceState<Shown>(Shown.Waiting, id, side) {
        value = when (val sent = talks.sentPicture(id)) {
            is SentPicture.Here -> decoded(sent.bytes, side)
            SentPicture.Elsewhere, SentPicture.Unread -> Shown.Absent
        }
    }
    return shown
}

// No larger than it is drawn: its shorter side is `side` long at least, as far as it has that many.
internal suspend fun decoded(bytes: ByteArray, side: Int): Shown = withContext(Dispatchers.Default) {
    try {
        val picture = ImageDecoder.decodeBitmap(ImageDecoder.createSource(ByteBuffer.wrap(bytes))) { decoder, info, _ ->
            decoder.setTargetSampleSize(maxOf(1, minOf(info.size.width, info.size.height) / side))
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        }
        Shown.Here(picture.asImageBitmap())
    } catch (_: IOException) {
        Shown.Absent
    }
}

@Composable
internal fun SentPhoto(id: String, talks: Talks<*>, onOpen: () -> Unit) {
    val side = with(LocalDensity.current) { Side.roundToPx() }
    val place = Modifier.size(Side).clip(MaterialTheme.shapes.medium)

    when (val shown = shown(id, talks, side)) {
        is Shown.Here -> Image(
            shown.picture,
            contentDescription = stringResource(R.string.photo),
            place.clickable(onClickLabel = stringResource(R.string.enlarge_photo), onClick = onOpen),
            contentScale = ContentScale.Crop,
        )
        Shown.Waiting -> Box(place.background(MaterialTheme.colorScheme.surfaceContainerLow))
        Shown.Absent -> Box(place.background(MaterialTheme.colorScheme.surfaceContainerLow).padding(Space.close), Alignment.Center) {
            NoPhoto()
        }
    }
}

@Composable
private fun NoPhoto() {
    Text(
        stringResource(R.string.photo_unavailable),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        textAlign = TextAlign.Center,
        style = MaterialTheme.typography.bodyMedium,
    )
}

// The whole of it, as large as the window lets it be.
@Composable
fun PhotoPage(place: TalkPlace<*>) {
    val id = whileOpen(place.open.photo) ?: return
    val window = LocalWindowInfo.current.containerSize

    Surface(Modifier.fillMaxSize()) {
        Box(Modifier.systemBarsPadding()) {
            when (val shown = shown(id, place.talks, minOf(window.width, window.height))) {
                is Shown.Here -> Image(shown.picture, stringResource(R.string.photo), Modifier.fillMaxSize(), contentScale = ContentScale.Fit)
                Shown.Waiting -> LoadingPage()
                Shown.Absent -> Box(Modifier.fillMaxSize(), Alignment.Center) { NoPhoto() }
            }
            Box(Modifier.padding(Space.hair)) { BackButton { place.pages.turn(OpenTalk::back) } }
        }
    }
}
