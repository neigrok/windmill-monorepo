package works.windmill.core

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class DeviceTest {
    @get:Rule
    val phone = TemporaryFolder()

    @Test
    fun `a device over new stores finds nothing to do`() {
        val turn = device(phone.newFolder("backed_up"), phone.newFolder("left_out")).use(Device::step)

        assertEquals(Turn(reports = emptyList()), turn)
    }

    @Test
    fun `a store that does not open is told by a word of ours`() {
        val folder = phone.newFolder("no_folder").resolve("missing")

        val failed = assertThrows(FailedCall.NotOpened::class.java) { device(folder, folder) }

        assertEquals(Report("device.new", Cause.Failure("store.failed", CANNOT_OPEN)), failed.report)
    }

    private fun device(backedUp: File, leftOut: File): Device = Device(backedUp.path, leftOut.path, isPresent = true)

    private companion object {
        // SQLITE_CANTOPEN.
        const val CANNOT_OPEN = 14
    }
}
