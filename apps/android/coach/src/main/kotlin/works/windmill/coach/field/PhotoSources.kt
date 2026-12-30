package works.windmill.coach.field

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.ImageDecoder
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts.OpenDocument
import androidx.activity.result.contract.ActivityResultContracts.PickVisualMedia
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import works.windmill.coach.FieldKey
import works.windmill.coach.R
import works.windmill.design.R as Design

enum class PhotoSource(@param:StringRes internal val words: Int, @param:DrawableRes internal val symbol: Int) {
    Library(R.string.photo_library, Design.drawable.photo_library),
    Camera(R.string.take_photo, Design.drawable.photo_camera),
    File(R.string.choose_file, Design.drawable.folder_open),
}

// The ways to a photo that this phone has, and the one that asks for it.
class PhotoSources(val all: List<PhotoSource>, val open: (PhotoSource, FieldKey) -> Unit)

// The phone's own picker, camera and files, none of which needs a right. It stands with the room and not with the field:
// Android may end the app under one of them, and what comes back then still goes to the field that asked for it.
@Composable
fun rememberPhotoSources(toQuestion: (FieldKey, act: TypedQuestion.() -> Unit) -> Unit): PhotoSources {
    val context = LocalContext.current
    val photos = remember(context) { TakenPhotos(context) }
    var of by rememberSaveable { mutableStateOf<String?>(null) }
    var part by rememberSaveable { mutableStateOf<String?>(null) }
    var taken by rememberSaveable { mutableStateOf<String?>(null) }

    val library = rememberLauncherForActivityResult(PickVisualMedia()) { chosen ->
        chosen?.let { toQuestion(FieldKey(of, part)) { choose { preparedPhoto(ImageDecoder.createSource(context.contentResolver, it)) } } }
    }
    val files = rememberLauncherForActivityResult(OpenDocument()) { chosen ->
        chosen?.let { toQuestion(FieldKey(of, part)) { choose { preparedPhoto(ImageDecoder.createSource(context.contentResolver, it)) } } }
    }
    val camera = rememberLauncherForActivityResult(TakeOnePhoto()) { isTaken ->
        val photo = taken?.let(photos::file)
        taken = null

        if (isTaken && photo != null) toQuestion(FieldKey(of, part)) { choose { preparedPhoto(photo) } } else photo?.delete()
    }

    return PhotoSources(PhotoSource.entries.filter { it != PhotoSource.Camera || context.hasCamera }) { source, asking ->
        of = asking.of
        part = asking.part
        try {
            when (source) {
                PhotoSource.Library -> library.launch(PickVisualMediaRequest(PickVisualMedia.ImageOnly))
                PhotoSource.Camera -> {
                    val name = photos.newName()
                    taken = name
                    camera.launch(photos.address(name))
                }
                PhotoSource.File -> files.launch(arrayOf("image/*"))
            }
        } catch (_: ActivityNotFoundException) {
            taken = null
            toQuestion(asking) { noAppFor() }
        }
    }
}

private val Context.hasCamera: Boolean
    get() = packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)
