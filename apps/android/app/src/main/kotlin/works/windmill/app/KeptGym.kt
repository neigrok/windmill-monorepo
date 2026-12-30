package works.windmill.app

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import kotlinx.coroutines.launch
import works.windmill.app.ai.AiAnswersKeeper
import works.windmill.app.outside.NoticeKeeper
import works.windmill.app.outside.Outside
import works.windmill.core.AiUse
import works.windmill.design.theme.Palette
import works.windmill.design.theme.WindmillTheme
import works.windmill.gym.GymRoom
import works.windmill.gym.GymWay
import works.windmill.gym.workout.WorkoutNotice
import works.windmill.shell.StoreShut

// The gym over what is kept. Until that is read its places are empty, and where it cannot be read the room says so. A `way`
// from outside the app is followed in the gym as it is now, for a workout may have ended since the way was shown.
@Composable
fun KeptGym(
    keeper: GymKeeper,
    notice: NoticeKeeper,
    outside: Outside,
    menu: @Composable () -> Unit,
    way: GymWay?,
    onArrived: () -> Unit,
) {
    var open by remember { mutableStateOf<GymWay?>(null) }
    LifecycleEventEffect(Lifecycle.Event.ON_START) { keeper.look() }
    LaunchedEffect(way) {
        if (way != null && !keeper.readNow()) onArrived() else open = way
    }

    if (keeper.isShut) {
        WindmillTheme(Palette.Shell) { StoreShut(onTryAgain = keeper::look, menu) }
    } else {
        GymRoom(
            menu,
            keeper.gym,
            workoutNotice(keeper, notice, outside),
            open,
            onArrived = onArrived,
            onWorkoutInFront = { keeper.isWorkoutInFront = it },
        )
    }
}

// The question about the AI service rises over the room, and what was typed for Coach waits under it.
@Composable
fun KeptCoachAsk(coach: CoachCallsKeeper, aiAnswers: AiAnswersKeeper) {
    val asked = remember { mutableStateOf<CoachCallsKeeper.Consent?>(null) }
    val now = coach.consent
    LaunchedEffect(now) { if (now != null) asked.value = now }

    // It goes down by itself once it is answered.
    val consent = asked.value ?: return
    key(consent) {
        WindmillTheme(Palette.Shell) { KeptAiAsk(aiAnswers, AiUse.SEND_TO_COACH, consent.ask, consent::answer) }
    }
}

// The right to notify is asked for here and nowhere else, after the line of ours and in the first workout alone.
@Composable
private fun workoutNotice(keeper: GymKeeper, notice: NoticeKeeper, outside: Outside): WorkoutNotice? {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var isGranted by remember { mutableStateOf(context.mayNotify) }
    LifecycleEventEffect(Lifecycle.Event.ON_START) { isGranted = context.mayNotify }

    val question = rememberLauncherForActivityResult(RequestPermission()) { granted ->
        isGranted = granted
        scope.launch {
            notice.answered()
            outside.redraw()
        }
    }

    val workout = keeper.gym?.workouts?.open?.id ?: return null
    return WorkoutNotice(
        isAsked = !isGranted && notice.asksIn(workout),
        isOff = isGranted && notice.isOffIn(workout),
        onAsked = { scope.launch { notice.askedIn(workout) } },
        onShow = {
            when {
                isGranted -> scope.launch {
                    notice.switchedOn()
                    outside.redraw()
                }
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU -> question.launch(Manifest.permission.POST_NOTIFICATIONS)
            }
        },
        onDecline = { scope.launch { notice.answered() } },
    )
}

// Before Android 13 every app might.
private val Context.mayNotify
    get() = Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
        checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
