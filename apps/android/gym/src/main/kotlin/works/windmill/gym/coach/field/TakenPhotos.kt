package works.windmill.gym.coach.field

import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.graphics.ImageDecoder
import android.net.Uri
import androidx.activity.result.contract.ActivityResultContracts.TakePicture
import androidx.core.content.FileProvider
import java.io.File
import java.util.UUID
import works.windmill.gym.coach.AskedPicture

// The address that the phone's camera writes a photo to. It is one file for one photo, in a folder of its own.
class TakenPhotoProvider : FileProvider()

// The photos the camera wrote for Coach, each of which is read once and goes.
class TakenPhotos(private val context: Context) {
    private val folder = File(context.cacheDir, "taken-photos")

    internal fun newName(): String = "${UUID.randomUUID()}.jpg"

    internal fun file(name: String) = File(folder, name)

    internal fun address(name: String): Uri {
        folder.mkdirs()

        return FileProvider.getUriForFile(context, "${context.packageName}.taken-photos", file(name))
    }

    // What an app that was ended under the camera left behind.
    fun clear() {
        folder.listFiles()?.forEach(File::delete)
    }
}

// The camera may write to the address it is given, and read nothing there.
internal class TakeOnePhoto : TakePicture() {
    override fun createIntent(context: Context, input: Uri): Intent = super.createIntent(context, input).apply {
        clipData = ClipData.newRawUri("", input)
        addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
    }
}

// Read once, and gone whether it could be read or not.
internal suspend fun preparedPhoto(taken: File): AskedPicture.Chosen? = try {
    preparedPhoto(ImageDecoder.createSource(taken))
} finally {
    taken.delete()
}
