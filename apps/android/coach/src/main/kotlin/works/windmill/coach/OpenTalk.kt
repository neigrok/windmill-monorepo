package works.windmill.coach

import kotlinx.serialization.Serializable
import works.windmill.design.over.ReportTrouble

// So many messages are shown at first, and so many more each time that a reader comes near the oldest of them.
private const val MESSAGES_AT_ONCE = 16

// The conversation in sight and what lies over it. Android keeps it for an app it has ended, by these names.
@Serializable
data class OpenTalk(
    // None is a conversation that has not begun.
    val conversation: String? = null,
    val messages: Int = MESSAGES_AT_ONCE,
    val isHistory: Boolean = false,

    // The answer whose steps are shown, the one whose words can be selected, and a picture that fills the screen.
    val steps: String? = null,
    val selecting: String? = null,
    val photo: String? = null,

    // What the person came for, until the page has seen to it once.
    val purpose: Purpose? = null,

    // What another page has given the person to ask, until it stands in the field.
    val brought: BroughtWords? = null,

    // The conversation that is asked about before it is deleted.
    val deleting: String? = null,

    // The answer that is reported, and why it did not come through the last time.
    val report: OpenReport? = null,
) {
    // Whether a page of its own lies over the conversation.
    val isUnderPage get() = isHistory || photo != null

    // Where the question of a new chat has gone. Whoever went on to another conversation stays there.
    fun begun(id: String) = if (conversation == null) copy(conversation = id, messages = MESSAGES_AT_ONCE) else this

    // The conversation in sight is no longer there. What was read of it closes with it, and what lies over it stays.
    fun dropped() = OpenTalk(isHistory = isHistory, deleting = deleting?.takeIf { it != conversation })

    fun withOlder() = copy(messages = messages + MESSAGES_AT_ONCE)

    fun withHistory() = copy(isHistory = true, selecting = null)

    // It came through, or it did not. Whoever closed it, or reports another answer by now, is left alone.
    fun reported(answer: String, trouble: ReportTrouble?) =
        if (report?.answer == answer) copy(report = trouble?.let { OpenReport(answer, it) }) else this

    // One page at a time, from the top.
    fun back() = if (photo != null) copy(photo = null) else copy(isHistory = false)

    companion object {
        // An old conversation is opened to be read, and a new one to be written.
        fun opened(conversation: String?) =
            OpenTalk(conversation, purpose = if (conversation == null) Purpose.Write else Purpose.Read)
    }
}

// Whoever writes has the keyboard, and whoever reads begins at Coach's last answer.
enum class Purpose { Write, Read }

// Words that a page brings to Coach. Those that `areAsked` are sent as they come into an empty field.
@Serializable
data class BroughtWords(val words: String, val areAsked: Boolean)

@Serializable
data class OpenReport(val answer: String, val trouble: ReportTrouble? = null)

// The pages of a room with Coach, as far as a conversation needs them.
interface TalkPages {
    val talk: OpenTalk

    fun turn(change: OpenTalk.() -> OpenTalk)

    // Another conversation in the place of the one in sight, or a new one where none is named.
    fun show(conversation: String?)

    // The question that was typed in a field of a new chat has begun a conversation. Whoever went on elsewhere stays there.
    fun begun(field: FieldKey, conversation: String)
}
