package works.windmill.core

// The Rust library, brought in once. JNA, through which Kotlin calls it, can wait for itself without end where two threads
// begin with it at the same time, so whoever may be the first to call comes through here.
object Library {
    private val loaded by lazy { uniffiEnsureInitialized() }

    fun load() = loaded
}
