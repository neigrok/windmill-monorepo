package works.windmill.system

import android.Manifest.permission.RECORD_AUDIO
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager.PERMISSION_GRANTED
import android.media.AudioDeviceInfo
import android.media.AudioFocusRequest
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.MediaRecorder.AudioSource
import android.os.Build
import android.os.Handler
import android.os.Looper
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext

// The microphone as a person speaks into it, without what the system adds for calls and videos. While it is open other apps are silent, and none of them hears along.
class PhoneMicrophone(private val context: Context) : Microphone {
    override val isAllowed get() = context.checkSelfPermission(RECORD_AUDIO) == PERMISSION_GRANTED

    override suspend fun listen(onSound: suspend (ByteArray) -> Unit): MicrophoneEnd = withContext(Dispatchers.IO) {
        val audio = context.getSystemService(AudioManager::class.java)
        val silence = Silence(audio)
        if (!silence.begin()) return@withContext MicrophoneEnd.Failed

        val earbuds = Earbuds(audio)
        try {
            val record = open() ?: return@withContext MicrophoneEnd.Failed
            try {
                earbuds.begin()
                hear(record, audio, silence, onSound)
            } finally {
                record.release()
            }
        } finally {
            earbuds.end()
            silence.end()
        }
    }

    // Whether it is allowed was asked at the press. One that was taken back since does not open.
    @SuppressLint("MissingPermission")
    private fun open(): AudioRecord? {
        val format = AudioFormat.Builder()
            .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
            .setSampleRate(SAMPLES_A_SECOND)
            .setChannelMask(AudioFormat.CHANNEL_IN_MONO)
            .build()

        return try {
            AudioRecord.Builder()
                .setAudioSource(AudioSource.VOICE_RECOGNITION)
                .setAudioFormat(format)
                .setBufferSizeInBytes(BYTES_KEPT)
                .setPrivacySensitive(true)
                .build()
        } catch (_: UnsupportedOperationException) {
            null
        }
    }

    // One that another app holds, or that is off for every app, opens too and hears nothing. Android says so before the first sound is here.
    private suspend fun hear(record: AudioRecord, audio: AudioManager, silence: Silence, onSound: suspend (ByteArray) -> Unit): MicrophoneEnd {
        val source = SoundSource { audio.getDevices(AudioManager.GET_DEVICES_INPUTS).map(AudioDeviceInfo::getId) }
        var hasHeard = false

        record.startRecording()
        while (record.recordingState == AudioRecord.RECORDSTATE_RECORDING) {
            val sound = nextSound(record) ?: return MicrophoneEnd.Failed
            val isMuted = audio.activeRecordingConfigurations.any {
                it.clientAudioSessionId == record.audioSessionId && it.isClientSilenced
            }

            if (isMuted && !hasHeard) return MicrophoneEnd.Failed
            if (isMuted || silence.isBroken) return MicrophoneEnd.Taken
            if (source.isGone(record.routedDevice?.id)) return MicrophoneEnd.Gone

            onSound(sound)
            hasHeard = true
        }

        return MicrophoneEnd.Failed
    }

    // It holds no thread while it waits, so the microphone closes as soon as nobody listens any more.
    private suspend fun nextSound(record: AudioRecord): ByteArray? {
        val sound = ByteArray(BYTES_A_SOUND)
        var filled = 0

        while (filled < sound.size) {
            val read = record.read(sound, filled, sound.size - filled, AudioRecord.READ_NON_BLOCKING)
            if (read < 0) return null

            filled += read
            if (filled < sound.size) delay(LOOKS_AGAIN_AFTER)
        }

        return sound
    }

    private companion object {
        const val SAMPLES_A_SECOND = 24_000
        const val BYTES_A_SOUND = SAMPLES_A_SECOND / 10 * 2

        // Two seconds of it, for a reader who is late.
        const val BYTES_KEPT = 20 * BYTES_A_SOUND
        val LOOKS_AGAIN_AFTER = 20.milliseconds
    }
}

// Other apps make no sound while somebody speaks. One that does all the same, as a call or an alarm, breaks it for good.
private class Silence(private val audio: AudioManager) {
    @Volatile
    var isBroken = false
        private set

    private val request = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT_EXCLUSIVE)
        .setOnAudioFocusChangeListener(::heed, Handler(Looper.getMainLooper()))
        .build()

    fun begin() = audio.requestAudioFocus(request) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED

    fun end() {
        audio.abandonAudioFocusRequest(request)
    }

    private fun heed(change: Int) {
        if (change == AudioManager.AUDIOFOCUS_LOSS || change == AudioManager.AUDIOFOCUS_LOSS_TRANSIENT) isBroken = true
    }
}

// The earbuds that a person wears hear in place of the phone's own microphone. An Android before 12 opens them only to an app that may change the phone's sound.
// Android 12 throws where they are taken off as they are asked for, and a maker's own Android may throw anything. None of it is worth a take: the phone hears its person then.
private class Earbuds(private val audio: AudioManager) {
    private var areGiven = false

    fun begin() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) return

        areGiven = try {
            val worn = audio.availableCommunicationDevices.find {
                it.type == AudioDeviceInfo.TYPE_BLE_HEADSET || it.type == AudioDeviceInfo.TYPE_BLUETOOTH_SCO
            }
            worn != null && audio.setCommunicationDevice(worn)
        } catch (_: RuntimeException) {
            false
        }
    }

    fun end() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S || !areGiven) return

        try {
            audio.clearCommunicationDevice()
        } catch (_: RuntimeException) {
            // Android lets go of them by itself once the app has ended.
        }
    }
}

// Which of the phone's microphones hears, by Android's number for it. Whoever puts earbuds on goes on by those, and whoever loses what they spoke into is not heard by another.
internal class SoundSource(private val present: () -> List<Int>) {
    private var microphone: Int? = null

    // Android names none while it changes over.
    fun isGone(hears: Int?): Boolean {
        val before = microphone
        if (hears == null || hears == before) return false

        microphone = hears
        return before != null && before !in present()
    }
}
