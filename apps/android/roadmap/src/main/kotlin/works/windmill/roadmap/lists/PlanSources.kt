package works.windmill.roadmap.lists

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.compose.ui.platform.Clipboard
import java.io.IOException
import java.io.InputStream
import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

// A longer file is not a plan, and would only fill the memory.
private const val LARGEST_FILE = 2_000_000

sealed interface ReadFile {
    class Text(val text: String, val name: String?) : ReadFile

    class Failed(val fault: FileFault) : ReadFile
}

// The text of a file that a person has chosen. Another app hands it over, and may fail in ways of its own.
suspend fun readFile(context: Context, file: Uri): ReadFile = withContext(Dispatchers.IO) {
    var name: String? = null

    try {
        name = context.contentResolver.query(file, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        }

        val bytes = context.contentResolver.openInputStream(file)?.use(::readUpToLargest)
            ?: return@withContext ReadFile.Failed(FileFault(FileFault.Kind.NotOpened, name))
        if (bytes.size > LARGEST_FILE) return@withContext ReadFile.Failed(FileFault(FileFault.Kind.TooLarge, name))

        val text = Charsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(bytes)).toString().removePrefix("\uFEFF")
        ReadFile.Text(text, name)
    } catch (_: CharacterCodingException) {
        ReadFile.Failed(FileFault(FileFault.Kind.NotRead, name))
    } catch (_: IOException) {
        ReadFile.Failed(FileFault(FileFault.Kind.NotOpened, name))
    } catch (_: RuntimeException) {
        ReadFile.Failed(FileFault(FileFault.Kind.NotOpened, name))
    }
}

// One byte past the largest tells that there is more.
private fun readUpToLargest(input: InputStream): ByteArray {
    val bytes = ByteArray(LARGEST_FILE + 1)
    var filled = 0

    while (filled < bytes.size) {
        val read = input.read(bytes, filled, bytes.size - filled)
        if (read < 0) break
        filled += read
    }
    return bytes.copyOf(filled)
}

// What was copied last, in any app, as words. None where it is no text.
suspend fun copiedText(context: Context, clipboard: Clipboard): String? {
    val copied = clipboard.getClipEntry()?.clipData ?: return null
    if (copied.itemCount == 0) return null

    // A picture that was copied would be read as its address.
    val item = copied.getItemAt(0)
    if (item.text == null && item.htmlText == null) return null
    return withContext(Dispatchers.IO) { item.coerceToText(context) }?.toString()?.ifBlank { null }
}
