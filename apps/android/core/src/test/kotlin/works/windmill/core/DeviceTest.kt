package works.windmill.core

import org.junit.Assert.assertEquals
import org.junit.Test

class DeviceTest {
    @Test
    fun `a device that holds no store finds nothing to do`() {
        val turn = Device().use(Device::step)

        assertEquals(Turn(reports = emptyList()), turn)
    }
}
