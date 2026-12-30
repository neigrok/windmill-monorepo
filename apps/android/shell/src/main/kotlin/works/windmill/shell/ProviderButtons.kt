package works.windmill.shell

import androidx.annotation.StringRes
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import works.windmill.design.R as Design
import works.windmill.design.acts.ButtonSize
import works.windmill.design.theme.Space

// By Google's own rules (developers.google.com/identity/branding-guidelines): white, with its mark and its colours, by day
// and by night.
@Composable
internal fun GoogleButton(size: ButtonSize, isResting: Boolean, onTap: () -> Unit, modifier: Modifier = Modifier) = ProviderButton(
    R.string.continue_with_google,
    size,
    isResting,
    onTap,
    ground = Color.White,
    ink = Color(0xFF1F1F1F),
    edge = BorderStroke(1.dp, Color(0xFF747775)),
    modifier,
) { square -> GoogleMark(Modifier.size(square)) }

// By Apple's own rules (developer.apple.com/design/human-interface-guidelines/sign-in-with-apple): black by day and white
// by night, its mark in the colour of the words, and as high as whatever other way in stands beside it.
@Composable
internal fun AppleButton(size: ButtonSize, isResting: Boolean, onTap: () -> Unit, modifier: Modifier = Modifier) {
    val isNight = MaterialTheme.colorScheme.surface.luminance() < 0.5f
    val ink = if (isNight) Color.Black else Color.White

    ProviderButton(
        R.string.continue_with_apple,
        size,
        isResting,
        onTap,
        ground = if (isNight) Color.White else Color.Black,
        ink,
        edge = null,
        modifier,
    ) { square -> AppleMark(square, ink) }
}

// Mark and words grow together, so nothing here is of our palette or of our type.
@Composable
private fun ProviderButton(
    @StringRes words: Int,
    size: ButtonSize,
    isResting: Boolean,
    onTap: () -> Unit,
    ground: Color,
    ink: Color,
    edge: BorderStroke?,
    modifier: Modifier,
    mark: @Composable (Dp) -> Unit,
) {
    val growth = LocalDensity.current.fontScale.coerceIn(1f, 1.6f)
    val unscaled = LocalDensity.current.fontScale
    val (height, square, letters) = when (size) {
        ButtonSize.Large -> Triple(56.dp, 24.dp, 16)
        ButtonSize.Small -> Triple(40.dp, 20.dp, 14)
    }

    Surface(
        onTap,
        modifier.fillMaxWidth().alpha(if (isResting) 0.38f else 1f).semantics { role = Role.Button },
        enabled = !isResting,
        shape = CircleShape,
        color = ground,
        contentColor = ink,
        border = edge,
    ) {
        Row(
            Modifier.heightIn(min = height * growth).padding(horizontal = Space.side, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(10.dp * growth, Alignment.CenterHorizontally),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            mark(square * growth)
            Text(
                stringResource(words),
                textAlign = TextAlign.Center,
                style = MaterialTheme.typography.labelLarge.copy(
                    fontSize = (letters * growth / unscaled).sp,
                    lineHeight = ((letters + 6) * growth / unscaled).sp,
                    fontWeight = FontWeight.Medium,
                    letterSpacing = 0.sp,
                ),
            )
        }
    }
}

// Its four colours never change.
@Composable
internal fun GoogleMark(modifier: Modifier = Modifier) =
    Image(painterResource(Design.drawable.google_mark), contentDescription = null, modifier)

// Apple's own artwork, which stands on no grid of ours: three quarters of its square high.
@Composable
internal fun AppleMark(size: Dp, ink: Color) = Box(Modifier.size(size), contentAlignment = Alignment.Center) {
    Icon(
        painterResource(Design.drawable.apple_mark),
        contentDescription = null,
        Modifier.size(width = size * 0.6146f, height = size * 0.75f),
        tint = ink,
    )
}
