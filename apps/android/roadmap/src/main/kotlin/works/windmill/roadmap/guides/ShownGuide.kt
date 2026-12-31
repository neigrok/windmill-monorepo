package works.windmill.roadmap.guides

import androidx.annotation.StringRes
import works.windmill.roadmap.OpenGuide
import works.windmill.roadmap.R
import works.windmill.roadmap.RoadmapPages
import works.windmill.roadmap.kept.GuideAbove
import works.windmill.roadmap.kept.OpenRoadmap
import works.windmill.roadmap.kept.RoadmapAbout
import works.windmill.roadmap.kept.RoadmapChange
import works.windmill.roadmap.kept.RoadmapWork
import works.windmill.roadmap.kept.Typed

// The guide that a page shows and changes, whatever it is of.
interface ShownGuide {
    val text: String

    // Those that hold here too, and are changed where they stand.
    val above: List<GuideAbove>

    // Where it is read and by whom, if that is to be said.
    @get:StringRes
    val readers: Int?

    // What is written over it, until that is saved or let go.
    val draft: Typed?

    // Why what is written can only be copied, once whatever the guide is of was deleted elsewhere.
    @get:StringRes
    val goneSays: Int?

    fun write(words: Typed)

    fun save(words: Typed, onEnd: (isMade: Boolean) -> Unit)

    fun closeDraft()

    fun close()
}

// Of whoever is signed out it lies on the phone alone, and nobody else reads it.
class RoadmapGuide(
    private val roadmap: OpenRoadmap,
    private val about: RoadmapAbout,
    private val work: RoadmapWork,
    private val pages: RoadmapPages,
    private val isSignedIn: Boolean,
) : ShownGuide {
    override val text get() = about.guide
    override val above get() = about.above
    override val readers get() = if (isSignedIn) R.string.roadmap_guide_readers else null
    override val draft get() = pages.open.about?.guide
    override val goneSays get() = null

    override fun write(words: Typed) = pages.writeGuide(words)

    override fun save(words: Typed, onEnd: (isMade: Boolean) -> Unit) =
        work.change(roadmap.id, RoadmapChange.WriteGuide(words), onEnd)

    override fun closeDraft() = pages.closeGuideDraft()

    override fun close() = pages.closeAboutPage()
}

// What was being written of a roadmap that has gone elsewhere since. It can only be copied, and let go.
class LostGuide(override val draft: Typed, private val pages: RoadmapPages) : ShownGuide {
    override val text get() = draft.over
    override val above get() = emptyList<GuideAbove>()
    override val readers get() = null
    override val goneSays get() = R.string.roadmap_gone_copy_words

    override fun write(words: Typed) = pages.writeLostGuide(words)

    override fun save(words: Typed, onEnd: (isMade: Boolean) -> Unit) = onEnd(false)

    override fun closeDraft() = pages.closeLostGuide()

    override fun close() = pages.closeLostGuide()
}

// `stands` is the guide as it was last read. There is none for an app that was ended and comes back once the folder is gone.
class FolderGuide(
    private val open: OpenGuide,
    private val stands: String?,
    private val work: RoadmapWork,
    private val pages: RoadmapPages,
) : ShownGuide {
    override val text get() = stands ?: open.draft?.over.orEmpty()
    override val above get() = emptyList<GuideAbove>()
    override val readers get() = if (open.isGone) null else R.string.folder_guide_readers
    override val draft get() = open.draft
    override val goneSays get() = if (open.isGone) R.string.folder_gone_copy_words else null

    override fun write(words: Typed) = pages.writeFolderGuide(words)

    override fun save(words: Typed, onEnd: (isMade: Boolean) -> Unit) = work.writeGuide(open.folder, words, onEnd)

    override fun closeDraft() = pages.closeFolderGuideDraft()

    override fun close() = pages.closeFolderGuide()
}
