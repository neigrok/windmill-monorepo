package works.windmill.app

import android.app.Application
import android.content.res.Configuration
import java.io.File
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch
import works.windmill.app.account.AccountDoors
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.SignInKeeper
import works.windmill.app.account.SignInMethodsKeeper
import works.windmill.app.account.Whose
import works.windmill.app.ai.AiAnswersKeeper
import works.windmill.app.ai.AiLine
import works.windmill.app.ai.AiPasses
import works.windmill.app.events.EventKeeper
import works.windmill.app.outside.NoticeKeeper
import works.windmill.app.outside.Outside
import works.windmill.app.outside.OutsideActs
import works.windmill.app.syncing.Driver
import works.windmill.app.syncing.FrontWatch
import works.windmill.core.AppBuild
import works.windmill.core.Cause
import works.windmill.core.LaneName
import works.windmill.core.Report
import works.windmill.core.maxPageBytes
import works.windmill.gym.coach.field.TakenPhotos
import works.windmill.shell.SignInOffer
import works.windmill.system.KeystoreSeal
import works.windmill.system.Network
import works.windmill.system.NetworkWatch
import works.windmill.system.OkHttpNetwork
import works.windmill.system.Seal
import works.windmill.system.SessionVault
import works.windmill.system.StreamingNetwork
import works.windmill.system.VaultFault

// Android makes it without a word. A test gives it a network and a seal of its own.
open class WindmillApplication(private val network: Network, streams: StreamingNetwork, seal: Seal) : Application() {
    private constructor(services: OkHttpNetwork) : this(services, services, KeystoreSeal("sessions"))

    constructor() : this(OkHttpNetwork(BuildConfig.SERVICES))

    val failures = FailureReports()

    val scope = MainScope()
    private val phone = PhoneDevice({ PhoneDevice.start(this, filesDir, noBackupFilesDir) }, failures::send)
    private val phoneFile = phone.Lane()
    val remembered = Remembered(PhoneMemory(phone, phoneFile), scope)
    val journal = JournalKeeper(StoredJournal(phone), scope) { maxPageBytes().toInt() }
    val notice = NoticeKeeper(phone, phoneFile)
    val outside = Outside(this, LibraryRules, notice, phone::now)

    private val vault = SessionVault({ File(noBackupFilesDir, "sessions") }, seal) { fault -> failures.send(told(fault)) }
    private val build = AppBuild(
        version = BuildConfig.VERSION_NAME,
        build = BuildConfig.VERSION_CODE.toString(),
        release = "android-${BuildConfig.VERSION_NAME}-${BuildConfig.VERSION_CODE}",
        environment = if (BuildConfig.BUILD_TYPE == "release") "production" else "development",
    )
    val events = EventKeeper(phone, network, vault, build, scope)
    val aiAnswers = AiAnswersKeeper(phone, phoneFile, network, vault, events::tell, scope)
    private val aiPasses = AiPasses(phone, phoneFile, network, vault, events::tell, scope)
    val aiLine = AiLine(phone, phoneFile, streams, aiPasses, scope)
    val account = AccountKeeper(phone, network, vault, ::clearOutside, ::readAgain, BrokenStores(phone, ::readAgain, scope), events::tell, ::accountRests, scope)
    val gym = GymKeeper(StoredGym(phone), StoredCoach(phone), LibraryRules, LibraryWorkoutRules(phone), ::libraryWeights, outside, scope, ::wayToKeep)
    private val doors = AccountDoors(network, events::tell)
    val signIn = SignInKeeper(
        doors,
        account,
        UpdateKeeper(phone, gym, events::tell, scope),
        ArrivalKeeper(StoredArrival(phone), events::tell, scope),
        events::tell,
        scope,
    )
    // Google's sheet comes with the libraries that show it.
    val signInMethods = SignInMethodsKeeper(doors, vault, google = null, signIn.update::refuseSignIn, events::tell, scope)
    val outsideActs = OutsideActs(gym, outside, notice)
    val roadmap = RoadmapKeeper(StoredRoadmap(phone), scope)

    private val driver = Driver(phone, network, vault::holding, ::readAgain, scope)
    private val life = AppLife(driver, account, signIn, aiAnswers, aiPasses, events, scope)

    override fun onCreate() {
        super.onCreate()
        failures.start(this, BuildConfig.SENTRY_DSN)
        remembered.read()

        life.start()
        val watch = NetworkWatch(this, onBack = life::networkIsBack, onGone = life::networkIsGone)
        registerActivityLifecycleCallbacks(
            FrontWatch(
                onFront = {
                    life.comeToFront()
                    watch.start()
                },
                onBehind = {
                    watch.stop()
                    life.goBehind()
                },
            ),
        )
    }

    // Whoever was signed in has left. The page that asked for a photo goes with them, and here goes all that it left behind.
    fun followLeaving() {
        gym.forgetQuestions()
        TakenPhotos(this).clear()
    }

    // Whoever closes this offer is not made it again.
    fun keepPages() = signIn.offer(SignInOffer.KeepPages, onDeclined = journal::declineKeep)

    // Whoever is signed in keeps it already.
    private fun wayToKeep(): (() -> Unit)? = when (account.whose) {
        Whose.Phones, null -> ({ signIn.offer(SignInOffer.KeepLog) })
        is Whose.Persons -> null
    }

    private fun accountRests() {
        aiAnswers.readAgain()
        aiPasses.settle()
        aiLine.letGoOfOthers()
    }

    private suspend fun readAgain(lane: LaneName) {
        when (lane) {
            LaneName.JOURNAL -> journal.readAgain()
            LaneName.GYM -> gym.readAgain()
            LaneName.ROADMAP -> roadmap.readAgain()
        }
        signIn.update.look()
    }

    // The gym alone shows anything outside the app.
    private suspend fun clearOutside(lane: LaneName) = when (lane) {
        LaneName.GYM -> outside.clear()
        LaneName.JOURNAL, LaneName.ROADMAP -> Unit
    }

    private fun told(fault: VaultFault) = Report(call = "sessions", cause = Cause.Failure(fault.word, code = null))

    // Its words and its colours are the phone's, which may change while a workout is under way.
    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        scope.launch { outside.redraw() }
    }
}
