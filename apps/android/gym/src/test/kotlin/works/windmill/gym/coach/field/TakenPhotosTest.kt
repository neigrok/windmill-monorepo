package works.windmill.gym.coach.field

import android.app.Application
import android.content.Intent
import android.content.pm.PackageManager
import android.provider.MediaStore
import androidx.core.content.IntentCompat
import android.net.Uri
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment

// Android attaches it once, as the app starts, and it then holds the folder that app has. Here each test has one of its own.
internal fun attachTakenPhotos(app: Application) {
    val info = app.packageManager.resolveContentProvider("${app.packageName}.taken-photos", PackageManager.GET_META_DATA)
    TakenPhotoProvider().attachInfo(app, checkNotNull(info))
}

@RunWith(RobolectricTestRunner::class)
class TakenPhotosTest {
    private val app: Application = RuntimeEnvironment.getApplication()
    private val photos = TakenPhotos(app)

    @Before
    fun `the provider knows the folder of this test`() = attachTakenPhotos(app)

    private fun written(name: String) {
        checkNotNull(app.contentResolver.openOutputStream(photos.address(name))).use { it.write("Big words".toByteArray()) }
    }

    @Test
    fun `the camera may write one photo and read nothing, and no other app is let in`() {
        val address = photos.address("big.jpg")

        val intent = TakeOnePhoto().createIntent(app, address)

        assertEquals(MediaStore.ACTION_IMAGE_CAPTURE, intent.action)
        assertEquals(address, IntentCompat.getParcelableExtra(intent, MediaStore.EXTRA_OUTPUT, Uri::class.java))
        assertEquals(address, intent.clipData?.getItemAt(0)?.uri)
        assertEquals(Intent.FLAG_GRANT_WRITE_URI_PERMISSION, intent.flags)

        val provider = checkNotNull(app.packageManager.resolveContentProvider(checkNotNull(address.authority), PackageManager.GET_META_DATA))
        assertEquals(false, provider.exported)
    }

    @Test
    fun `a photo goes once it is read, even where it is none, and what an ended app left goes at the next start`() {
        written("big.jpg")
        written("small.jpg")
        assertEquals(true, photos.file("big.jpg").exists())

        assertEquals(null, runBlocking { preparedPhoto(photos.file("big.jpg")) })
        assertEquals(listOf(false, true), listOf("big.jpg", "small.jpg").map { photos.file(it).exists() })

        photos.clear()
        assertEquals(false, photos.file("small.jpg").exists())
    }
}
