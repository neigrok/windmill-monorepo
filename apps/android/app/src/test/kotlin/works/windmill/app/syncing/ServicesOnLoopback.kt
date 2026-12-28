package works.windmill.app.syncing

import java.io.Closeable
import java.io.File
import java.net.URI

// The services in a process of their own, which ends with this one. The stores of each phone are signed in there first.
class ServicesOnLoopback(phones: List<File>) : Closeable {
    private val process = ProcessBuilder(listOf(System.getProperty("windmill.services")) + phones.map(File::getPath))
        .redirectError(ProcessBuilder.Redirect.INHERIT)
        .start()
    val origin = "http://127.0.0.1:${process.inputStream.bufferedReader().readLine()}"

    fun records(product: String): List<String> = URI("$origin/$product/records").toURL().readText().lines()

    override fun close() = process.outputStream.close()
}
