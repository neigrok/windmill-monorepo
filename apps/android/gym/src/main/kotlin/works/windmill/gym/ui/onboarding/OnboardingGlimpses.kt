package works.windmill.gym.ui.onboarding

import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.CubicBezierEasing
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.keyframes
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.withFrameNanos
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.RoundRect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.painter.Painter
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.clipPath
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.drawscope.translate
import android.content.res.Resources
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.PlatformTextStyle
import androidx.compose.ui.text.TextMeasurer
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.delay
import works.windmill.gym.R
import androidx.compose.material3.MaterialTheme
import works.windmill.gym.ui.gymColors
import works.windmill.platform.design.LocalWindmillDark
import works.windmill.platform.design.WindmillColor
import works.windmill.platform.design.WindmillMotion


private val easeStandard = CubicBezierEasing(0.4f, 0f, 0.2f, 1f)
private val easeGlow = CubicBezierEasing(0.45f, 0f, 0.15f, 1f)

// The three rooms' card: its words stand from x 36 and wrap 8 short of x 240, where each room's picture starts, so a
// language with longer words takes a second line instead of running under the picture. The 100-high card holds a title
// line and two lines of a room's line.
internal const val ROOM_WORDS_LEFT = 36f
internal const val ROOM_WORDS_WIDTH = 196
internal val ROOM_TITLES = listOf(R.string.onboarding_glimpse_roadmap, R.string.onboarding_glimpse_journal, R.string.onboarding_glimpse_gym)
internal val ROOM_LINES = listOf(R.string.onboarding_glimpse_roadmap_line, R.string.onboarding_glimpse_journal_line, R.string.onboarding_glimpse_gym_line)
internal val roomTitleStyle = glimpseStyle(18, FontWeight.ExtraBold, lineHeight = 22)
internal val roomLineStyle = glimpseStyle(13, FontWeight.Normal, lineHeight = 18)

internal fun glimpseStyle(size: Int, weight: FontWeight, lineHeight: Int, tracking: Float = 0f) = TextStyle(
    fontFamily = FontFamily.Default, fontWeight = weight, fontFeatureSettings = "tnum", fontSize = size.sp, lineHeight = lineHeight.sp,
    letterSpacing = tracking.sp, platformStyle = PlatformTextStyle(includeFontPadding = false),
)

@Composable
fun OnboardingGlimpse(page: Int, active: Boolean, reducedMotion: Boolean, modifier: Modifier = Modifier) {
    val dark = LocalWindmillDark.current
    val scheme = MaterialTheme.colorScheme
    val gym = GymGlimpse(
        RoomPalette(scheme.surface, scheme.surfaceContainer, if (dark) scheme.outline else scheme.outlineVariant,
            scheme.onSurface, scheme.onSurfaceVariant, MaterialTheme.gymColors.inkFaint),
        accent = scheme.primary, accentSoft = scheme.primaryContainer, onAccent = scheme.onPrimary, setDone = scheme.tertiary,
    )
    val beat = remember(page) { Animatable(1f) }
    val breath = if (page == 1 && active && !reducedMotion) {
        val transition = rememberInfiniteTransition(label = "Root crown")
        val phase by transition.animateFloat(0.5f, 0.5f, infiniteRepeatable(keyframes {
            durationMillis = 2400
            0.5f at 0 using easeGlow
            1f at 600 using easeGlow
            0f at 1800 using easeGlow
            0.5f at 2400
        }), label = "Crown breath")
        phase
    } else 0.5f
    var caret by remember(page) { mutableStateOf(true) }
    val duration = if (reducedMotion) 150 else when (page) {
        0 -> 920
        1 -> 637
        2 -> 480
        else -> 870
    }

    LaunchedEffect(page, active, reducedMotion) {
        if (!active) {
            beat.animateTo(1f, tween(150))
            return@LaunchedEffect
        }
        withFrameNanos { }
        beat.snapTo(0f)
        beat.animateTo(1f, tween(duration, easing = LinearEasing))
    }
    LaunchedEffect(page, active, reducedMotion) {
        caret = true
        if (page != 2 || !active || reducedMotion) return@LaunchedEffect
        while (true) {
            delay(530)
            caret = !caret
        }
    }

    // The picture owns its type size; accessibility scale applies to the surrounding words.
    CompositionLocalProvider(LocalDensity provides Density(1f, 1f)) {
        val textMeasurer = rememberTextMeasurer(cacheSize = 48)
        val resources = LocalContext.current.resources
        val workoutClock = painterResource(R.drawable.gym_clock)
        val sinceSetClock = painterResource(R.drawable.gym_stopwatch)
        Canvas(modifier.clearAndSetSemantics { }) {
            val naturalHeight = if (page == 0) 320f else 340f
            val fit = minOf(size.width / 354f, size.height / naturalHeight)
            translate((size.width - 354f * fit) / 2f, (size.height - naturalHeight * fit) / 2f) {
                scale(fit, fit, Offset.Zero) {
                    val painter = GlimpsePainter(this, textMeasurer, dark, gym, workoutClock, sinceSetClock, resources)
                    when (page) {
                        0 -> painter.rooms(beat.value, reducedMotion)
                        1 -> painter.roadmap(beat.value, breath, reducedMotion)
                        2 -> painter.journal(beat.value, caret, reducedMotion)
                        3 -> painter.gym(beat.value, reducedMotion)
                    }
                }
            }
        }
    }
}

