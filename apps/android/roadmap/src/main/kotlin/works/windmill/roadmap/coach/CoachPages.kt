package works.windmill.roadmap.coach

import kotlinx.serialization.Serializable
import works.windmill.coach.FieldKey
import works.windmill.coach.OpenTalk
import works.windmill.coach.TalkPages
import works.windmill.roadmap.RoadmapPages

// Coach over the pages of one roadmap, and the conversation in sight there.
@Serializable
data class OpenCoach(
    // None while nobody knows what the conversation is about.
    val about: FieldKey?,
    val talk: OpenTalk = OpenTalk(),

    // So many of the open steps lie beneath. The others were opened from the conversation and lie over it.
    val over: Int = 0,

    // The roadmap whose conversations the history shows alone.
    val only: String? = null,

    // The proposal of the conversation whose review stands over it, or the record of one that is applied.
    val review: String? = null,
) {
    val isUnderPage get() = review != null || talk.isUnderPage
}

// The conversation in sight, from the side of a page that may be on its way out.
internal class ChatPages(private val pages: RoadmapPages, open: OpenCoach?) : TalkPages {
    override val talk = open?.talk ?: OpenTalk()

    override fun turn(change: OpenTalk.() -> OpenTalk) = pages.turnChat(change)

    override fun show(conversation: String?) = pages.showChat(conversation)

    override fun begun(field: FieldKey, conversation: String) = pages.begun(field, conversation)
}
