package works.windmill.pictures

import com.dropbox.differ.Image
import com.dropbox.differ.ImageComparator
import com.dropbox.differ.ImageComparator.ComparisonResult
import com.dropbox.differ.Mask
import kotlin.math.abs

// Finds the pixels of two pictures that are more than so many steps of a colour apart in any one channel. A distance over
// all channels cannot tell a grey that is two steps off in each of them from a colour that is three steps off in one.
internal class WithinSteps(private val steps: Int) : ImageComparator {
    override fun compare(left: Image, right: Image, mask: Mask?): ComparisonResult {
        val width = maxOf(left.width, right.width)
        val height = maxOf(left.height, right.height)

        if (left.width != right.width || left.height != right.height) {
            return ComparisonResult(pixelDifferences = width * height, pixelCount = width * height, width, height)
        }

        val differences = (0 until height).sumOf { y ->
            (0 until width).count { x ->
                val before = left.getPixel(x, y)
                val now = right.getPixel(x, y)
                val colours = maxOf(abs(before.r - now.r), abs(before.g - now.g), abs(before.b - now.b))

                maxOf(colours, abs(before.a - now.a)) * 255 > steps + 0.5f
            }
        }

        return ComparisonResult(differences, pixelCount = width * height, width, height)
    }
}
