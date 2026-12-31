package works.windmill.app

import android.content.Intent
import android.os.Bundle
import android.os.Parcel
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen
import androidx.core.view.WindowCompat
import works.windmill.app.outside.Way
import works.windmill.coach.field.TakenPhotos
import works.windmill.design.bars.CloseButton
import works.windmill.roadmap.cover.LinkedRoadmap

// A quarter of what Android takes from an app at a time. It ends one that hands over more than all of it.
private const val MOST_KEPT = 256 * 1024

// The one activity. Android may end it with the whole app, and gives its pages back when a person returns.
class MainActivity : ComponentActivity() {
    // Asked for from outside the app and not followed yet.
    private var way by mutableStateOf<Way?>(null)

    override fun onCreate(savedInstanceState: Bundle?) {
        val app = application as WindmillApplication
        // The splash stands until it is known where the app begins, and how light.
        installSplashScreen().setKeepOnScreenCondition { app.remembered.firstPage == null }
        super.onCreate(savedInstanceState)
        // An activity made anew is given its old intent, which was followed before.
        way = if (savedInstanceState == null) Way.asked(intent, referrer) else Way.kept(savedInstanceState)

        app.tab?.standOver(this) { link -> app.signIn.apple?.hear(link) }
        app.google?.standOver(this)
        if (savedInstanceState == null) hearLink(intent)

        // The activity's own call of this name would lay a veil under the phone's three buttons, and set the clock anew
        // at every change of light.
        WindowCompat.enableEdgeToEdge(window)
        // One that comes back may still be given the photo that it asked for.
        if (savedInstanceState == null) TakenPhotos(this).clear()

        setContent {
            val firstPage = app.remembered.firstPage ?: return@setContent
            Windmill(
                rememberSaveable(saver = Pages.Saver) { Pages((way as? Way.IntoRoom)?.let { Page.InRoom(it.room) } ?: firstPage) },
                app.remembered,
                journal = { menu ->
                    KeptJournal(
                        app.journal,
                        app.lookingBack,
                        window,
                        app::keepPages,
                        app.aiAnswers,
                        asksToWrite = way == Way.WriteTonight,
                        onAsked = { way = null },
                        app.journalTalk,
                        menu,
                    )
                },
                gym = { menu ->
                    KeptGym(app.gym, app.notice, app.outside, menu, (way as? Way.InGym)?.way, onArrived = { way = null })
                    KeptCoachAsk(app.gymCoach, app.aiAnswers)
                },
                roadmap = { menu ->
                    KeptRoadmap(app.roadmap, app.account, menu)
                    KeptCoachAsk(app.roadmapCoach, app.aiAnswers)
                },
                ofLink = { address, onClose, onLeave ->
                    KeptRoadmap(app.roadmap, app.account, menu = { CloseButton(onClose) }) { LinkedRoadmap(address, it, onClose, onLeave) }
                    KeptCoachAsk(app.roadmapCoach, app.aiAnswers)
                },
                way,
                onLinkOpen = { way = null },
                app.signIn,
                app.aiAnswers,
                app.signInMethods,
                app.deletion,
                app.plans,
                app.blockedPeople,
                app.restoreKey,
                app::followLeaving,
            )
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        // Who sent it is known for as long as this runs, and is read from the intent before it unless this one takes its place.
        setIntent(intent)
        Way.asked(intent, referrer)?.let { way = it }
        hearLink(intent)
    }

    // The way back from Apple's page. Any app can send one, and the walk alone says whether it is ours.
    private fun hearLink(intent: Intent) {
        val isOld = intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
        if (isOld || intent.action != Intent.ACTION_VIEW) return

        intent.dataString?.let { (application as WindmillApplication).signIn.apple?.hear(it) }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        // One that is made anew at once is handed this without Android in between, and nothing is too large for that.
        if (!isChangingConfigurations) {
            val parcel = Parcel.obtain()
            parcel.writeBundle(outState)
            if (parcel.dataSize() > MOST_KEPT) outState.clear()
            parcel.recycle()
        }

        way?.let { Way.keep(it, outState) }
    }
}
