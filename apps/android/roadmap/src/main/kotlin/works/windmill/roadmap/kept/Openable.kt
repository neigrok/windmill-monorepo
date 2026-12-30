package works.windmill.roadmap.kept

// A person's roadmaps as an outline, each followed by those that stand under it. It is frozen.
interface Openable {
    // Those that no folded one hides. Where words are looked for, those that go by them, each under the ones above it.
    suspend fun rows(words: String, unfolded: Set<String>): List<OpenableRow>

    // One of the person's own by its id, whatever it is folded under.
    suspend fun row(roadmap: String): OpenableRow?

    // The roadmaps that one stands under, the outermost first.
    suspend fun above(roadmap: String): List<String>
}

// `depth` is how many it stands under. One that is still on its way has no counts, and may have no title.
data class OpenableRow(
    val id: String,
    val title: String?,
    val counts: Counts?,
    val depth: Int = 0,
    val holdsOthers: Boolean = false,
    // Why no step of this roadmap may open it.
    val leadsBack: LeadsBack? = null,
    val isOnItsWay: Boolean = false,
)

// How a roadmap leads back to the one it would be opened from: it is that one, that one stands under it, or the steps of it
// open that one in the end.
enum class LeadsBack { This, Holds, Opens }
