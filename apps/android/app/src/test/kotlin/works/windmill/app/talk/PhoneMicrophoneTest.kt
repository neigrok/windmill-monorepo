package works.windmill.app.talk

import android.Manifest.permission.RECORD_AUDIO
import android.app.Application
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.media.AudioRecord
import android.media.AudioRecordingConfiguration
import android.media.MediaRecorder.AudioSource
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.Implementation
import org.robolectric.annotation.Implements
import org.robolectric.shadow.api.Shadow
import org.robolectric.shadows.AudioDeviceInfoBuilder
import org.robolectric.shadows.ShadowAudioManager
import org.robolectric.shadows.ShadowAudioRecord
import org.robolectric.util.ReflectionHelpers
import works.windmill.system.MicrophoneEnd
import works.windmill.system.PhoneMicrophone

@RunWith(RobolectricTestRunner::class)
@Config(application = Application::class)
class PhoneMicrophoneTest {
    private val app = RuntimeEnvironment.getApplication()
    private val audio = app.getSystemService(AudioManager::class.java)
    private val microphone = PhoneMicrophone(app)
    private val heard = mutableListOf<String>()

    // Every sound says which it is with each of its bytes, and comes in two pieces.
    private inner class Room(private val lasts: Int = Int.MAX_VALUE) : ShadowAudioRecord.AudioRecordSource {
        private var given = 0

        override fun readInByteArray(sound: ByteArray, from: Int, size: Int, waits: Boolean): Int {
            if (given == 2 * lasts) return AudioRecord.ERROR_DEAD_OBJECT

            val piece = minOf(size, 2_400)
            sound.fill((given / 2 + 1).toByte(), from, from + piece)
            given += 1
            return piece
        }
    }

    @After
    fun close() = ShadowAudioRecord.clearSource()

    private fun hear(sound: ByteArray) {
        heard += "${sound.size} of ${sound.distinct()}"
    }

    // A microphone that goes on where it is to end is waited for no longer than this.
    private fun played(test: suspend CoroutineScope.() -> Unit) = runBlocking { withTimeout(10_000) { test() } }

    // As Android tells of it where another app has the microphone, or it is off for every app. Our own recording has no number here.
    private fun mute(recording: Int = 0) {
        val muted = shadowOf(audio).createActiveRecordingConfiguration(recording, AudioSource.VOICE_RECOGNITION, app.packageName)
        ReflectionHelpers.setField(AudioRecordingConfiguration::class.java, muted, "mClientSilenced", true)
        shadowOf(audio).setActiveRecordingConfigurations(listOf(muted), false)
    }

    @Test
    fun `whether it is allowed is what the phone says`() {
        val before = microphone.isAllowed
        shadowOf(app).grantPermissions(RECORD_AUDIO)

        assertEquals(false to true, before to microphone.isAllowed)
    }

    @Test
    fun `each tenth of a second is given whole and in its order, until the microphone breaks`() = played {
        ShadowAudioRecord.setSource(Room(lasts = 3))
        val end = microphone.listen(::hear)

        assertEquals(listOf("4800 of [1]", "4800 of [2]", "4800 of [3]"), heard)
        assertEquals(MicrophoneEnd.Failed, end)
    }

    @Test
    fun `other apps are silent while it is open, and have the sound and the microphone again as nobody listens any more`() = played {
        val room = Room()
        val records = mutableSetOf<AudioRecord>()
        ShadowAudioRecord.setSourceProvider { record -> room.also { records += record } }
        val isHeard = CompletableDeferred<Unit>()
        val listening = launch {
            microphone.listen {
                isHeard.complete(Unit)
                awaitCancellation()
            }
        }
        isHeard.await()
        val asked = shadowOf(audio).lastAudioFocusRequest
        assertEquals(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_EXCLUSIVE, asked.durationHint)
        assertNull(shadowOf(audio).lastAbandonedAudioFocusRequest)
        assertEquals(AudioRecord.STATE_INITIALIZED, records.single().state)

        listening.cancelAndJoin()
        assertEquals(asked.audioFocusRequest, shadowOf(audio).lastAbandonedAudioFocusRequest)
        assertEquals(AudioRecord.STATE_UNINITIALIZED, records.single().state)
    }

    @Test
    fun `a call that goes on or a microphone that is off for every app lets nobody be heard`() = played {
        ShadowAudioRecord.setSource(Room())
        shadowOf(audio).setNextFocusRequestResponse(AudioManager.AUDIOFOCUS_REQUEST_FAILED)
        val inCall = microphone.listen(::hear)
        shadowOf(audio).setNextFocusRequestResponse(AudioManager.AUDIOFOCUS_REQUEST_GRANTED)
        mute()
        val off = microphone.listen(::hear)

        assertEquals(listOf(MicrophoneEnd.Failed, MicrophoneEnd.Failed), listOf(inCall, off))
        assertEquals(emptyList<String>(), heard)
    }

