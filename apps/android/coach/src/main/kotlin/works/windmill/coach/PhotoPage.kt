package works.windmill.coach

import androidx.compose.animation.core.animate
import androidx.compose.foundation.Image
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.rememberTransformableState
import androidx.compose.foundation.gestures.transformable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBarsPadding
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.geometry.center
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.toSize
import kotlinx.coroutines.launch
import works.windmill.coach.R
import works.windmill.design.R as Design
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.IconButtonStyle
import works.windmill.design.pages.whileOpen
import works.windmill.design.state.LoadingPage
import works.windmill.design.theme.Space

private const val NEAREST = 4f
private const val TWICE = 2f

// The whole of a photo, as large as the window lets it be, until one looks closer.
@Composable
fun PhotoPage(place: TalkPlace<*>) {
    val id = whileOpen(place.open.photo) ?: return
    val window = LocalWindowInfo.current.containerSize

    Surface(Modifier.fillMaxSize()) {
        Box(Modifier.systemBarsPadding()) {
            when (val shown = shown(id, place.talks, minOf(window.width, window.height))) {
                is Shown.Here -> Closely(shown.picture)
                Shown.Waiting -> LoadingPage()
                Shown.Absent -> Box(Modifier.fillMaxSize(), Alignment.Center) { NoPhoto() }
            }
            IconButton(
                Design.drawable.arrow_back,
                stringResource(Design.string.back),
                { place.pages.turn(OpenTalk::back) },
                Modifier.padding(Space.hair),
                IconButtonStyle.Small,
            )
        }
    }
}

// Two fingers bring it nearer and one looks around in it. A double tap brings what was tapped to twice its size, and back.
@Composable
private fun Closely(picture: ImageBitmap) {
    val near = remember(picture) { Nearness(Size(picture.width.toFloat(), picture.height.toFloat())) }
    val moves = rememberTransformableState { fingers, by, way, _ -> near.move(fingers, near.zoom * by, way) }
    val scope = rememberCoroutineScope()

    Image(
        picture,
        stringResource(R.string.photo),
        Modifier
            .fillMaxSize()
            .onSizeChanged { near.fit(it.toSize()) }
            .transformable(moves)
            .pointerInput(near) {
                detectTapGestures(
                    onDoubleTap = { tapped ->
                        val to = if (near.zoom > 1f) 1f else TWICE
                        scope.launch { moves.transform { animate(near.zoom, to) { zoom, _ -> near.move(tapped, zoom) } } }
                    },
                )
            }
            .graphicsLayer {
                scaleX = near.zoom
                scaleY = near.zoom
                translationX = near.shift.x
                translationY = near.shift.y
            },
        contentScale = ContentScale.Fit,
    )
}

// How near a photo is looked at, and how far its middle lies from the window's, in px.
@Stable
internal class Nearness(private val photo: Size) {
    private var window = Size.Zero

    var zoom by mutableFloatStateOf(1f)
        private set
    var shift by mutableStateOf(Offset.Zero)
        private set

    fun fit(window: Size) {
        this.window = window
        move(window.center, zoom)
    }

    // What lies under the fingers stays under them, and an edge of the photo never comes into a window that it fills.
    fun move(fingers: Offset, to: Float, way: Offset = Offset.Zero) {
        val nearness = to.coerceIn(1f, NEAREST)
        val from = fingers - window.center
        val moved = from - (from - shift) * (nearness / zoom) + way

        val drawn = photo * minOf(window.width / photo.width, window.height / photo.height) * nearness
        val across = maxOf(0f, drawn.width - window.width) / 2
        val down = maxOf(0f, drawn.height - window.height) / 2

        zoom = nearness
        shift = Offset(moved.x.coerceIn(-across, across), moved.y.coerceIn(-down, down))
    }
}
