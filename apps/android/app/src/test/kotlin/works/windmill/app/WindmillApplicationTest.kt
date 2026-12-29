package works.windmill.app

import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.v2.runEmptyComposeUiTest
import com.sun.net.httpserver.HttpServer
import java.io.InputStream
import java.io.OutputStream
import java.net.InetAddress
import java.net.InetSocketAddress
import java.security.Key
import java.security.KeyStoreSpi
import java.security.Provider
import java.security.SecureRandom
import java.security.Security
import java.security.cert.Certificate
import java.security.spec.AlgorithmParameterSpec
import java.util.Collections
import java.util.Date
import java.util.Enumeration
import javax.crypto.KeyGeneratorSpi
import javax.crypto.SecretKey
import javax.crypto.spec.SecretKeySpec
import kotlinx.coroutines.async
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import works.windmill.app.account.Whose
import works.windmill.app.outside.Way
import works.windmill.gym.GymWay
import works.windmill.gym.workout.Outcome
import works.windmill.pictures.waitUntilSo

// The application as Android starts it, with everything it ties together itself.
@RunWith(RobolectricTestRunner::class)
@OptIn(ExperimentalTestApi::class)
class WindmillApplicationTest {
    private val app = RuntimeEnvironment.getApplication() as WindmillApplication

    // Where every build but the release looks for its services. They sign anybody in, and take only a newer app after that.
    private val services = HttpServer.create()

    @Before
    fun begin() {
        Security.addProvider(PhoneKeys())
        services.createContext("/") { asked ->
            val opened = """{"user":{"id":"John Doe","email":"john@example.com","name":"John"},"session":"first-token"}"""
            val (status, answer) = when (asked.requestURI.path) {
                "/v1/auth/verify-code" -> 200 to opened
                "/v1/events" -> 202 to """{"accepted":1}"""
                else -> 426 to """{"error":"upgrade-required"}"""
            }
            asked.sendResponseHeaders(status, answer.length.toLong())
            asked.responseBody.use { it.write(answer.toByteArray()) }
        }
        services.bind(InetSocketAddress(InetAddress.getByName("127.0.0.1"), 8972), 0)
        services.start()
    }

    @After
    fun end() {
        services.stop(0)
        Security.removeProvider("AndroidKeyStore")
    }

    @Test
    fun `what a store hears of a newer app is asked of its person, once the workout on the screen is over`() = runEmptyComposeUiTest {
        val phone = Robolectric.buildActivity(MainActivity::class.java, Way.InGym(GymWay.Routines).intent(app)).setup()
        waitUntilSo { app.remembered.firstPage != null }
        val started = app.scope.async {
            app.gym.readOnce()
            (checkNotNull(app.gym.gym?.workouts).work.store.start(routine = null) as Outcome.Made).workout
        }
        waitUntilSo { started.isCompleted }
        phone.newIntent(Way.InGym(GymWay.OpenWorkout(checkNotNull(app.gym.gym?.workouts?.open).id)).intent(app))
        waitUntilSo { app.gym.isWorkoutInFront }

        app.signIn.typeCode("john@example.com", "123456")
        waitUntilSo { app.account.whose is Whose.Persons }
        waitUntilSo { app.signIn.update.isNeeded }
        assertEquals(false, app.signIn.update.isAsked)

        phone.newIntent(Way.WriteTonight.intent(app))
        waitUntilSo { !app.gym.isWorkoutInFront }
        phone.close()
    }
}

// Android's keystore, which is not on this machine.
class PhoneKeys : Provider("AndroidKeyStore", 1.0, "keys of a test") {
    init {
        put("KeyStore.AndroidKeyStore", Kept::class.java.name)
        put("KeyGenerator.AES", Maker::class.java.name)
    }

    class Maker : KeyGeneratorSpi() {
        override fun engineInit(random: SecureRandom?) = Unit

        override fun engineInit(form: AlgorithmParameterSpec?, random: SecureRandom?) = Unit

        override fun engineInit(size: Int, random: SecureRandom?) = Unit

        override fun engineGenerateKey(): SecretKey = made
    }

    class Kept : KeyStoreSpi() {
        override fun engineGetKey(alias: String, password: CharArray?): Key = made

        override fun engineContainsAlias(alias: String) = true

        override fun engineIsKeyEntry(alias: String) = true

        override fun engineIsCertificateEntry(alias: String) = false

        override fun engineAliases(): Enumeration<String> = Collections.emptyEnumeration()

        override fun engineSize() = 1

        override fun engineLoad(stream: InputStream?, password: CharArray?) = Unit

        override fun engineStore(stream: OutputStream?, password: CharArray?) = Unit

        override fun engineDeleteEntry(alias: String) = Unit

        override fun engineGetCreationDate(alias: String): Date? = null

        override fun engineGetCertificate(alias: String): Certificate? = null

        override fun engineGetCertificateChain(alias: String): Array<Certificate>? = null

        override fun engineGetCertificateAlias(certificate: Certificate?): String? = null

        override fun engineSetKeyEntry(alias: String, key: Key?, password: CharArray?, chain: Array<out Certificate>?) = Unit

        override fun engineSetKeyEntry(alias: String, key: ByteArray?, chain: Array<out Certificate>?) = Unit

        override fun engineSetCertificateEntry(alias: String, certificate: Certificate?) = Unit
    }

    private companion object {
        val made = SecretKeySpec(ByteArray(32) { 1 }, "AES")
    }
}
