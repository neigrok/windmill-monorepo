package works.windmill.app.outside

import android.annotation.SuppressLint
import android.content.ComponentName
import android.graphics.drawable.Icon
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import kotlinx.coroutines.launch
import works.windmill.app.WindmillApplication
import works.windmill.design.R as Design
import works.windmill.gym.GymWay
import works.windmill.gym.outside.WorkoutTileFace

// The tile in Quick Settings. It is drawn when something has changed, and not each time the shade is opened, so on a phone
// that hides sensitive content it names the routine alone, locked or not.
class WorkoutTile : TileService() {
    private val app get() = application as WindmillApplication
    private val asksForUnlocking get() = isLocked && app.outside.hidesSets

    override fun onTileAdded() = requestListeningState(this, ComponentName(this, WorkoutTile::class.java))

    // Android lets go of a tile soon after it was drawn, and with it of what waits for the unlocking. So on a phone that has
    // to be unlocked first the same face is not drawn twice: this is called ahead of each tap too.
    override fun onStartListening() {
        val label = qsTile?.label?.toString()
        val subtitle = qsTile?.subtitle?.toString()

        app.scope.launch {
            val face = face() ?: return@launch
            if (!asksForUnlocking || !face.isWorn(label, subtitle)) wear(face)
        }
    }

    override fun onClick() {
        val label = qsTile?.label?.toString()
        val subtitle = qsTile?.subtitle?.toString()

        app.scope.launch {
            val face = face() ?: return@launch open(GymWay.Routines)

            when (val act = face.act) {
                is WorkoutTileFace.Act.LogSet -> when {
                    // It showed another set than the one that waits by now, and what was not seen is not logged.
                    !face.isWorn(label, subtitle) -> wear(face)
                    asksForUnlocking -> unlockAndRun { log(act) }
                    else -> log(act)
                }
                is WorkoutTileFace.Act.Open -> open(GymWay.OpenWorkout(act.workout))
                WorkoutTileFace.Act.Start -> open(GymWay.Routines)
            }
        }
    }

    private suspend fun face(): WorkoutTileFace? {
        app.gym.readOnce()

        return app.outside.tileFace
    }

    private fun log(act: WorkoutTileFace.Act.LogSet) {
        app.scope.launch {
            app.outsideActs.log(act.card)
            app.outside.tileFace?.let(::wear)
        }
    }

    private fun WorkoutTileFace.isWorn(label: String?, subtitle: String?) = this.label == label && this.subtitle == subtitle

    private fun wear(face: WorkoutTileFace) {
        val tile = qsTile ?: return
        val (symbol, state) = when (face.act) {
            is WorkoutTileFace.Act.LogSet -> Design.drawable.add to Tile.STATE_ACTIVE
            is WorkoutTileFace.Act.Open -> Design.drawable.exercise to Tile.STATE_ACTIVE
            WorkoutTileFace.Act.Start -> Design.drawable.exercise to Tile.STATE_INACTIVE
        }

        tile.label = face.label
        tile.subtitle = face.subtitle
        tile.icon = Icon.createWithResource(this, symbol)
        tile.state = state
        tile.updateTile()
    }

    // What opens the app asks for unlocking on every locked phone.
    private fun open(way: GymWay) {
        if (isLocked) unlockAndRun { start(Way.InGym(way)) } else start(Way.InGym(way))
    }

    @SuppressLint("StartActivityAndCollapseDeprecated")
    private fun start(way: Way.IntoRoom) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            startActivityAndCollapse(way.tapped(this))
        } else {
            @Suppress("DEPRECATION")
            startActivityAndCollapse(way.intent(this))
        }
    }
}
