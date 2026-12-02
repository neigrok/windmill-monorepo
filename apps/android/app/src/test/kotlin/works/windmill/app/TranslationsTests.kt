package works.windmill.app

import android.icu.text.PluralRules
import java.io.File
import java.util.Locale
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.w3c.dom.Element
import works.windmill.platform.i18n.AppLanguage

// Every shipped language says each module's whole English: the same names, the same placeholders, and every plural
// form its language uses. A new string ships in all eight languages or the build fails.
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [35], application = android.app.Application::class)
class TranslationsTests {
    private val android = File(checkNotNull(System.getProperty("windmill.android")))
    private val modules = listOf("app", "platform", "gym")
    private val translated = AppLanguage.shipped.drop(1)

    // One module's strings in one language, by name; `fixed` names what the English marks translatable="false".
    private class Catalog(val strings: Map<String, String>, val plurals: Map<String, Map<String, String>>, val fixed: Set<String> = emptySet()) {
        val names: Set<String> get() = strings.keys + plurals.keys

        companion object {
            // The resources a folder's files hold, each file's text in hand.
            fun read(xml: List<String>): Catalog {
                val resources = xml.flatMap(::parsed)
                return Catalog(
                    resources.filter { it.tagName == "string" && !it.fixed }.associate { it.getAttribute("name") to it.textContent },
                    resources.filter { it.tagName == "plurals" }.associate { plurals ->
                        plurals.getAttribute("name") to plurals.children("item").associate { it.getAttribute("quantity") to it.textContent }
                    },
                    resources.filter { it.fixed }.map { it.getAttribute("name") }.toSet(),
                )
            }

            private val Element.fixed: Boolean get() = getAttribute("translatable") == "false"

            private fun Element.children(tag: String): List<Element> =
                (0 until childNodes.length).map(childNodes::item).filterIsInstance<Element>().filter { it.tagName == tag }

            private fun parsed(xml: String): List<Element> {
                val resources = DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(xml.byteInputStream()).documentElement
                return resources.children("string") + resources.children("plurals")
            }
        }
    }

    private val specifier = Regex("""%(?:\d+\$)?[-#+ 0,(]*\d*(?:\.\d+)?[a-zA-Z]""")

    private fun specifiers(text: String): Set<String> = specifier.findAll(text.replace("%%", "")).map { it.value }.toSet()

    // A message that takes arguments is formatted, and there a `%` that opens no placeholder and is no `%%` throws.
    private fun strayPercent(text: String, formatted: Boolean): Boolean = formatted && '%' in specifier.replace(text.replace("%%", ""), "")

    // Translations write typographic quotes; an ASCII one, escaped or not, is a slip.
    private fun asciiQuote(text: String): Boolean = Regex("""['"]""").containsMatchIn(text)

