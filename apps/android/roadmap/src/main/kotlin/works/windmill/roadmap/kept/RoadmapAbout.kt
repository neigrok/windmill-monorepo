package works.windmill.roadmap.kept

import kotlinx.serialization.Serializable

// What a roadmap says of itself beside its steps, as it stood at one moment.
data class RoadmapAbout(
    // It is named as the step is that owns it, and goes with it.
    val isOwned: Boolean = false,
    val guide: String = "",
    // The guides of the roadmaps above it hold here too, the nearest first.
    val above: List<GuideAbove> = emptyList(),
    val kinds: List<LegendKind> = emptyList(),
    // What one more kind would wear, or none where there is no room for it.
    val nextHue: Hue? = null,
    // The folders it can be moved to, by name, and the id of the one it is in. None of one that a step owns.
    val folders: List<Folder> = emptyList(),
    val folder: String? = null,
) {
    fun kind(key: KindKey): LegendKind? = kinds.find { if (key.id != null) it.id == key.id else it.kind.hue == key.hue }

    // What wears a hue, which no other kind can take then.
    fun wearer(hue: Hue): LegendKind? = kinds.find { it.kind.hue == hue }
}

data class GuideAbove(val title: String?, val text: String)

// A kind, or a hue that steps wear and no kind has claimed, which has no id.
data class LegendKind(
    val id: String?,
    val kind: Kind,
    val description: String = "",
    val steps: Int = 0,
    // Only a kind that no step wears can go.
    val isRemovable: Boolean = false,
) {
    val key get() = KindKey(id, kind.hue)
}

// By what a kind is found again: its id, or its hue until it has one.
@Serializable
data class KindKey(val id: String?, val hue: Hue)

// Who can see a roadmap, and with it all those that its steps own.
data class Sharing(
    // Where everybody can open it. None while only its owner can see it.
    val link: String? = null,
    // Whether the account was heard to hold that too. Until then the link does what it did before.
    val isHeard: Boolean = true,
    val hasSubtrees: Boolean = false,
)

// What a person changes of a roadmap at once.
sealed interface RoadmapChange {
    data class Rename(val title: String) : RoadmapChange

    // Into the folder with this id, or out of every one.
    data class File(val folder: String?) : RoadmapChange

    // To everybody who has its link, or to its owner alone.
    data class Share(val isPublic: Boolean) : RoadmapChange

    // An empty guide is none.
    data class WriteGuide(val words: Typed) : RoadmapChange

    // A kind of its own for a hue that nothing wears.
    data class MakeKind(val hue: Hue) : RoadmapChange

    // Words for a hue without a kind make one of it.
    data class NameKind(val kind: KindKey, val name: String) : RoadmapChange

    data class DescribeKind(val kind: KindKey, val description: String) : RoadmapChange

    // With all steps of it.
    data class RecolourKind(val kind: KindKey, val hue: Hue) : RoadmapChange

    data class DeleteKind(val id: String) : RoadmapChange
}

// A roadmap as a file, which a new one can be made of.
data class RoadmapFile(val name: String, val text: String)