    @Test
    fun `an app that takes the microphone or the sound ends it, and one that is muted itself or only wants others lower does not`() = played {
        ShadowAudioRecord.setSource(Room())
        val taken = microphone.listen {
            hear(it)
            if (heard.size == 1) mute(recording = 7) else mute()
        }
        assertEquals(listOf("4800 of [1]", "4800 of [2]") to MicrophoneEnd.Taken, heard to taken)

        for (loss in listOf(AudioManager.AUDIOFOCUS_LOSS, AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)) {
            heard.clear()
            shadowOf(audio).setActiveRecordingConfigurations(emptyList(), false)
            ShadowAudioRecord.setSource(Room())
            val rung = microphone.listen {
                hear(it)
                val change = if (heard.size == 1) AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK else loss
                shadowOf(audio).lastAudioFocusRequest.listener.onAudioFocusChange(change)
            }
            assertEquals(listOf("4800 of [1]", "4800 of [2]") to MicrophoneEnd.Taken, heard to rung)
        }
    }

    @Test
    fun `whoever wears earbuds is heard by them, and they are let go of at the end`() = played {
        ShadowAudioRecord.setSource(Room(lasts = 1))
        val speaker = AudioDeviceInfoBuilder.newBuilder().setType(AudioDeviceInfo.TYPE_BUILTIN_SPEAKER).build()
        val earbuds = AudioDeviceInfoBuilder.newBuilder().setType(AudioDeviceInfo.TYPE_BLUETOOTH_SCO).build()
        shadowOf(audio).setAvailableCommunicationDevices(listOf(speaker, earbuds))

        var worn: AudioDeviceInfo? = null
        val listening = async { microphone.listen { worn = audio.communicationDevice } }
        listening.await()
        assertEquals(earbuds, worn)
        assertNull(audio.communicationDevice)
    }

    @Test
    @Config(shadows = [LostEarbuds::class])
    fun `whoever loses the earbuds they spoke into is not heard by the phone`() = played {
        val end = microphone.listen(::hear)

        assertEquals(listOf("4800 of [1]") to MicrophoneEnd.Gone, heard to end)
    }

    @Test
    @Config(shadows = [ContraryAudio::class])
    fun `earbuds that Android refuses, or does not take back, cost a take nothing`() = played {
        val contrary = Shadow.extract<ContraryAudio>(audio)
        val earbuds = AudioDeviceInfoBuilder.newBuilder().setType(AudioDeviceInfo.TYPE_BLUETOOTH_SCO).build()
        contrary.setAvailableCommunicationDevices(listOf(earbuds))

        ShadowAudioRecord.setSource(Room(lasts = 2))
        val refused = microphone.listen(::hear)
        assertEquals(listOf("4800 of [1]", "4800 of [2]") to MicrophoneEnd.Failed, heard to refused)
        assertEquals(listOf("earbuds"), contrary.asked)

        heard.clear()
        contrary.gives = true
        ShadowAudioRecord.setSource(Room(lasts = 2))
        val kept = microphone.listen(::hear)
        assertEquals(listOf("4800 of [1]", "4800 of [2]") to MicrophoneEnd.Failed, heard to kept)
        assertEquals(listOf("earbuds", "earbuds", "none"), contrary.asked)
        assertEquals(contrary.lastAudioFocusRequest.audioFocusRequest, contrary.lastAbandonedAudioFocusRequest)
    }
}

// Android 12 where earbuds are gone between its word that they are there and the choice of them, and a maker's own that takes none back.
@Implements(AudioManager::class)
class ContraryAudio : ShadowAudioManager() {
    var gives = false
    val asked = mutableListOf<String>()

    @Implementation
    public override fun setCommunicationDevice(device: AudioDeviceInfo): Boolean {
        asked += "earbuds"
        return gives || throw IllegalArgumentException("invalid portID 1")
    }

    @Implementation
    public override fun clearCommunicationDevice() {
        asked += "none"
        throw SecurityException("not for this app")
    }
}

// Earbuds hear the first tenth of a second and are gone. The phone's own microphone would hear one more, and then it breaks.
@Implements(AudioRecord::class)
class LostEarbuds {
    private var given = 0

    @Implementation
    fun native_start(event: Int, session: Int) = AudioRecord.SUCCESS

    @Implementation
    fun native_read_in_byte_array(sound: ByteArray, from: Int, size: Int, waits: Boolean): Int {
        if (given == 2) return AudioRecord.ERROR_DEAD_OBJECT

        given += 1
        sound.fill(given.toByte(), from, from + size)
        return size
    }

    @Implementation
    fun getRoutedDevice(): AudioDeviceInfo {
        val type = if (given == 1) AudioDeviceInfo.TYPE_BLUETOOTH_SCO else AudioDeviceInfo.TYPE_BUILTIN_MIC
        val device = AudioDeviceInfoBuilder.newBuilder().setType(type).build()
        val port = ReflectionHelpers.getField<Any>(device, "mPort")

        ReflectionHelpers.setField(ReflectionHelpers.getField<Any>(port, "mHandle"), "mId", given)
        return device
    }
}
