package works.windmill.app

import android.graphics.Color
import android.os.Bundle
import android.app.KeyguardManager
import android.content.Intent
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.withResumed
import works.windmill.gym.notification.WorkoutRoute
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.AlertDialog
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.compose.ui.res.stringResource
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.collectAsState
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.input.pointer.PointerEventPass
import androidx.compose.ui.input.pointer.pointerInput
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import kotlinx.coroutines.launch
import works.windmill.gym.GymModule
import works.windmill.platform.Account
import works.windmill.platform.R as PlatformR
import works.windmill.platform.LocalShellActions
import works.windmill.platform.ShellActions
import works.windmill.platform.auth.AuthStatus
import works.windmill.platform.design.LocalWindmillDark
import works.windmill.platform.design.WindmillMaterial
import works.windmill.platform.you.DeleteAccount
import works.windmill.platform.you.YouSheet
import works.windmill.platform.telemetry.LocalTelemetry
import works.windmill.gym.ui.onboarding.OnboardingPage
import works.windmill.gym.ui.onboarding.OnboardingPager
import works.windmill.platform.you.YouDestination
import works.windmill.platform.ClientUpdateDestination
import works.windmill.platform.LocalClientUpdateDestination
import works.windmill.platform.opening
import works.windmill.gym.store.LocalGymEngineSession
import works.windmill.sync.engine.LineageAnswer
import java.util.UUID
import works.windmill.platform.i18n.text

class MainActivity : ComponentActivity() {
    private var introduction by mutableStateOf(false)
    private var introductionPage = OnboardingPage.Windmill
    private var replayPage: OnboardingPage? = null
    private var launchRevision by mutableIntStateOf(0)
    private var tileLaunchRevision by mutableIntStateOf(0)

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        val runtime = application as WindmillApplication
        introduction = if (savedInstanceState != null && savedInstanceState.getString("windmill_introduction_process") == processToken) {
            savedInstanceState.getBoolean("windmill_introduction")
        } else runtime.onboardingLaunch.presents(intent)
        if (savedInstanceState == null) route(intent)
        setContent {
            val dark = isSystemInDarkTheme()
            DisposableEffect(dark) {
                val bars = if (dark) SystemBarStyle.dark(Color.TRANSPARENT)
                    else SystemBarStyle.light(Color.TRANSPARENT, Color.TRANSPARENT)
                enableEdgeToEdge(statusBarStyle = bars, navigationBarStyle = bars)
                onDispose { }
            }
            CompositionLocalProvider(LocalWindmillDark provides dark) {
                Root(runtime, introduction, onIntroductionExit = { introduction = false },
                    launchRevision = launchRevision, tileLaunchRevision = tileLaunchRevision,
                    onIntroductionPage = { introductionPage = it }, onReplayPage = { replayPage = it })
            }
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        outState.putBoolean("windmill_introduction", introduction)
        outState.putString("windmill_introduction_process", processToken)
        super.onSaveInstanceState(outState)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        if (intent.opensADoor) {
            if (introduction) {
                (application as WindmillApplication).onboardingLaunch.closedByADoor()
                (application as WindmillApplication).telemetry.event("onboarding_exited",
                    mapOf("state" to "first_launch", "screen" to introductionPage.screen, "outcome" to "closed"))
            }
            introduction = false
            launchRevision++
        }
        route(intent)
    }

    override fun onResume() {
        super.onResume()
        (application as WindmillApplication).telemetry.event("app_foregrounded")
        (application as WindmillApplication).workoutNotifications.refreshCapabilities()
    }

    override fun onStop() {
        if (introduction && isFinishing) {
            introduction = false
            (application as WindmillApplication).telemetry.event("onboarding_exited",
                mapOf("state" to "first_launch", "screen" to introductionPage.screen, "outcome" to "closed"))
        }
        if (isFinishing) replayPage?.let { page ->
            replayPage = null
            (application as WindmillApplication).telemetry.event("onboarding_exited",
                mapOf("state" to "replay", "screen" to page.screen, "outcome" to "closed"))
        }
        (application as WindmillApplication).telemetry.event("app_backgrounded")
        super.onStop()
    }

