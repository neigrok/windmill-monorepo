package works.windmill.app

import android.app.Application
import android.content.res.Configuration
import java.io.File
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.plus
import kotlinx.coroutines.withContext
import works.windmill.app.account.AccountDoors
import works.windmill.app.account.AccountKeeper
import works.windmill.app.account.AppleWalkKeeper
import works.windmill.app.account.DeletionKeeper
import works.windmill.app.account.GoogleSignInKeeper
import works.windmill.app.account.OfferTurn
import works.windmill.app.account.PlanKeeper
import works.windmill.app.account.RestoreKeyKeeper
import works.windmill.app.account.SignInKeeper
import works.windmill.app.account.SignInMethodsKeeper
import works.windmill.app.account.Whose
import works.windmill.app.ai.AiAnswersKeeper
import works.windmill.app.ai.AiLine
import works.windmill.app.ai.AiPasses
import works.windmill.app.ai.AllowanceReader
import works.windmill.app.ai.CoachTurns
import works.windmill.app.ai.ProductCoach
import works.windmill.app.ai.RunningTurn
import works.windmill.app.ai.Staying
import works.windmill.app.behind.BehindWork
import works.windmill.app.behind.WorkBehind
import works.windmill.app.events.EventKeeper
import works.windmill.app.outside.NoticeKeeper
import works.windmill.app.outside.Outside
import works.windmill.app.outside.OutsideActs
import works.windmill.app.syncing.Driver
import works.windmill.app.syncing.FrontWatch
import works.windmill.app.talk.JournalTalk
import works.windmill.app.talk.TalkKeeper
import works.windmill.app.talk.TalkLine
import works.windmill.coach.field.TakenPhotos
import works.windmill.core.AppBuild
import works.windmill.core.Cause
import works.windmill.core.CoachTurn
import works.windmill.core.Device
import works.windmill.core.LaneName
import works.windmill.core.Report
import works.windmill.core.TalkHeard
import works.windmill.core.TurnOver
import works.windmill.core.maxPageBytes
import works.windmill.gym.sharing.LinkSeat
import works.windmill.gym.sharing.LinkWork
import works.windmill.gym.sharing.WorkoutSharing
import works.windmill.journal.LookingBack
import works.windmill.roadmap.SharingSeat
import works.windmill.roadmap.SharingWish
import works.windmill.shell.SignInOffer
import works.windmill.system.BrowserTab
import works.windmill.system.CredentialManagerKeys
import works.windmill.system.CredentialManagerSheet
import works.windmill.system.KeyFault
import works.windmill.system.KeystoreSeal
import works.windmill.system.LiveNetwork
import works.windmill.system.Microphone
import works.windmill.system.Network
import works.windmill.system.NetworkWatch
import works.windmill.system.OkHttpNetwork
import works.windmill.system.PhoneKeys
import works.windmill.system.PhoneMicrophone
import works.windmill.system.Seal
import works.windmill.system.SessionVault
import works.windmill.system.SheetFault
import works.windmill.system.StreamingNetwork
import works.windmill.system.TabFault
import works.windmill.system.VaultFault