    // What a translation gets wrong against its English, one line per fault, by resource name.
    private fun faults(english: Catalog, translation: Catalog, language: Locale): List<String> {
        val rules = PluralRules.forLocale(language)
        val categories = rules.keywords.toSortedSet()
        // A form that can only ever mean exactly one may say so in words, as English "a set" does, dropping the count alone.
        val oneIsOne = rules.getAllKeywordValues("one")?.toSet() == setOf(1.0)
        val missing = (english.names - translation.names).map { "$it: missing" }
        val extra = (translation.names - english.names).map { "$it: ${if (it in english.fixed) "not for translation" else "not in English"}" }
        val kind = (translation.strings.keys.filter { it in english.plurals } + translation.plurals.keys.filter { it in english.strings })
            .map { "$it: ${if (it in english.plurals) "a string where English has plurals" else "plurals where English has a string"}" }
        val strings = translation.strings.filterKeys { it in english.strings }.flatMap { (name, text) ->
            val said = specifiers(english.strings.getValue(name))
            listOfNotNull(
                "$name: placeholders ${specifiers(text)} for $said".takeIf { specifiers(text) != said },
                "$name: a % that opens no placeholder".takeIf { strayPercent(text, said.isNotEmpty()) },
                "$name: an ASCII quote".takeIf { asciiQuote(text) },
            )
        }
        val plurals = translation.plurals.filterKeys { it in english.plurals }.flatMap { (name, items) ->
            val forms = english.plurals.getValue(name)
            val said = specifiers(forms.getValue("other"))
            // The count is what English's own one-form drops, or the only placeholder there is.
            val count = (said - specifiers(forms["one"] ?: forms.getValue("other"))).ifEmpty { said.takeIf { it.size == 1 }.orEmpty() }
            val wrongForms = listOfNotNull("$name: forms ${items.keys.toSortedSet()} for ${language.language}'s $categories".takeIf { items.keys.toSortedSet() != categories })
            wrongForms + items.flatMap { (quantity, text) ->
                val dropsTheCount = quantity == "one" && oneIsOne && specifiers(text).all { it in said } && (said - specifiers(text)).all { it in count }
                listOfNotNull(
                    "$name/$quantity: placeholders ${specifiers(text)} for $said".takeIf { specifiers(text) != said && !dropsTheCount },
                    "$name/$quantity: a % that opens no placeholder".takeIf { strayPercent(text, said.isNotEmpty()) },
                    "$name/$quantity: an ASCII quote".takeIf { asciiQuote(text) },
                )
            }
        }
        return missing + extra + kind + strings + plurals
    }

    // Resource folders name Indonesian by Android's legacy code.
    private fun folder(language: Locale): String = "values-" + if (language.language == "id" || language.language == "in") "in" else language.language

    private fun catalog(folder: File): Catalog? =
        folder.listFiles { file -> file.extension == "xml" }?.takeIf { it.isNotEmpty() }?.sorted()?.map { it.readText() }?.let(Catalog::read)

    private fun englishOf(module: String): Catalog? =
        catalog(File(android, "$module/src/main/res/values"))?.takeIf { it.names.isNotEmpty() }

    @Test fun everyShippedLanguageSaysEachModulesWholeEnglish() {
        val found = modules.flatMap { module ->
            val english = englishOf(module) ?: return@flatMap emptyList()
            translated.flatMap { language ->
                val at = "$module/${folder(language)}"
                catalog(File(android, "$module/src/main/res/${folder(language)}"))?.let { faults(english, it, language).map { "$at $it" } }
                    ?: listOf("$at: no translation")
            }
        }
        assertEquals(emptyList<String>(), found)
    }