    private fun route(intent: Intent) {
        val runtime = application as WindmillApplication
        if (runtime.workoutTile.handles(intent)) {
            tileLaunchRevision++
            lifecycleScope.launch { runtime.workoutTile.open(intent) }
            return
        }
        val destination = runtime.workoutNotifications.route(intent) ?: return
        val key = when (destination) {
            is WorkoutRoute.Open -> destination.key
            is WorkoutRoute.Log -> destination.command.key
        }
        if (destination !is WorkoutRoute.Log) {
            lifecycleScope.launch { runtime.workoutNotifications.perform(destination) }
            return
        }
        lifecycleScope.launch { runtime.gym.openWorkout(key) }
        val keyguard = getSystemService(KeyguardManager::class.java)
        var handled = false
        fun accept(allowed: Boolean = true) {
            if (handled) return
            handled = true
            lifecycleScope.launch {
                runtime.workoutNotifications.perform(destination, allowed && !isFinishing && !isDestroyed)
            }
        }
        if (!keyguard.isDeviceLocked) { accept(); return }
        lifecycleScope.launch {
            withResumed {
                window.decorView.post {
                    if (!isFinishing && !isDestroyed) keyguard.requestDismissKeyguard(this@MainActivity,
                        object : KeyguardManager.KeyguardDismissCallback() {
                            override fun onDismissSucceeded() { accept() }
                            override fun onDismissCancelled() { accept(false) }
                            override fun onDismissError() { accept(false) }
                        })
                }
            }
        }
    }

    private companion object {
        val processToken = UUID.randomUUID().toString()
    }
}

