package works.windmill.design.theme

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.ColorScheme
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.compositeOver
import androidx.compose.ui.graphics.luminance
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.unit.dp
import java.io.File
import java.util.Locale
import org.junit.Assert.assertEquals
import org.junit.Test

// Holds the theme to Figma, whose words figma/read-look.js has written into figma/look.tsv.
class LookTest {
    private class Look(val palette: Palette, val dark: Boolean, val figma: Map<String, Color>) {
        override fun toString() = "$palette by ${if (dark) "night" else "day"}"
    }

    private val rows = File("figma/look.tsv").readLines().map { it.split('\t') }.groupBy { it.first() }

    private val looks = Palette.entries.flatMap { palette ->
        val worn = rows.getValue("colour").filter { it[1] == palette.name || it[1] == "Every room" }

        listOf(
            Look(palette, dark = false, worn.associate { it[2] to colour(it[3]) }),
            Look(palette, dark = true, worn.associate { it[2] to colour(it[4]) }),
        )
    }

    private val roles = mapOf(
        "surface" to ColorScheme::surface,
        "surface-container-lowest" to ColorScheme::surfaceContainerLowest,
        "surface-container-low" to ColorScheme::surfaceContainerLow,
        "surface-container" to ColorScheme::surfaceContainer,
        "surface-container-high" to ColorScheme::surfaceContainerHigh,
        "secondary-container" to ColorScheme::secondaryContainer,
        "on-surface" to ColorScheme::onSurface,
        "on-surface-variant" to ColorScheme::onSurfaceVariant,
        "outline" to ColorScheme::outline,
        "outline-variant" to ColorScheme::outlineVariant,
        "primary" to ColorScheme::primary,
        "on-primary" to ColorScheme::onPrimary,
        "primary-container" to ColorScheme::primaryContainer,
        "scrim" to ColorScheme::scrim,
        "inverse-surface" to ColorScheme::inverseSurface,
        "inverse-on-surface" to ColorScheme::inverseOnSurface,
        "inverse-primary" to ColorScheme::inversePrimary,
        "error" to ColorScheme::error,
        "on-error" to ColorScheme::onError,
    )

    private val own = mapOf(
        "windmill/done" to OwnColours::done,
        "windmill/record" to OwnColours::record,
        "windmill/alarm" to OwnColours::alarm,
    )

    private val type = mapOf(
        "Display Large" to WindmillType.displayLarge,
        "Display Small" to WindmillType.displaySmall,
        "Headline Large" to WindmillType.headlineLarge,
        "Title Large Emphasized" to WindmillType.titleLargeEmphasized,
        "Title Large" to WindmillType.titleLarge,
        "Title Medium" to WindmillType.titleMedium,
        "Lead" to WindmillType.lead,
        "Body Large" to WindmillType.bodyLarge,
        "Body Medium" to WindmillType.bodyMedium,
        "Body Small" to WindmillType.bodySmall,
        "Label Large" to WindmillType.labelLarge,
        "Label Medium" to WindmillType.labelMedium,
    )

    @Test
    fun `every room wears the colours that Figma gives it, by day and by night`() {
        val wrong = looks.flatMap { look ->
            val scheme = colourScheme(look.palette, look.dark)
            val ours = ownColours(look.dark)
            val worn = roles.mapValues { it.value(scheme) } + own.mapValues { it.value(ours) }

            worn.filter { (name, colour) -> colour != look.figma[name] }
                .map { (name, colour) -> "$look, $name: ${colour.said()}, and in Figma ${look.figma[name]?.said()}" }
        }

        assertEquals(emptyList<String>(), wrong)
    }

    @Test
    fun `every style of type is as Figma has it`() {
        val drawn = rows.getValue("type").associate { it[1] to it.drop(2).joinToString(" ") }

        val wrong = type.mapNotNull { (name, style) ->
            val worn = "%d %.0f %.0f %.2f".format(
                Locale.ROOT,
                style.fontWeight?.weight,
                style.fontSize.value,
                style.lineHeight.value,
                style.letterSpacing.value,
            )

            if (worn == drawn[name]) null else "$name: $worn, and in Figma ${drawn[name]}"
        }

        assertEquals(emptyList<String>(), wrong)
    }

