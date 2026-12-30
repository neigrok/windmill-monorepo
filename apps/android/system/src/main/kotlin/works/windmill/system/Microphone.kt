package works.windmill.system

// Why a microphone gives nothing more, though nobody here has let it go.
enum class MicrophoneEnd {
    // Another app has it now, or the system.
    Taken,

    // The device it was on is gone.
    Gone,

    Failed,
}

interface Microphone {
    // Whether the person has let the app hear it.
    val isAllowed: Boolean

    // Gives each tenth of a second as it was heard: 24,000 samples a second of 16 bits each, the lower byte first. It is open for as long as this runs, and whoever stops it closes the microphone.
    suspend fun listen(onSound: suspend (ByteArray) -> Unit): MicrophoneEnd
}