@Composable
internal fun Root(runtime: WindmillApplication, introduction: Boolean, onIntroductionExit: () -> Unit,
    launchRevision: Int = 0, tileLaunchRevision: Int = 0, onIntroductionPage: (OnboardingPage) -> Unit = {},
    onReplayPage: (OnboardingPage?) -> Unit = {}) {
    val auth = runtime.auth
    LaunchedEffect(Unit) { if (auth.handoffRevision == 0L) auth.restore() }
    val scope = rememberCoroutineScope()
    val lifecycleOwner = LocalLifecycleOwner.current
    DisposableEffect(lifecycleOwner) {
        val watcher = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) scope.launch { auth.reverify() }
        }
        lifecycleOwner.lifecycle.addObserver(watcher)
        onDispose { lifecycleOwner.lifecycle.removeObserver(watcher) }
    }

    val signInAttempts = rememberSaveable(saver = works.windmill.platform.SignInAttempts.Saver) { works.windmill.platform.SignInAttempts() }
    var youUp by rememberSaveable { mutableStateOf(false) }
    var signIn by rememberSaveable { mutableStateOf(false) }
    var about by rememberSaveable { mutableStateOf(false) }
    var aboutPage by remember { mutableStateOf(OnboardingPage.Windmill) }
    var completingSignIn by rememberSaveable { mutableLongStateOf(0L) }
    LaunchedEffect(auth.handoffRevision, auth.handoffPending, auth.handoffResult) {
        val revision = auth.handoffRevision
        if (auth.handoffPending && youUp) completingSignIn = revision
        else if (!auth.handoffPending && completingSignIn == revision && revision != 0L) {
            completingSignIn = 0L
            if (auth.handoffResult == works.windmill.platform.auth.AuthHandoffResult.Accepted) {
                auth.status.user?.id?.let(signInAttempts::complete)
                youUp = false; signIn = false
            }
        }
    }
    LaunchedEffect(tileLaunchRevision) {
        if (tileLaunchRevision > 0) {
            signInAttempts.cancel()
            youUp = false
            signIn = false
        }
    }
    LaunchedEffect(launchRevision) {
        if (launchRevision > 0 && about) {
            runtime.telemetry.event("onboarding_exited", mapOf("state" to "replay",
                "screen" to aboutPage.screen, "outcome" to "closed"))
            about = false
            onReplayPage(null)
        }
    }
    val shell = remember {
        ShellActions(
            openYou = { signInAttempts.cancel(); signIn = false; youUp = true },
            openSignIn = { signInAttempts.cancel(); signIn = true; youUp = true },
            openSignInForResult = { id -> signInAttempts.begin(id); signIn = true; youUp = true },
            signInAttempts = signInAttempts,
        )
    }
    val gym = remember(runtime) { GymModule(runtime.gym.store, runtime.workoutNotifications) }
    val aboutLabel = stringResource(works.windmill.gym.R.string.onboarding_about)

    val standing = auth.status
    val account = Account(auth.baseUrl.toString(), standing.user,
        verified = (standing as? AuthStatus.SignedIn)?.verified ?: true,
        resolved = standing != AuthStatus.Unknown && standing !is AuthStatus.Unresolved,
        locallyTrusted = auth.localSession !is works.windmill.platform.auth.LocalSession.Unresolved, identityRevision = auth.identityRevision)

    // WindmillMaterial wraps everything Material draws; the room's Skin wraps the room AND the
    // shell's sheet, so the sheet borrows the hosting room's colours — in gym the brand's gold
    // would read as a personal record. When roadmap and journal mount, each brings its own Skin
    // and the same door takes it.
    CompositionLocalProvider(LocalShellActions provides shell, LocalTelemetry provides runtime.telemetry,
        LocalGymEngineSession provides runtime.engineSession,
        LocalClientUpdateDestination provides if (BuildConfig.WM_UPDATE_URL.isBlank()) ClientUpdateDestination()
            else ClientUpdateDestination(BuildConfig.WM_UPDATE_URL, PlatformR.string.platform_update_get)) {
        WindmillMaterial {
            gym.Skin {
                if (introduction) {
                    OnboardingPager(replay = false, onExit = onIntroductionExit, onPageSettled = onIntroductionPage)
                } else {
                    Box {
                        Box(if (about || runtime.accountDeletion.visible) Modifier.clearAndSetSemantics { }.pointerInput(Unit) {
                            awaitPointerEventScope {
                                while (true) awaitPointerEvent(PointerEventPass.Initial).changes.forEach { it.consume() }
                            }
                        } else Modifier) {
                            gym.Room(account)
                            if (standing is AuthStatus.Unresolved) Column(
                                Modifier.fillMaxSize().background(MaterialTheme.colorScheme.background).padding(24.dp),
                                verticalArrangement = Arrangement.Center,
                            ) {
                                Text(stringResource(R.string.app_account_unavailable_title), style = MaterialTheme.typography.headlineSmall)
                                Text(stringResource(R.string.app_account_unavailable_body),
                                    Modifier.padding(vertical = 16.dp), style = MaterialTheme.typography.bodyLarge)
                                TextButton(onClick = { scope.launch { auth.restore() } }) { Text(stringResource(PlatformR.string.platform_try_again)) }
                                TextButton(onClick = shell.openSignIn) { Text(stringResource(PlatformR.string.platform_sign_in)) }
                            }
                        }
                        if (about) OnboardingPager(replay = true, onExit = { about = false; youUp = true; onReplayPage(null) },
                            onPageSettled = { aboutPage = it; onReplayPage(it) })
                    }
                    if (runtime.accountDeletion.visible) DeleteAccount(runtime.accountDeletion) { done -> youUp = !done; signIn = false }
                    if (youUp && !about && !runtime.accountDeletion.visible && runtime.engineSession.decision == null) YouSheet(auth, onDismiss = { auth.status.user?.id?.let(signInAttempts::complete) ?: signInAttempts.cancel(); youUp = false },
                        destinations = shell.destinations + YouDestination("about_windmill", aboutLabel) { about = true },
                        startSignIn = signIn, deletion = runtime.accountDeletion)
                    EngineAccountDecision(runtime.engineSession, auth, runtime.telemetry) { youUp = false; signIn = false }
                }
            }
        }
    }
}

