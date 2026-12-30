package works.windmill.core

// The Rust library, brought in once and by one thread. A call that begins while another thread brings it in would wait for a
// class of JNA's that waits for the call's own lock. So each call comes through here first: the build writes it into the
// generated Kotlin (build.gradle.kts), and nobody has to ask for it.
internal object Library {
    private val loaded by lazy { uniffiEnsureInitialized() }

    fun load() = loaded
}
