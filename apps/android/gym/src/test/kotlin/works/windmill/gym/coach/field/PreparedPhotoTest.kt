package works.windmill.gym.coach.field

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ImageDecoder
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.GraphicsMode
import works.windmill.gym.coach.AskedPicture

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class PreparedPhotoTest {
    // Red on its left half and blue on its right.
    private fun drawn(width: Int, height: Int): Bitmap = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888).also {
        val canvas = Canvas(it)
        canvas.drawColor(Color.RED)
        canvas.clipRect(width / 2, 0, width, height)
        canvas.drawColor(Color.BLUE)
    }

    private fun Bitmap.written(format: Bitmap.CompressFormat): ByteArray =
        ByteArrayOutputStream().also { compress(format, 100, it) }.toByteArray()

    private fun prepared(bytes: ByteArray): AskedPicture.Chosen? =
        runBlocking { preparedPhoto(ImageDecoder.createSource(ByteBuffer.wrap(bytes))) }

    private fun ByteArray.size(): Pair<Int, Int> = BitmapFactory.decodeByteArray(this, 0, size).run { width to height }

    private fun ByteArray.holds(words: String) = String(this, Charsets.ISO_8859_1).contains(words)

    // A camera's own notes: that the phone was held upright, where it was, and by whom it was made.
    private fun cameraNotes(): ByteArray {
        val notes = ByteBuffer.allocate(120).order(ByteOrder.BIG_ENDIAN)
        fun entry(tag: Int, type: Int, count: Int, value: Int) {
            notes.putShort(tag.toShort()).putShort(type.toShort()).putInt(count).putInt(value)
        }

        notes.put("MM".toByteArray()).putShort(42).putInt(8)
        notes.putShort(3)
        entry(tag = 0x010F, type = 2, count = 10, value = 80)
        entry(tag = 0x0112, type = 3, count = 1, value = 6 shl 16)
        entry(tag = 0x8825, type = 4, count = 1, value = 50)
        notes.putInt(0)

        notes.position(50)
        notes.putShort(1)
        entry(tag = 0x0001, type = 2, count = 2, value = 'N'.code shl 24)
        notes.putInt(0)
        notes.position(80)
        notes.put("Big place\u0000".toByteArray())

        return "Exif\u0000\u0000".toByteArray() + notes.array()
    }

    private fun withNotes(photo: ByteArray): ByteArray {
        val notes = cameraNotes()
        val length = notes.size + 2
        val head = byteArrayOf(0xFF.toByte(), 0xE1.toByte(), (length shr 8).toByte(), length.toByte())

        return photo.copyOfRange(0, 2) + head + notes + photo.copyOfRange(2, photo.size)
    }

    @Test
    fun `a camera's photo goes upright, and says neither where it was taken nor with what`() {
        val taken = withNotes(drawn(80, 40).written(Bitmap.CompressFormat.JPEG))
        assertEquals(listOf(true, true), listOf("Exif", "Big place").map { taken.holds(it) })

        val photo = checkNotNull(prepared(taken))

        for (copy in listOf(photo.original, photo.model)) {
            assertEquals(40 to 80, copy.size())
            assertEquals(listOf(false, false), listOf("Exif", "Big place").map { copy.holds(it) })

            val seen = BitmapFactory.decodeByteArray(copy, 0, copy.size)
            val isRedAbove = Color.red(seen.getPixel(20, 10)) > 200 && Color.blue(seen.getPixel(20, 70)) > 200
            assertEquals(true, isRedAbove)
        }
    }

    @Test
    fun `a screenshot stays what it is, and a model reads a smaller copy on white`() {
        val screenshot = Bitmap.createBitmap(2000, 1000, Bitmap.Config.ARGB_8888)

        val photo = checkNotNull(prepared(screenshot.written(Bitmap.CompressFormat.PNG)))

        assertEquals("image/png", photo.mediaType)
        assertEquals(2000 to 1000, photo.original.size())
        assertEquals(1568 to 784, photo.model.size())
        assertEquals(Color.WHITE, BitmapFactory.decodeByteArray(photo.model, 0, photo.model.size).getPixel(700, 300))
    }

    @Test
    fun `one that is too large is made smaller, and what is no picture is none`() {
        val wide = checkNotNull(prepared(drawn(5000, 100).written(Bitmap.CompressFormat.JPEG)))

        assertEquals("image/jpeg", wide.mediaType)
        assertEquals(4096 to 81, wide.original.size())
        assertEquals(null, prepared("Big words".toByteArray()))
    }
}