@OptIn(androidx.compose.foundation.layout.ExperimentalLayoutApi::class)
@Composable
internal fun EngineAccountDecision(session: works.windmill.gym.store.GymEngineSession, auth: works.windmill.platform.auth.AuthStore,
    telemetry: works.windmill.platform.telemetry.Telemetry, onCancelSignIn: () -> Unit = {}) {
    val signInAttempts = LocalShellActions.current.signInAttempts
    val sync by session.engine.status.state.collectAsState()
    val uri = LocalUriHandler.current
    val update = LocalClientUpdateDestination.current
    val scope = rememberCoroutineScope()
    LaunchedEffect(sync.upgradeRequired) {
        if (sync.upgradeRequired) telemetry.event("client_update_required",
            mapOf("state" to "shown", "status" to "426"))
    }
    if (sync.upgradeRequired) {
        var shown by remember { mutableStateOf(true) }
        var updateFailure by remember { mutableStateOf<Int?>(null) }
        if (shown) AlertDialog(onDismissRequest = {
            telemetry.event("client_update_required", mapOf("action" to "dismiss")); shown = false
        }, title = { Text(stringResource(R.string.app_update_required_title)) },
            text = { Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(stringResource(PlatformR.string.platform_api_update_required))
                updateFailure?.let { Text(stringResource(it), color = MaterialTheme.colorScheme.error) }
            } },
            confirmButton = { TextButton(onClick = {
                updateFailure = update.opening(uri::openUri, telemetry)
            }) { Text(stringResource(update.named)) } },
            dismissButton = { TextButton(onClick = {
                telemetry.event("client_update_required", mapOf("action" to "keep")); shown = false
            }) { Text(stringResource(R.string.app_update_keep_working)) } })
    }
    session.decision?.let { decision ->
        var discardDecision by rememberSaveable { mutableStateOf<String?>(null) }
        val said = works.windmill.gym.ui.PhoneSignInWords(session.decisionCounts)
        fun cancelDiscard() {
            if (session.decisionBusy) return
            telemetry.event("gym_sign_in_decision", mapOf("action" to "cancel", "state" to "discard_confirmation"))
            discardDecision = null
        }
        fun cancelSignIn() {
            if (session.decisionBusy) return
            signInAttempts.cancel()
            onCancelSignIn()
            scope.launch {
                try { session.cancel(); auth.cancelPendingSignIn() }
                catch (cancelled: kotlinx.coroutines.CancellationException) { throw cancelled }
                catch (failure: Exception) {
                    if (failure !is works.windmill.platform.auth.AuthHandoffFailure) telemetry.failure("auth_sign_in", failure)
                }
            }
        }
        if (discardDecision == session.decisionKey) AlertDialog(onDismissRequest = ::cancelDiscard,
            title = { Text(said.discardTitle.text()) },
            text = { Text(said.discardBody.text()) },
            confirmButton = { TextButton(enabled = !session.decisionBusy, colors = androidx.compose.material3.ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error), onClick = { scope.launch { session.decide(LineageAnswer.discard, decision) } }) { Text(stringResource(PlatformR.string.platform_discard)) } },
            dismissButton = { TextButton(enabled = !session.decisionBusy, onClick = ::cancelDiscard) { Text(stringResource(PlatformR.string.platform_cancel)) } })
        else AlertDialog(onDismissRequest = ::cancelSignIn, title = { Text(stringResource(R.string.app_sign_in_add_title)) },
            text = { Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(said.question.text())
                session.decisionRefusal?.let { Text(stringResource(it), color = MaterialTheme.colorScheme.error) }
            } },
            confirmButton = { FlowRow(horizontalArrangement = Arrangement.End) {
                val padding = PaddingValues(horizontal = 8.dp, vertical = 8.dp)
                TextButton(enabled = !session.decisionBusy, contentPadding = padding, onClick = ::cancelSignIn) { Text(stringResource(R.string.app_sign_in_cancel)) }
                TextButton(enabled = !session.decisionBusy, contentPadding = padding, colors = androidx.compose.material3.ButtonDefaults.textButtonColors(contentColor = MaterialTheme.colorScheme.error), onClick = {
                    telemetry.event("gym_sign_in_decision", mapOf("action" to "discard", "state" to "discard_confirmation"))
                    discardDecision = session.decisionKey
                }) { Text(stringResource(PlatformR.string.platform_discard)) }
                TextButton(enabled = !session.decisionBusy, contentPadding = padding, onClick = { scope.launch { session.decide(LineageAnswer.add, decision) } }) { Text(stringResource(PlatformR.string.platform_add)) }
            } })
    }
}