    @Test
    fun `every part has the corners that Figma draws`() {
        val drawn = rows.getValue("corners").associate { row -> row[1] to row.drop(2).map { it.toInt().dp } }

        val worn = mapOf(
            "Row" to listOf(WindmillShapes.large, WindmillShapes.small),
            "Menu" to listOf(WindmillShapes.medium, WindmillShapes.small),
            "Menu item" to listOf(WindmillShapes.small),
            "Field" to listOf(WindmillShapes.medium),
            "Dialog" to listOf(WindmillShapes.large),
            "Snackbar" to listOf(WindmillShapes.medium),
        )

        assertEquals(drawn.mapValues { (_, corners) -> corners.map(::RoundedCornerShape) }, worn)
    }

    // The kinds and the map are roadmap's, the ink and the paragraphs are journal's, and the keyboard is the phone's.
    @Test
    fun `nothing that Figma names is left without a holder`() {
        val elsewhere = Regex("(kind|kind-locked|map|system)/.*|Ink|Ink Bengali|Body Large Paragraphs")
        val named = rows.getValue("colour").map { it[2] } + rows.getValue("type").map { it[1] }

        val left = named.distinct().filterNot(elsewhere::matches) - roles.keys - own.keys - type.keys

        assertEquals(emptyList<String>(), left)
    }

    // Rule 13 of docs/design/android/screens.md says what may stand on what, and here is each of its pairs, measured.
    @Test
    fun `whatever may stand on a colour can be read there`() {
        val raised = listOf("surface-container-low", "surface-container", "surface-container-high")
        val plain = raised + "surface"
        val deeper = listOf("secondary-container", "surface-container-lowest")
        val lit = plain.map { "primary-container on $it" }

        val unread = looks.flatMap { look ->
            val words = mapOf(
                "on-surface" to plain + deeper + lit,
                "on-surface-variant" to plain + deeper + lit,
                "windmill/record" to plain + deeper + lit,
                "primary" to if (look.palette == Palette.Roadmap) plain + "primary-container on surface" else plain,
                "error" to plain + "secondary-container",
                "windmill/alarm" to raised,
                "on-primary" to listOf("primary"),
                "on-error" to listOf("error"),
                "inverse-on-surface" to listOf("inverse-surface"),
                "inverse-primary" to listOf("inverse-surface"),
            )
            val signs = mapOf(
                "windmill/done" to if (look.palette == Palette.Gym) raised else plain,
                "outline" to if (look.palette == Palette.Journal && look.dark) plain else plain + deeper,
            )

            look.under(4.5f, words) + look.under(3f, signs)
        }

        assertEquals(emptyList<String>(), unread)
    }

    // The pale disc of a locked step is hard to see and may be so, since its ring says what it is.
    @Test
    fun `the lines of the map and the ring of every locked kind stand out from the page`() {
        val kinds = listOf("build", "learn", "milestone", "sky", "brick", "plum")
        val signs = kinds.map { "kind-locked/$it-ring" } + "map/connector" + "map/connector-lit"

        val unseen = looks.filter { it.palette == Palette.Roadmap }.flatMap { look ->
            look.under(3f, signs.associateWith { listOf("surface") })
        }

        assertEquals(emptyList<String>(), unseen)
    }

    @Test
    fun `a tint is measured over what lies beneath it`() {
        val figma = mapOf("ink" to Color.Black, "veil" to Color(0x80000000), "paper" to Color.White)

        val said = Look(Palette.Shell, dark = false, figma).under(10f, mapOf("ink" to listOf("veil on paper", "paper")))

        assertEquals(listOf("Shell by day, ink on veil on paper: 5.24 under 10.0"), said)
    }

    private fun Look.under(least: Float, pairs: Map<String, List<String>>) = pairs.flatMap { (sign, grounds) ->
        grounds.mapNotNull { ground ->
            val layers = ground.split(" on ").map(figma::getValue)
            val beneath = layers.reduceRight { upper, lower -> upper.compositeOver(lower) }
            val (darker, lighter) = listOf(figma.getValue(sign), beneath).map { it.luminance() }.sorted()
            val contrast = (lighter + 0.05f) / (darker + 0.05f)

            if (contrast >= least) null else "$this, $sign on $ground: %.2f under $least".format(Locale.ROOT, contrast)
        }
    }

    private fun colour(said: String) = Color(java.lang.Long.decode(said))

    private fun Color.said() = "0x%08X".format(toArgb())
}