// Android makes it without a word. A test gives it a network and a seal of its own, the zone tables of its machine, and nobody to report to.
open class WindmillApplication(
    private val network: Network,
    streams: StreamingNetwork,
    live: LiveNetwork,
    seal: Seal,
    zoneTables: String = PhoneDevice.ZONE_TABLES,
    private val reports: String = "",
) : Application() {
    private constructor(services: OkHttpNetwork) : this(services, services, services, KeystoreSeal("sessions"), reports = Services.REPORTS)

    constructor() : this(Services.network())

    val failures = FailureReports()

    val scope = MainScope()
    private val phone = PhoneDevice({ Device(PhoneDevice.start(this, filesDir, noBackupFilesDir, zoneTables)) }, failures::send)
    private val phoneFile = phone.Lane()
    val remembered = Remembered(PhoneMemory(phone, phoneFile), scope)
    val journal: JournalKeeper = JournalKeeper(StoredJournal(phone), scope, { echoes.hearWords(it) }) { maxPageBytes().toInt() }
    val notice = NoticeKeeper(phone, phoneFile)
    val outside = Outside(this, LibraryRules, notice, phone::now)

    private val vault = SessionVault({ File(noBackupFilesDir, "sessions") }, seal) { fault -> failures.send(told(fault)) }
    private val build = AppBuild(
        version = BuildConfig.VERSION_NAME,
        build = BuildConfig.VERSION_CODE.toString(),
        release = "android-${BuildConfig.VERSION_NAME}-${BuildConfig.VERSION_CODE}",
        environment = if (BuildConfig.DEBUG) "development" else "production",
    )
    val events = EventKeeper(phone, network, vault, build, scope)
    val aiAnswers = AiAnswersKeeper(phone, phoneFile, network, vault, events::tell, scope)
    private val echoes = EchoKeeper(phone, phoneFile, journal, aiAnswers, network, vault, events::tell)
    val lookingBack = LookingBack(echoes, scope)
    private val aiPasses = AiPasses(phone, phoneFile, network, vault, events::tell, scope)
    val aiLine = AiLine(phone, phoneFile, streams, aiPasses, scope)
    private val calls = ServiceCalls(network, events::tell)
    val coachTurns = CoachTurns(
        phone,
        phoneFile,
        streams,
        aiPasses,
        calls,
        vault,
        ::coaches,
        StaysAtWork(BehindWork.Coach),
        { lane -> driver.showAgain(lane) },
        ::turnIsOver,
        scope,
    )
    private val storedGymCoach = StoredGymCoach(phone)
    private val storedRoadmapCoach = StoredRoadmapCoach(phone)
    private val doors = AccountDoors(network, events::tell)
    private val allowances = AllowanceReader(network, aiPasses, events::tell)
    val gymCoach = CoachCallsKeeper(LaneName.GYM, storedGymCoach, coachTurns, aiAnswers, allowances, doors, vault, scope)
    val roadmapCoach = CoachCallsKeeper(LaneName.ROADMAP, storedRoadmapCoach, coachTurns, aiAnswers, allowances, doors, vault, scope)
    val behind = WorkBehind(this, scope, ::finishBehind)

    // Its sounds do not wait for what is drawn.
    val talk: TalkKeeper = TalkKeeper(
        phone,
        microphone(),
        TalkLine(network, live, aiPasses, calls, vault),
        StaysAtWork(BehindWork.Talk),
        { withContext(Dispatchers.Main) { journal.readAgain() } },
        events::tellOfTalk,
        scope + Dispatchers.Default.limitedParallelism(1),
    )

    // Google's own sheet, over the one activity.
    val google: CredentialManagerSheet? = googleClient().ifEmpty { null }?.let { client ->
        CredentialManagerSheet(this, client) { fault -> failures.send(told(fault)) }
    }
    val account =
        AccountKeeper(phone, network, vault, ::clearOutside, ::readAgain, BrokenStores(phone, ::readAgain, scope), events::tell, ::accountRests, scope, google)
    private val workoutLinks = LinkWork(WorkoutLinksKeeper(network, vault, events::tell), scope)
    val gym: GymKeeper = GymKeeper(
        StoredGym(phone),
        storedGymCoach,
        LibraryRules,
        LibraryWorkoutRules(phone),
        ::libraryWeights,
        outside,
        ::workoutSharing,
        scope,
        ::wayToKeep,
        ::gymCoachCalls,
    )
    private val update = UpdateKeeper(phone, gym, events::tell, scope)

    // Apple's page opens in it.
    val tab: BrowserTab? = if (offersApple()) BrowserTab(Services.ORIGIN) { fault -> failures.send(told(fault)) } else null
    private val apple: AppleWalkKeeper? = tab?.let {
        AppleWalkKeeper(phone, doors, vault, it, account, { session -> signIn.signInByApple(session) }, update::refuseSignIn, events::tell, scope)
    }
    val signIn: SignInKeeper = SignInKeeper(
        doors,
        account,
        update,
        ArrivalKeeper(StoredArrival(phone), events::tell, scope),
        events::tell,
        scope,
        apple,
        google?.let { GoogleSignInKeeper(doors, it, { session -> signIn.signInByGoogle(session) }, update::refuseSignIn, events::tell, scope) },
    )

    // The key that opens the account on its person's next phone. None in a build that has none.
    val restoreKey: RestoreKeyKeeper? = phoneKeys()?.let { RestoreKeyKeeper(phone, it, vault, calls, events::tell, signIn, scope) }
    val journalTalk = JournalTalk(talk, journal, signIn, aiAnswers, this::openStore, this::openAppSettings, events::tell, scope)
    val signInMethods = SignInMethodsKeeper(doors, vault, google, apple, update::refuseSignIn, events::tell, scope)
    val plans = PlanKeeper(vault, doors, allowances, phone::now)
    val deletion = DeletionKeeper(phone, account, events::tell)
    val outsideActs = OutsideActs(gym, outside, notice)
    private val roadmapTalks: RoadmapCoachKeeper = RoadmapCoachKeeper(
        storedRoadmapCoach,
        { roadmap.roadmap?.roadmaps },
        ::roadmapCoachCalls,
        { readAgain(LaneName.ROADMAP) },
        phone::now,
        scope,
    )
    private val storedRoadmap = StoredRoadmap(phone)
    val sharedRoadmaps = SharedRoadmapsKeeper(phone, storedRoadmap, network, doors, vault, events::tell) { account.person?.account }
    val blockedPeople = BlockedPeopleKeeper(network, vault, sharedRoadmaps, events::tell, scope)
    val roadmap: RoadmapKeeper = RoadmapKeeper(storedRoadmap, sharedRoadmaps, scope, roadmapTalks, ::sharingSeat)

    private val driver = Driver(phone, network, vault::holding, ::readAgain, scope)
    private val life = AppLife(driver, account, signIn, aiAnswers, aiPasses, echoes, events, scope)
    private val watch by lazy { NetworkWatch(this, ::networkIsBack, life::networkIsGone) }

    override fun onCreate() {
        super.onCreate()
        failures.start(this, reports)
        remembered.read()

        life.start()
        registerActivityLifecycleCallbacks(
            FrontWatch(
                onFront = {
                    life.comeToFront()
                    restoreKey?.askAgain()
                    watch.start()
                },
                onBehind = {
                    journalTalk.leaveFront()
                    watch.stop()
                    life.goBehind()
                },
            ),
        )
    }

    // Asked while the app is still being made.
    protected open fun offersApple(): Boolean = BuildConfig.OFFERS_APPLE

    // Empty where nobody is offered to continue with Google.
    protected open fun googleClient(): String = BuildConfig.GOOGLE_CLIENT

    protected open fun phoneKeys(): PhoneKeys? =
        if (BuildConfig.RESTORE_KEY) CredentialManagerKeys(this, { fault -> failures.send(told(fault)) }) else null

    // A test plays one.
    protected open fun microphone(): Microphone = PhoneMicrophone(this)

    // The products whose Coach this phone runs.
    protected open fun coaches(): List<ProductCoach> = listOf(ProductCoach(storedGymCoach::takeUp), ProductCoach(storedRoadmapCoach::takeUp))

    private suspend fun turnIsOver(turn: CoachTurn, running: RunningTurn, over: TurnOver) {
        events.tell(turn)
        if (running.lane == LaneName.ROADMAP) roadmapTalks.hearEnd(running, over)
    }

    // What Android gives this process time for while nobody looks.
    private suspend fun finishBehind() {
        life.untilKnown()
        coachTurns.finish()
        talk.finish()
    }

    // Whoever was signed in has left, and the pages have followed.
    fun followLeaving() {
        gym.forgetQuestions()
        roadmapTalks.work.forgetQuestions()
        plans.forget()
        blockedPeople.forget()
    }

    // Whoever closes this offer is not made it again.
    fun keepPages() = signIn.offer(SignInOffer.KeepPages) { if (it == OfferTurn.Declined) journal.declineKeep() }

    // Whoever is signed in keeps it already.
    private fun wayToKeep(offer: SignInOffer): (() -> Unit)? = when (account.whose) {
        Whose.Phones, null -> ({ signIn.offer(offer) })
        is Whose.Persons -> null
    }

    private fun gymCoachCalls() = gymCoach.calls(coachSeat(SignInOffer.KeepLog))

    private fun roadmapCoachCalls() = roadmapCoach.calls(coachSeat(SignInOffer.PickUp))

    // Whoever has no account is offered one with what it is for in that product.
    private fun coachSeat(first: SignInOffer): CoachSeat {
        val person = account.person
        val offer = if (person == null) first else SignInOffer.Again

        return CoachSeat(
            person,
            account.isJoining || person?.isPaused == true && restoreKey?.mayOpen == true,
            signIn.isOffline,
            onSignIn = { signIn.offer(offer) },
            onUpdate = { signIn.update.getUpdate(this::openStore) },
        )
    }

    // Whoever signs in to share a workout goes on with it as with a roadmap.
    private fun workoutSharing(): WorkoutSharing {
        val person = account.person
        val offer = if (person == null) SignInOffer.KeepLog else SignInOffer.Again

        return WorkoutSharing(
            workoutLinks,
            LinkSeat(
                person?.takeUnless { it.isPaused }?.account,
                signIn.coversPage,
                onSignIn = { signIn.offer(offer) { if (it == OfferTurn.Strayed) workoutLinks.close() } },
            ),
        )
    }

    private fun sharingSeat(): SharingSeat =
        SharingSeat(isSignedIn = account.person?.isPaused == false, signIn.isOffline, signIn.coversPage, ::offerSharing)

    // Whoever signs in to share a roadmap goes on with it once they are back on its page. Out on another one they do not.
    private fun offerSharing(wish: SharingWish) {
        val first = when (wish) {
            SharingWish.Share -> SignInOffer.ShareRoadmap
            SharingWish.Fork -> SignInOffer.ForkRoadmap
            SharingWish.Open -> SignInOffer.OpenRoadmap
            SharingWish.Block -> SignInOffer.BlockPerson
        }
        val offer = if (account.person == null) first else SignInOffer.Again

        signIn.offer(offer) { if (it == OfferTurn.Strayed) roadmap.roadmap?.work?.endSharing() }
    }

    private fun networkIsBack() {
        life.networkIsBack()
        gymCoach.hearNetworkBack()
        roadmapCoach.hearNetworkBack()
        restoreKey?.hearNetworkBack()
    }

    private fun accountRests() {
        if (account.person != null) {
            gym.followSignIn()
            roadmapTalks.work.followSignIn()
        }
        gymCoach.letGoOfOthers()
        roadmapCoach.letGoOfOthers()
        roadmapTalks.forgetEnded()
        aiAnswers.readAgain()
        scope.launch { if (echoes.letGoOfOthers()) lookingBack.letGo() }
        aiPasses.settle()
        aiLine.letGoOfOthers()
        coachTurns.letGoOfOthers()
        scope.launch { coachTurns.finish() }
        talk.hear(TalkHeard.Woke)
        restoreKey?.look()
    }

    private suspend fun readAgain(lane: LaneName) {
        when (lane) {
            LaneName.JOURNAL -> {
                journal.readAgain()
                if (journal.open != null) talk.hear(TalkHeard.RoomOpened)
            }
            LaneName.GYM -> gym.readAgain()
            LaneName.ROADMAP -> {
                roadmap.readAgain()
                sharedRoadmaps.readAgain()
                roadmapTalks.readAgain()
            }
        }
        signIn.update.look()
    }

    // The gym alone shows anything outside the app. The photos that the camera wrote for a Coach lie in one folder.
    private suspend fun clearOutside(lane: LaneName) = when (lane) {
        LaneName.GYM -> {
            TakenPhotos(this).clear()
            outside.clear()
        }
        LaneName.ROADMAP -> TakenPhotos(this).clear()
        LaneName.JOURNAL -> Unit
    }

    private fun told(fault: VaultFault) = Report(call = "sessions", cause = Cause.Failure(fault.word, code = null))

    private fun told(fault: TabFault) = Report(call = "auth.apple", cause = Cause.Failure(fault.word, code = null))

    private fun told(fault: SheetFault) = Report(call = "auth.google", cause = Cause.Failure(fault.word, code = null))

    private fun told(fault: KeyFault) = Report(call = "auth.restore_key", cause = Cause.Failure(fault.word, code = null))

    // Whatever waits for a service keeps the process at work, and needs to know of the network, whether or not the app is in front. Both are asked on the main thread alone.
    private inner class StaysAtWork(private val work: BehindWork) : Staying {
        override fun begin() {
            scope.launch(Dispatchers.Main.immediate) {
                behind.ask(work)
                watch.start()
            }
        }

        override fun end() {
            scope.launch(Dispatchers.Main.immediate) {
                watch.stop()
                behind.letGo(work)
            }
        }
    }

    // Its words and its colours are the phone's, which may change while a workout is under way.
    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        scope.launch { outside.redraw() }
    }
}
