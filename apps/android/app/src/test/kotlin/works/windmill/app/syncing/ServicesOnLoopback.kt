package works.windmill.app.syncing

import java.io.Closeable
import java.io.File
import java.net.URI
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit

// The services in a process of their own, which ends with this one. The stores of each phone are signed in there first.
class ServicesOnLoopback(phones: List<File>) : Closeable {
    private val process = ProcessBuilder(listOf(System.getProperty("windmill.services")) + phones.map(File::getPath))
        .redirectError(ProcessBuilder.Redirect.INHERIT)
        .start()
    private val port = CompletableFuture.supplyAsync { process.inputStream.bufferedReader().readLine() }
    val origin = "http://127.0.0.1:${port.get(30, TimeUnit.SECONDS)}"

    fun records(product: String): List<String> {
        val connection = URI("$origin/$product/records").toURL().openConnection()
        connection.connectTimeout = 10_000
        connection.readTimeout = 10_000

        return connection.getInputStream().bufferedReader().readText().lines()
    }

    override fun close() = process.outputStream.close()
}
