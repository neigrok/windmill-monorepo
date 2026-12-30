package works.windmill.gym.coach.field

import android.app.Application
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Color
import java.io.ByteArrayOutputStream

// Android attaches it once, as the app starts, and it then holds the folder that app has. Here each test has one of its own.
fun attachTakenPhotos(app: Application) {
    val info = app.packageManager.resolveContentProvider("${app.packageName}.taken-photos", PackageManager.GET_META_DATA)
    TakenPhotoProvider().attachInfo(app, checkNotNull(info))
}

// A plain picture, wider than it is high, with a lighter lower half.
fun pictureBytes(): ByteArray {
    val picture = Bitmap.createBitmap(400, 300, Bitmap.Config.ARGB_8888)
    for (y in 0 until 300) {
        for (x in 0 until 400) picture.setPixel(x, y, if (y < 150) Color.rgb(60, 90, 120) else Color.rgb(180, 200, 210))
    }

    return ByteArrayOutputStream().also { picture.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
}
