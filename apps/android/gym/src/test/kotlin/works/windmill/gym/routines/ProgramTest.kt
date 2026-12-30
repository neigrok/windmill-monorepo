package works.windmill.gym.routines

import java.time.Instant
import java.time.ZoneId
import org.junit.Assert.assertEquals
import org.junit.Test

class ProgramTest {
    // Late on an evening in Berlin and early the next morning are a day apart, though not a whole day has passed.
    @Test
    fun `days since a training turn at the midnight of the place`() {
        val berlin = ZoneId.of("Europe/Berlin")
        val now = Instant.parse("2027-01-16T06:00:00Z")
        val since = { startedAt: String -> LastTrained.DaysAgo.between(Instant.parse(startedAt), now, berlin).days }

        assertEquals(0, since("2027-01-15T23:30:00Z"))
        assertEquals(1, since("2027-01-15T22:30:00Z"))
        assertEquals(0, since("2027-01-17T06:00:00Z"))
    }
}