// One room's colours in a glimpse: its canvas, card and line, and three inks.
internal data class RoomPalette(
    val canvas: Color,
    val card: Color,
    val line: Color,
    val ink: Color,
    val dim: Color,
    val faint: Color,
)

// Gym's own glimpse reads the room's theme roles.
private class GymGlimpse(val room: RoomPalette, val accent: Color, val accentSoft: Color, val onAccent: Color, val setDone: Color)

// The roadmap and journal rooms and the brand hues as the onboarding draws them, in both modes. This phone carries no
// theme for those rooms, so their colours live here.
internal class GlimpsePalette(dark: Boolean) {
    val roadmap = if (dark) RoomPalette(
        Color(0xFF0B0B0C), Color(0xFF171719), Color(0xFF222224), Color(0xFFF2F0EB),
        Color(0xFFB4B2AC), Color(0xFF7E7C77),
    ) else RoomPalette(
        WindmillColor.neutral50.light, WindmillColor.neutral0.light, WindmillColor.neutral200.light,
        WindmillColor.neutral900.light, WindmillColor.neutral600.light, WindmillColor.neutral500.light,
    )
    val journal = if (dark) RoomPalette(
        Color(0xFF0B0E16), Color(0xFF161921), Color(0xFF20232B), Color(0xFFF1F0EC),
        Color(0xFFB6B5B0), Color(0xFF737476),
    ) else RoomPalette(
        Color(0xFFF7F7F5), Color.White, Color(0xFFE3E0DA), Color(0xFF2A2118),
        Color(0xFF74654F), Color(0xFF8E8272),
    )
    val lamp = if (dark) Color(0xFFE0B972) else Color(0xFF986B1E)
    val terracotta = if (dark) Color(0xFFD98B5F) else Color(0xFFBC6C42)
    val olive = if (dark) Color(0xFF9DAF5C) else WindmillColor.olive500
    val sky = if (dark) Color(0xFF9CBCCA) else Color(0xFF5F8494)
    val gold = if (dark) Color(0xFFE2C274) else Color(0xFFC4972F)
    val oliveRim = if (dark) Color(0xFFB6C385) else olive
    val terracottaRim = if (dark) Color(0xFFE2A887) else terracotta
    val dormantPath = if (dark) Color(0xFF2E2E32) else WindmillColor.neutral300.light
    val litPath = if (dark) roadmap.faint else Color(0xFF9C6B44)
    val clay = Color(0xFFD08A5E)
}

