package works.windmill.gym.coach.field

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.ColorSpace
import android.graphics.ImageDecoder
import java.io.ByteArrayOutputStream
import java.io.IOException
import java.util.UUID
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import works.windmill.gym.coach.AskedPicture

// The iPhone's bounds, of the picture that stays here and of the copy that a model reads.
private const val LONGEST_KEPT = 4096
private const val LONGEST_READ = 1568
private const val MOST_KEPT = 5 * 1024 * 1024
private const val MOST_READ = 1024 * 1024
private const val SMALLER = 0.8f
private const val PNG = "image/png"

// A photo upright and drawn anew, so whatever the file said beside it, the place it was taken at above all, stays behind.
// None of what is no picture.
internal suspend fun preparedPhoto(source: ImageDecoder.Source): AskedPicture.Chosen? = withContext(Dispatchers.Default) {
    try {
        var type = ""
        val whole = ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
            type = info.mimeType
            val scale = LONGEST_KEPT.toFloat() / maxOf(info.size.width, info.size.height)
            if (scale < 1) decoder.setTargetSize(side(info.size.width, scale), side(info.size.height, scale))
            decoder.setTargetColorSpace(ColorSpace.get(ColorSpace.Named.SRGB))
            decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
        }

        val isPng = type == PNG
        val format = if (isPng) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG
        val original = whole.within(MOST_KEPT, format, listOf(88))
        val scale = minOf(1f, LONGEST_READ.toFloat() / maxOf(whole.width, whole.height))
        val model = whole.scaled(scale).onWhite().within(MOST_READ, Bitmap.CompressFormat.JPEG, listOf(85, 70, 55, 40))

        AskedPicture.Chosen(UUID.randomUUID().toString(), if (isPng) PNG else "image/jpeg", original, model)
    } catch (_: IOException) {
        null
    } catch (_: SecurityException) {
        // The app it came from has taken it back.
        null
    }
}

private fun side(length: Int, scale: Float) = maxOf(1, (length * scale).toInt())

// The best of the qualities that fits, and a smaller picture where none does.
private fun Bitmap.within(most: Int, format: Bitmap.CompressFormat, qualities: List<Int>): ByteArray {
    var picture = this

    while (true) {
        for (quality in qualities) {
            val written = ByteArrayOutputStream().also { picture.compress(format, quality, it) }
            if (written.size() <= most) return written.toByteArray()
        }
        picture = picture.scaled(SMALLER)
    }
}

// Halved for as long as it can be, for a small copy made at one stroke leaves out letters of a screenshot.
private fun Bitmap.scaled(scale: Float): Bitmap {
    val width = side(width, scale)
    val height = side(height, scale)
    var picture = this

    while (picture.width / 2 >= width && picture.height / 2 >= height && picture.width > 1 && picture.height > 1) {
        picture = Bitmap.createScaledBitmap(picture, picture.width / 2, picture.height / 2, true)
    }
    return Bitmap.createScaledBitmap(picture, width, height, true)
}

// A JPEG has nothing to see through.
private fun Bitmap.onWhite(): Bitmap {
    if (!hasAlpha()) return this

    return Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888).also { white ->
        Canvas(white).apply {
            drawColor(Color.WHITE)
            drawBitmap(this@onWhite, 0f, 0f, null)
        }
    }
}
