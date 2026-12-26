package works.windmill.gallery

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import com.github.takahirom.roborazzi.captureRoboImage
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [37], qualifiers = "w412dp-h915dp-xxhdpi")
class TryPicturesTest {
    @Test
    fun sheet() = captureRoboImage("pictures/sheet.png") { TrySheet(16.dp, Color(0xFF3F6B5C)) }

    @Test
    fun `sheet with a corner of 12`() = captureRoboImage("pictures/sheet-corner.png") { TrySheet(12.dp, Color(0xFF3F6B5C)) }

    @Test
    fun `sheet one step of a colour on`() = captureRoboImage("pictures/sheet-colour.png") { TrySheet(16.dp, Color(0xFF406B5C)) }

    @Test
    @Config(sdk = [37], qualifiers = "w412dp-h915dp-xhdpi", fontScale = 2f)
    fun `sheet at large text`() = captureRoboImage("pictures/sheet-large.png") { TrySheet(16.dp, Color(0xFF3F6B5C)) }
}
