package works.windmill.roadmap.kept

// Why a change stands in no roadmap.
enum class AsideReason { RoadmapDeleted, RoadmapFull, AccessEnded, NoteTooLong, StepDeleted }

// What the person had done with it.
enum class AsideDeed {
    NewStep,
    StepEdited,
    NewKind,
    KindEdited,
    RoadmapRenamed,
    GuideEdited,
    NewSubtask,
    SubtaskEdited,
    NewLink,
    LinkEdited,
    NoteEdited,
}

// `words` is every word of it, as Copy gives them back.
data class AsideChange(val id: String, val title: String, val deed: AsideDeed, val words: String)

// The changes of one roadmap that have one reason. None names it where the roadmap was not read since the app started, and
// one that never had a name has an empty one.
data class AsideGroup(val roadmap: String?, val reason: AsideReason, val changes: List<AsideChange>)
