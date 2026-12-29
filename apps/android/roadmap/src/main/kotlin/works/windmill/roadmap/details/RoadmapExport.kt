package works.windmill.roadmap.details

import android.content.ActivityNotFoundException
import android.content.Context
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.CreateDocument
import androidx.compose.runtime.Composable
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.platform.LocalContext
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.Refusal
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.roadmapTitle

private const val MARKDOWN = "text/markdown"

// Asks the phone where a file of the roadmap is to go, and writes it there. Android may end the app while the person looks
// for a place, so the file is made once they have found it.
@Composable
internal fun roadmapExport(roadmap: OpenRoadmap, work: RoadmapWork, onPlaced: () -> Unit): () -> Unit {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val shownName = roadmapTitle(roadmap.title)

    val places = rememberLauncherForActivityResult(CreateDocument(MARKDOWN)) { place ->
        if (place != null) {
            work.export(roadmap, shownName) { text -> writeFile(context, place, text) }
            onPlaced()
        }
    }

    return {
        scope.launch {
            try {
                val file = roadmap.exported(shownName)
                if (file == null) work.refuse(Refusal.NotExported) else places.launch(file.name)
            } catch (_: ActivityNotFoundException) {
                work.refuse(Refusal.NotExported)
            }
        }
    }
}

// Another app takes the file, and may fail in ways of its own. A longer one that stood there is written over whole.
private suspend fun writeFile(context: Context, place: Uri, text: String): Boolean = withContext(Dispatchers.IO) {
    try {
        val file = context.contentResolver.openOutputStream(place, "wt") ?: return@withContext false
        file.use { it.write(text.toByteArray()) }
        true
    } catch (_: IOException) {
        false
    } catch (_: RuntimeException) {
        false
    }
}
