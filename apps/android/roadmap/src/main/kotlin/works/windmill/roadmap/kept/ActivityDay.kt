package works.windmill.roadmap.kept

import java.time.Instant

// What happened on a day, or on all the days before yesterday, the latest first. A row tells of one moment, or of the many
// steps that were added together.
data class ActivityDay(val name: DayName, val rows: List<List<StepMoment>>)

enum class DayName { Today, Yesterday, Earlier }

// A step as it was added, or as it was completed.
data class StepMoment(val step: String, val title: String?, val hue: Hue, val isCompletion: Boolean, val at: Instant)
