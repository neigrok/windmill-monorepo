package works.windmill.app

import android.app.Application
import android.icu.text.PluralRules
import java.io.File
import java.net.JarURLConnection
import javax.xml.parsers.DocumentBuilderFactory
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.annotation.Config
import org.w3c.dom.Element

// The app keeps one sentence for each name, whoever brought it: our modules, or a library that is built into the app.
@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class)
class OwnWordsTest {
    // What a module says, and what the app says by the same name.
    private data class Said(val name: String, val own: String, val inApp: String)

    // A file of ours as Android reads it: each sentence by its name, and one that counts by its forms.
    private class Words(file: File) {
        private val sentences = DocumentBuilderFactory.newInstance().newDocumentBuilder().parse(file).documentElement
        private val mark = Regex("""\\(u[0-9a-fA-F]{4}|.)""")

        val strings = elements(sentences, "string").associate { it.getAttribute("name") to read(it) }
        val plurals = elements(sentences, "plurals").associate { counted ->
            counted.getAttribute("name") to elements(counted, "item").associate { it.getAttribute("quantity") to read(it) }
        }

        private fun elements(within: Element, kind: String): List<Element> {
            val found = within.getElementsByTagName(kind)
            return List(found.length) { found.item(it) as Element }
        }

        private fun read(element: Element): String = mark.replace(element.textContent) { found ->
            val marked = found.groupValues[1]
            when {
                marked.length > 1 -> marked.drop(1).toInt(16).toChar().toString()
                marked == "n" -> "\n"
                else -> marked
            }
        }
    }

    private val app = RuntimeEnvironment.getApplication()

    private fun inApp(name: String, count: Int? = null): String {
        val id = app.resources.getIdentifier(name, if (count == null) "string" else "plurals", app.packageName)

        return if (count == null) app.resources.getString(id) else app.resources.getQuantityString(id, count)
    }

    @Test
    fun `each sentence says in the app what its module says, in every language and window`() {
        val files = File("..").listFiles().orEmpty()
            .flatMap { module -> module.resolve("src/main/res").listFiles().orEmpty().map { it.resolve("strings.xml") } }
            .filter { it.exists() }
        check(files.isNotEmpty()) { "no module's words lie beside the app" }

        val otherwise = files.sorted().flatMap { file ->
            val folder = file.parentFile.name
            RuntimeEnvironment.setQualifiers(folder.removePrefix("values").removePrefix("-").ifEmpty { "en" })
            val words = Words(file)
            val strings = words.strings.map { (name, own) -> Said(name, own, inApp(name)) }

            val rules = PluralRules.forLocale(app.resources.configuration.locales[0])
            val plurals = words.plurals.flatMap { (name, forms) ->
                forms.mapNotNull { (form, own) ->
                    // A form that no whole number takes is never read.
                    val count = rules.getSamples(form)?.firstOrNull() ?: return@mapNotNull null
                    Said("$name, $form", own, inApp(name, count.toInt()))
                }
            }

            val module = file.relativeTo(File("..")).path.substringBefore('/')
            (strings + plurals)
                .filter { it.own != it.inApp }
                .map { "$module, $folder: ${it.name} says \"${it.inApp}\" and not \"${it.own}\"" }
        }

        assertEquals("", otherwise.joinToString("\n"))
    }

    // Where a library has the name as well the app reads its sentence for ours, or the library reads ours.
    @Test
    fun `no sentence of ours has the name of another`() {
        val names = checkNotNull(javaClass.classLoader?.getResource("works/windmill/gym/R\$string.class")).openConnection() as JarURLConnection
        val classes = names.jarFile.entries().toList().map { it.name.removeSuffix(".class").replace('/', '.') }

        val owners = classes.filter { it.endsWith(".R\$string") || it.endsWith(".R\$plurals") }
            .flatMap { owner -> Class.forName(owner).fields.map { it.name to owner } }
            .groupBy({ (name, _) -> name }, { (_, owner) -> owner })
        val shared = owners.flatMap { (name, all) ->
            all.groupBy { it.substringAfter('$') }.values
                .filter { same -> same.size > 1 && same.any { it.startsWith("works.windmill.") } }
                .map { same ->
                    val said = inApp(name, count = 2.takeIf { same.first().endsWith("plurals") })
                    "$name is a name in ${same.joinToString(" and ") { it.substringBefore(".R$") }}, and says \"$said\" for both"
                }
        }

        assertEquals("", shared.joinToString("\n"))
    }
}