private class GlimpsePainter(
    val draw: DrawScope,
    val measurer: TextMeasurer,
    val dark: Boolean,
    gymGlimpse: GymGlimpse,
    val workoutClock: Painter,
    val sinceSetClock: Painter,
    val resources: Resources,
) {
    private val hues = GlimpsePalette(dark)
    val roadmap = hues.roadmap
    val journal = hues.journal
    val gym = gymGlimpse.room
    val lamp = hues.lamp
    val terracotta = hues.terracotta
    val olive = hues.olive
    val sky = hues.sky
    val gold = hues.gold
    val accent = gymGlimpse.accent
    val accentSoft = gymGlimpse.accentSoft
    val onAccent = gymGlimpse.onAccent
    val setDone = gymGlimpse.setDone

    fun text(
        content: String, x: Float, y: Float, size: Int, color: Color,
        weight: FontWeight = FontWeight.Normal,
        width: Int = 354, lineHeight: Int = size + 4, tracking: Float = 0f,
        centered: Boolean = false, right: Boolean = false,
    ) = text(content, x, y, glimpseStyle(size, weight, lineHeight, tracking), color, width, centered, right)

    fun text(content: String, x: Float, y: Float, style: TextStyle, color: Color, width: Int = 354, centered: Boolean = false, right: Boolean = false) {
        val layout = measurer.measure(AnnotatedString(content), style, constraints = Constraints(maxWidth = width))
        val left = when {
            centered -> x - layout.size.width / 2f
            right -> x - layout.size.width
            else -> x
        }
        draw.drawText(layout, color = color, topLeft = Offset(left, y))
    }

    fun card(height: Float, color: Color, line: Color, radius: Float = 24f, content: () -> Unit) {
        val path = Path().apply { addRoundRect(RoundRect(Rect(0f, 0f, 354f, height), radius, radius)) }
        draw.clipPath(path) {
            draw.drawRect(color, size = Size(354f, height))
            content()
        }
        draw.drawRoundRect(
            line, Offset(0.5f, 0.5f), Size(353f, height - 1f), CornerRadius(radius, radius), style = Stroke(1f),
        )
    }

    fun edge(from: Offset, to: Offset, color: Color, width: Float = 2f) {
        val bend = (to.x - from.x) * 0.5f
        val path = Path().apply {
            moveTo(from.x, from.y)
            cubicTo(from.x + bend, from.y, to.x - bend, to.y, to.x, to.y)
        }
        draw.drawPath(path, color, style = Stroke(width, cap = StrokeCap.Round))
    }

    fun node(center: Offset, radius: Float, fill: Color, ring: Color, width: Float = 2f) {
        draw.drawCircle(fill, radius, center)
        draw.drawCircle(ring, radius - width / 2f, center, style = Stroke(width))
    }

    fun glow(center: Offset, radius: Float, strength: Float) {
        draw.drawCircle(
            Brush.radialGradient(
                0f to lamp.copy(alpha = strength),
                0.5f to lamp.copy(alpha = strength),
                0.72f to lamp.copy(alpha = strength * 0.5f),
                0.9f to lamp.copy(alpha = strength * 0.05f),
                1f to Color.Transparent,
                center = center, radius = radius,
            ),
            radius = radius, center = center,
        )
    }

    fun caption(color: Color) {
        text(resources.getString(R.string.onboarding_glimpse_example), 338f, 14f, 10, color, FontWeight.Medium, tracking = 1.2f, right = true)
    }

    fun roadmap(progress: Float, breath: Float, reduced: Boolean) {
        val travel = if (reduced) progress else easeStandard.transform((progress * 637f / 420f).coerceIn(0f, 1f))
        val ignite = if (reduced) progress else easeStandard.transform(((progress * 637f - 240f) / 280f).coerceIn(0f, 1f))
        card(340f, roadmap.canvas, roadmap.line) {
            val root = Offset(72f, 172f)
            val open = listOf(Offset(176f, 88f), Offset(176f, 172f), Offset(176f, 256f))
            val locked = listOf(Offset(282f, 64f), Offset(282f, 148f), Offset(282f, 232f))
            val dormant = hues.dormantPath
            val lit = hues.litPath
            open.zip(locked).forEach { (from, to) -> edge(from, to, dormant, 1.5f) }
            edge(root, open[0], lit)
            edge(root, open[2], lit)
            edge(root, open[1], dormant)
            draw.drawLine(lit.copy(alpha = if (reduced) travel else 1f), root,
                Offset(root.x + 104f * (if (reduced) 1f else travel), root.y), strokeWidth = 2f)
            if (!reduced && progress > 0f && progress * 637f < 420f) {
                val head = Offset(root.x + 104f * travel, root.y)
                draw.drawLine(Brush.horizontalGradient(listOf(Color.Transparent, roadmap.ink),
                    head.x - 24f, head.x), Offset(head.x - 24f, head.y), head, strokeWidth = 2f)
                draw.drawCircle(roadmap.ink, 3.5f, head)
            }
            draw.drawCircle(olive.copy(alpha = if (reduced) 0.28f else 0.22f + 0.12f * breath),
                if (reduced) 26f else 24f + 4f * breath, root)
            node(root, 15f, olive, hues.oliveRim)
            node(open[0], 13f, terracotta, hues.terracottaRim)
            node(open[1], 13f, roadmap.card, sky.copy(alpha = 0.35f + 0.65f * ignite))
            node(open[2], 13f, roadmap.card, gold)
            listOf(terracotta, sky, gold).zip(locked).forEach { (kind, center) ->
                node(center, 11f, kind.copy(alpha = 0.22f).compositeOver(roadmap.canvas), kind.copy(alpha = 0.35f), 1.5f)
            }
            text(resources.getString(R.string.onboarding_glimpse_learn_to_sail), 72f, 192f, 12, roadmap.ink, weight = FontWeight.SemiBold, centered = true, lineHeight = 16)
            listOf(R.string.onboarding_glimpse_knots, R.string.onboarding_glimpse_rig_the_mast, R.string.onboarding_glimpse_points_of_sail).forEachIndexed { index, label ->
                text(resources.getString(label), 176f, 106f + index * 84f, 12, roadmap.ink, weight = FontWeight.Medium, centered = true, lineHeight = 16)
            }
            listOf(R.string.onboarding_glimpse_capsize_drill, R.string.onboarding_glimpse_reefing, R.string.onboarding_glimpse_read_the_wind).forEachIndexed { index, label ->
                text(resources.getString(label), 282f, 80f + index * 84f, 12, roadmap.faint, weight = FontWeight.Medium, centered = true, lineHeight = 16)
            }
            caption(roadmap.faint)
        }
    }

    fun journal(progress: Float, caret: Boolean, reduced: Boolean) {
        card(340f, journal.canvas, journal.line) {
            glow(Offset(177f, 371f), 220f, (if (dark) 0.18f else 0.12f) *
                if (reduced) progress else easeGlow.transform(progress))
            text(resources.getString(R.string.onboarding_glimpse_yesterday), 24f, 22f, 10, journal.faint, FontWeight.Medium, tracking = 1.2f)
            text(resources.getString(R.string.onboarding_glimpse_yesterday_page), 24f, 43f,
                15, journal.dim, width = 306, lineHeight = 22)
            draw.drawCircle(lamp, 3f, Offset(27f, 125f))
            text(resources.getString(R.string.onboarding_glimpse_tonight), 38f, 117f, 14, journal.ink, FontWeight.ExtraBold, lineHeight = 18)
            text(resources.getString(R.string.onboarding_glimpse_tonight_page), 24f, 144f,
                17, journal.ink, width = 306, lineHeight = 25)
            if (caret) draw.drawRoundRect(lamp, Offset(203f, 169f), Size(2f, 22f), CornerRadius(1f))
            listOf(R.string.onboarding_glimpse_mood to 7, R.string.onboarding_glimpse_energy to 5).forEachIndexed { index, (label, count) ->
                text(resources.getString(label), 24f, 236f + index * 24f, 11, journal.faint.copy(alpha = 0.55f), lineHeight = 14)
                repeat(count) { dot ->
                    draw.drawCircle(journal.faint.copy(alpha = 0.55f), 4.5f,
                        Offset(85f + dot * 18f, 243f + index * 24f), style = Stroke(0.8f))
                }
            }
            text(resources.getString(R.string.onboarding_glimpse_saved), 338f, 310f, 10, journal.faint, tracking = 0.6f, right = true)
            caption(journal.faint)
        }
    }

    fun gym(progress: Float, reduced: Boolean) {
        val elapsed = progress * 870f
        val done = if (reduced) 1f else easeStandard.transform(((elapsed - 150f) / 320f).coerceIn(0f, 1f))
        card(340f, gym.canvas, gym.line) {
            text(resources.getString(R.string.onboarding_glimpse_squat), 20f, 18f, 22, gym.ink, FontWeight.ExtraBold, lineHeight = 28)
            listOf(workoutClock, sinceSetClock).forEachIndexed { index, icon ->
                val left = 105f + index * 72f
                draw.translate(left, 51f) {
                    with(icon) { draw(Size(12f, 12f), colorFilter = ColorFilter.tint(gym.dim)) }
                }
                text("0:22", left + 17f, 49f, 11, gym.dim, lineHeight = 16)
            }
            repeat(3) { index ->
                val top = 72f + index * 25f
                val current = index == 2
                if (current) {
                    draw.drawRoundRect(accentSoft, Offset(20f, top), Size(314f, 26f), CornerRadius(8f))
                    draw.drawRoundRect(accent, Offset(20f, top), Size(3f, 26f), CornerRadius(2f))
                }
                text(if (current) resources.getString(R.string.onboarding_glimpse_set_3) else "${index + 1}", 32f, top + 5f, 12,
                    if (current) accent else gym.dim,
                    if (current) FontWeight.Bold else FontWeight.Normal, lineHeight = 16)
                text(resources.getString(R.string.onboarding_glimpse_set_line), 90f, top + 5f, 12, gym.dim, lineHeight = 16)
                check(Offset(318f, top + 13f), setDone,
                    progress = if (current) done else 1f, alpha = if (current) done else 1f)
            }
            text("100", 20f, 164f, 64, gym.ink, FontWeight.ExtraBold, lineHeight = 72, tracking = -1f)
            text(resources.getString(R.string.onboarding_glimpse_kg_total), 142f, 204f, 16, gym.dim, lineHeight = 22)
            text(resources.getString(R.string.onboarding_glimpse_five_reps), 20f, 242f, 15, gym.ink, weight = FontWeight.Medium, lineHeight = 20)
            val press = if (reduced || elapsed >= 150f) 1f else 1f - 0.03f *
                (1f - kotlin.math.abs(elapsed - 75f) / 75f)
            draw.scale(press, press, Offset(177f, 298f)) {
                draw.drawRoundRect(accent, Offset(20f, 276f), Size(314f, 44f), CornerRadius(16f))
                text(resources.getString(R.string.onboarding_glimpse_log_set), 177f, 288f, 15, onAccent, FontWeight.ExtraBold,
                    centered = true, lineHeight = 20)
            }
            caption(gym.faint)
        }
    }

    fun check(center: Offset, color: Color, progress: Float = 1f, alpha: Float = 1f) {
        val first = Offset(center.x - 4f, center.y)
        val elbow = Offset(center.x - 1f, center.y + 3f)
        val end = Offset(center.x + 5f, center.y - 4f)
        val part = (progress / 0.35f).coerceIn(0f, 1f)
        draw.drawLine(color.copy(alpha = alpha), first, first + (elbow - first) * part,
            strokeWidth = 1.6f, cap = StrokeCap.Round)
        if (progress > 0.35f) draw.drawLine(color.copy(alpha = alpha), elbow,
            elbow + (end - elbow) * ((progress - 0.35f) / 0.65f), strokeWidth = 1.6f, cap = StrokeCap.Round)
    }

    fun rooms(progress: Float, reduced: Boolean) {
        val palettes = listOf(roadmap, journal, gym)
        palettes.forEachIndexed { index, palette ->
            val appear = if (reduced) progress else WindmillMotion.easeSoft.transform(
                ((progress * 920f - index * 320f) / 280f).coerceIn(0f, 1f))
            draw.translate(0f, index * 110f + if (reduced) 0f else (1f - appear) * 8f) {
                draw.drawContext.canvas.saveLayer(Rect(0f, 0f, 354f, 100f), androidx.compose.ui.graphics.Paint().apply { alpha = appear })
                card(100f, palette.canvas, palette.line, 20f) {
                    val dot = when (index) { 0 -> terracotta; 1 -> lamp; else -> accent }
                    draw.drawCircle(dot, 3.5f, Offset(24f, 33f))
                    text(resources.getString(ROOM_TITLES[index]), ROOM_WORDS_LEFT, 22f, roomTitleStyle, palette.ink, ROOM_WORDS_WIDTH)
                    text(resources.getString(ROOM_LINES[index]), ROOM_WORDS_LEFT, 50f, roomLineStyle, palette.dim, ROOM_WORDS_WIDTH)
                    when (index) {
                        0 -> {
                            val root = Offset(258f, 50f)
                            val skyNode = Offset(302f, 32f)
                            val clayNode = Offset(302f, 68f)
                            val lit = hues.litPath
                            val dormant = hues.dormantPath
                            edge(root, skyNode, lit, 1.5f); edge(root, clayNode, lit, 1.5f)
                            edge(skyNode, Offset(332f, 20f), dormant, 1f)
                            edge(clayNode, Offset(332f, 80f), dormant, 1f)
                            draw.drawCircle(olive.copy(alpha = 0.28f), 15f, root)
                            node(root, 9f, olive, hues.oliveRim, 1.5f)
                            node(skyNode, 7f, roadmap.card, sky, 1.5f)
                            node(clayNode, 7f, terracotta, hues.terracottaRim, 1.5f)
                            node(Offset(332f, 20f), 6f, sky.copy(alpha = 0.22f).compositeOver(roadmap.canvas), sky.copy(alpha = 0.35f), 1f)
                            node(Offset(332f, 80f), 6f, gold.copy(alpha = 0.22f).compositeOver(roadmap.canvas), gold.copy(alpha = 0.35f), 1f)
                        }
                        1 -> {
                            glow(Offset(300f, 120f), 106f, if (dark) 0.24f else 0.12f)
                            draw.drawRoundRect(journal.faint.copy(alpha = 0.7f), Offset(254f, 30f), Size(72f, 3f), CornerRadius(2f))
                            draw.drawRoundRect(journal.faint.copy(alpha = 0.7f), Offset(254f, 40f), Size(46f, 3f), CornerRadius(2f))
                            draw.drawRoundRect(journal.ink, Offset(254f, 62f), Size(60f, 3f), CornerRadius(2f))
                            draw.drawRoundRect(lamp, Offset(320f, 56f), Size(2f, 14f), CornerRadius(1f))
                        }
                        2 -> {
                            text("100", 240f, 26f, 30, gym.ink, FontWeight.Medium,
                                lineHeight = 34, tracking = -1f)
                            text(resources.getString(R.string.onboarding_glimpse_kg_by_five), 240f, 62f, 11, gym.dim)
                            draw.drawCircle(accent, 11f, Offset(327f, 50f))
                            check(Offset(327f, 50f), onAccent)
                        }
                    }
                }
                draw.drawContext.canvas.restore()
            }
        }
    }
}
