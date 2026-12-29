package works.windmill.app

import java.util.concurrent.TimeUnit
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.delay
import kotlinx.coroutines.job
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.rules.Timeout
import works.windmill.app.syncing.Driver
import works.windmill.app.syncing.PlainNetwork
import works.windmill.app.syncing.ServicesOnLoopback
import works.windmill.app.syncing.Sessions
import works.windmill.core.AccountProgress
import works.windmill.core.AppEvent
import works.windmill.core.Heard
import works.windmill.core.LeaveAnswer
import works.windmill.core.SignedIn
import works.windmill.core.UpdateStep
import works.windmill.core.UpdateTrigger
import works.windmill.system.Credential
import works.windmill.system.Holding
import works.windmill.system.Network
import works.windmill.system.ServiceAnswer
import works.windmill.system.ServiceRequest

class UpdateKeeperTest {
    @get:Rule
    val folder = TemporaryFolder()

    @get:Rule
    val limit: Timeout = Timeout.builder().withTimeout(2, TimeUnit.MINUTES).withLookingForStuckThread(true).build()

    // Whoever is signed in signs out, and what was not sent stays under their name.
    private suspend fun leaves(phone: PhoneDevice) {
        val lane = phone.Lane()
        val account = (lane.ask { it.signedIn() }.signedIn as SignedIn.Account).account
        var progress = lane.ask { it.beginSignOut(account, listOf(account)) }.progress

        while (progress != AccountProgress.Rests) {
            val reached = progress
            progress = lane.ask { device ->
                when (reached) {
                    is AccountProgress.Sends -> device.stopSending(listOf(account))
                    is AccountProgress.AsksToLeave -> device.answerSignOut(LeaveAnswer.KEEP, listOf(account))
                    is AccountProgress.Clears -> device.clearShowings(reached.lane, listOf(account))
                    is AccountProgress.Forgets -> device.goOnWithAccount(emptyList())
                    else -> throw AssertionError("it stands at $reached")
                }
            }.progress
        }
    }

    @Test
    fun `whoever is signed in is asked once while the app lives, and a refused sign-in asks again`() = runBlocking {
        ServicesOnLoopback(listOf(folder.root)).use { services ->
            val phone = phoneDevice(folder.root)
            val training = NoTraining().apply { wasLeftOpen = true }
            val told = mutableListOf<AppEvent>()
            val update = UpdateKeeper(phone, training, told::add, this)
            update.look()
            assertEquals(listOf(false, false), listOf(update.isNeeded, update.isAsked))

            val refusing = object : Network by PlainNetwork(services.origin, lostAnswers = 0) {
                override suspend fun send(request: ServiceRequest) =
                    ServiceAnswer(426, """{"error":"upgrade-required"}""".toByteArray())
            }
            val sessions = Sessions { account -> Holding.Kept(Credential("session of $account")) }
            val driver = Driver(phone, refusing, sessions, { update.look() }, this)
            driver.start()
            driver.hear(Heard.InFront)
            withTimeout(30_000) { while (!update.isNeeded) delay(20) }
            assertEquals(false, update.isAsked)
            training.wasLeftOpen = false
            training.isUnderWay = false
            assertEquals(true, update.isAsked)

            repeat(2) { update.shown() }
            assertEquals(true, update.stands)
            training.isUnderWay = true
            assertEquals(false, update.stands)
            training.isUnderWay = false

            update.keepWorking()
            update.look()
            assertEquals(listOf(true, false), listOf(update.isNeeded, update.isAsked))

            leaves(phone)
            update.look()
            assertEquals(false, update.isNeeded)

            update.refuseSignIn()
            withTimeout(10_000) { while (!update.isAsked) delay(20) }
            update.look()
            assertEquals(true, update.isNeeded)
            update.shown()
            update.getUpdate { false }
            assertEquals(listOf(false, true), listOf(update.isAsked, update.couldNotOpen))

            val sync = listOf(UpdateStep.SHOWN, UpdateStep.KEEP).map { AppEvent.ClientUpdateRequired(UpdateTrigger.SYNC, it) }
            val signIn = listOf(UpdateStep.SHOWN, UpdateStep.UPDATE, UpdateStep.FAILED).map { AppEvent.ClientUpdateRequired(UpdateTrigger.SIGN_IN, it) }
            assertEquals(sync + signIn, told)
        }
        coroutineContext.job.cancelChildren()
    }
}
