package works.windmill.roadmap.kept

import java.time.Instant

// A step of the person's own that met what another device did. It stands otherwise than they left it, which they are told once.
data class LandedStep(val step: String, val title: String?, val meeting: Meeting)

sealed interface Meeting {
    // The steps it was linked from were deleted elsewhere before that link came there. The others are the titles of those, and of
    // the steps that it follows now.
    data class Follows(
        val linkedFrom: List<String>,
        val removed: List<String?>,
        val followed: List<String?>,
        // None where another device made it.
        val madeAt: Instant?,
    ) : Meeting

    // It was changed here while it was deleted elsewhere, and so it stands again.
    data object CameBack : Meeting
}
