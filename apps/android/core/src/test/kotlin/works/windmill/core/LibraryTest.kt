package works.windmill.core

import java.util.concurrent.CyclicBarrier
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Test

class LibraryTest {
    // One process after another: side by side they slow each other down, the two threads miss one another, and this passes
    // with nothing to keep them apart.
    @Test
    fun `a first call gets its answer while another thread brings the library in`() {
        val ends = List(3) { TwoFirstCalls.end() }

        assertEquals(List(3) { "both came back" }, ends)
    }
}

// The library is brought in once in a process, so each trial of its first calls is a process of its own.
object TwoFirstCalls {
    fun end(): String {
        val java = ProcessHandle.current().info().command().get()
        val library = "-Djna.library.path=${System.getProperty("jna.library.path")}"
        val calls = ProcessBuilder(java, library, "-cp", System.getProperty("java.class.path"), TwoFirstCalls::class.java.name)
            .redirectErrorStream(true)
            .start()

        if (calls.waitFor(20, TimeUnit.SECONDS)) {
            return calls.inputStream.bufferedReader().readText()
        }

        val stacks = ProcessBuilder("${java.removeSuffix("java")}jstack", "${calls.pid()}").start()
        val waiting = stacks.inputStream.bufferedReader().readText()
        calls.destroyForcibly()
        return waiting
    }

    @JvmStatic
    fun main(arguments: Array<String>) {
        val together = CyclicBarrier(2)
        val bringing = thread(name = "brings the library in") {
            together.await()
            Library.load()
        }

        together.await()
        ProbeCoach(System.getProperty("java.io.tmpdir"))
        bringing.join()
        print("both came back")
    }
}
