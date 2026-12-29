package works.windmill.app

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import androidx.compose.foundation.layout.BoxScope
import androidx.compose.material3.SnackbarHostState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.core.net.toUri
import works.windmill.design.over.SnackbarPlace
import works.windmill.shell.R
import works.windmill.shell.UpdateQuestion

// The newer app that a service asks for, over whatever page is there. It waits behind every other
// question, and once it stands no other takes its place under the finger.
@Composable
fun BoxScope.KeptUpdate(update: UpdateKeeper, isSignedIn: Boolean, isAnotherAsked: Boolean) {
    val context = LocalContext.current

    if (update.stands || update.isAsked && !isAnotherAsked) {
        LaunchedEffect(Unit) { update.shown() }
        UpdateQuestion(isSignedIn, onUpdate = { update.getUpdate(context::openStore) }, onKeep = update::keepWorking)
    }

    val said = remember { SnackbarHostState() }
    val couldNotOpen = stringResource(R.string.update_not_opened)
    if (update.couldNotOpen) {
        LaunchedEffect(Unit) {
            said.showSnackbar(couldNotOpen, withDismissAction = true)
            update.closeFailure()
        }
    }
    SnackbarPlace(said, Modifier.align(Alignment.BottomCenter))
}

// The app's own page in the phone's store of apps.
fun Context.openStore(): Boolean = try {
    startActivity(Intent(Intent.ACTION_VIEW, "market://details?id=$packageName".toUri()).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
    true
} catch (_: ActivityNotFoundException) {
    false
}