    // The locale config, AppLanguage and the translation folders name the same languages; the build reads its filters off
    // the locale config.
    @Test fun theShippedLanguagesAreTheLocaleConfigsAndNoFolderSpeaksAnother() {
        val configured = Regex("""android:name="([^"]+)"""").findAll(File(android, "app/src/main/res/xml/locales_config.xml").readText())
            .map { it.groupValues[1] }.toList()
        assertEquals(configured, AppLanguage.shipped.map { it.toLanguageTag() })
        val speaking = modules.flatMap { module ->
            File(android, "$module/src/main/res").listFiles { file -> file.name.startsWith("values-") }.orEmpty()
                .filter { catalog(it)?.names?.isNotEmpty() == true }.map { it.name }
        }.toSet()
        assertEquals(emptySet<String>(), speaking - translated.map(::folder).toSet())
    }

    @Test fun theCheckFindsWhatATranslationGetsWrong() {
        val english = Catalog.read(listOf("""
            <resources>
                <string name="gym_x">%1${'$'}s of %2${'$'}s</string>
                <string name="gym_y">Done</string>
                <string name="gym_fixed" translatable="false">%1${'$'}s · %2${'$'}s</string>
                <plurals name="gym_sets">
                    <item quantity="one">A set</item>
                    <item quantity="other">%1${'$'}s sets</item>
                </plurals>
            </resources>
        """.trimIndent()))
        val russian = Locale.forLanguageTag("ru")
        val right = Catalog.read(listOf("""
            <resources>
                <string name="gym_x">%2${'$'}s: %1${'$'}s</string>
                <string name="gym_y">Готово</string>
                <plurals name="gym_sets">
                    <item quantity="one">%1${'$'}s подход</item>
                    <item quantity="few">%1${'$'}s подхода</item>
                    <item quantity="many">%1${'$'}s подходов</item>
                    <item quantity="other">%1${'$'}s подхода</item>
                </plurals>
            </resources>
        """.trimIndent()))
        val wrong = Catalog.read(listOf("""
            <resources>
                <string name="gym_x">%1${'$'}d из %2${'$'}s</string>
                <plurals name="gym_y">
                    <item quantity="other">Готово</item>
                </plurals>
                <string name="gym_fixed">%1${'$'}s · %2${'$'}s</string>
                <string name="gym_z">Лишняя</string>
                <plurals name="gym_sets">
                    <item quantity="one">Один подход</item>
                    <item quantity="few">%1${'$'}s подхода</item>
                    <item quantity="other">%1${'$'}s подхода's</item>
                </plurals>
            </resources>
        """.trimIndent()))
        val german = Catalog.read(listOf("""
            <resources>
                <string name="gym_x">%1${'$'}s von %2${'$'}s</string>
                <string name="gym_y">Fertig</string>
                <plurals name="gym_sets">
                    <item quantity="one">Ein Satz</item>
                    <item quantity="other">%1${'$'}s Sätze</item>
                </plurals>
            </resources>
        """.trimIndent()))
        val indonesian = Catalog.read(listOf("""
            <resources>
                <string name="gym_x">%1${'$'}s dari %2${'$'}s</string>
                <string name="gym_y">Selesai</string>
                <plurals name="gym_sets">
                    <item quantity="one">%1${'$'}s set</item>
                    <item quantity="other">%1${'$'}s set</item>
                </plurals>
            </resources>
        """.trimIndent()))
        assertEquals(emptyList<String>(), faults(english, right, russian))
        assertEquals(emptyList<String>(), faults(english, german, Locale.GERMAN))
        assertEquals(listOf(
            "gym_fixed: not for translation",
            "gym_z: not in English",
            "gym_y: plurals where English has a string",
            "gym_x: placeholders [%1\$d, %2\$s] for [%1\$s, %2\$s]",
            "gym_sets: forms [few, one, other] for ru's [few, many, one, other]",
            "gym_sets/one: placeholders [] for [%1\$s]",
            "gym_sets/other: an ASCII quote",
        ), faults(english, wrong, russian))
        assertEquals(listOf("gym_sets: forms [one, other] for id's [other]"), faults(english, indonesian, Locale.forLanguageTag("id")))
    }

    // A formatted message's stray `%`, an escaped ASCII quote, and a one-form that drops more than the count.
    @Test fun theCheckFindsAFormatSlipAndAOneFormThatLosesItsOtherValue() {
        val english = Catalog.read(listOf("""
            <resources>
                <string name="gym_x">%1${'$'}s of %2${'$'}s</string>
                <string name="gym_y">Done</string>
                <plurals name="gym_done">
                    <item quantity="one">%1${'$'}s of %2${'$'}s set</item>
                    <item quantity="other">%1${'$'}s of %2${'$'}s sets</item>
                </plurals>
            </resources>
        """.trimIndent()))
        val slips = Catalog.read(listOf("""
            <resources>
                <string name="gym_x">%1${'$'}s von %2${'$'}s, zu 100%</string>
                <string name="gym_y">Fertig\'s</string>
                <plurals name="gym_done">
                    <item quantity="one">Ein Satz von %1${'$'}s</item>
                    <item quantity="other">%1${'$'}s von %2${'$'}s Sätzen</item>
                </plurals>
            </resources>
        """.trimIndent()))
        assertEquals(listOf(
            "gym_x: a % that opens no placeholder",
            "gym_y: an ASCII quote",
            "gym_done/one: placeholders [%1\$s] for [%1\$s, %2\$s]",
        ), faults(english, slips, Locale.GERMAN))
    }
}
