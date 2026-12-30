package works.windmill.app

import androidx.compose.runtime.Stable
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.saveable.Saver
import androidx.compose.runtime.snapshots.SnapshotStateList
import androidx.savedstate.SavedState
import androidx.savedstate.serialization.decodeFromSavedState
import androidx.savedstate.serialization.encodeToSavedState
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.builtins.ListSerializer
import works.windmill.shell.Room

// Whatever can stand on the screen. Its names are what Android keeps for an app it has ended.
@Serializable
sealed interface Page {
    @Serializable
    @SerialName("introduction")
    data object Introduction : Page

    @Serializable
    @SerialName("where-to-start")
    data object WhereToStart : Page

    // What the account holds comes to this phone, and leads into a room by itself.
    @Serializable
    @SerialName("bringing-back")
    data object BringingBack : Page

    @Serializable
    @SerialName("room")
    data class InRoom(val room: Room) : Page

    @Serializable
    @SerialName("you")
    data object You : Page

    @Serializable
    @SerialName("about-windmill")
    data object AboutWindmill : Page

    @Serializable
    @SerialName("email-address")
    data object EmailAddress : Page

    @Serializable
    @SerialName("account")
    data object Account : Page

    // What the account holds of Windmill One.
    @Serializable
    @SerialName("plan")
    data object Plan : Page

    @Serializable
    @SerialName("ai-services")
    data object AiServices : Page

    @Serializable
    @SerialName("blocked-people")
    data object BlockedPeople : Page

    @Serializable
    @SerialName("delete-account")
    data object DeleteAccount : Page

    // The account is deleted, and its person reads until when a sign-in brings it back.
    @Serializable
    @SerialName("account-deleted")
    data object AccountDeleted : Page

    // What a link leads to, over whatever stood there. Back from it leads to the app that the link was tapped in.
    @Serializable
    @SerialName("link")
    data class OfLink(val address: String, val isFromOtherApp: Boolean) : Page

    // The code that went to the address is typed here.
    @Serializable
    @SerialName("email-code")
    data class EmailCode(val address: String) : Page
}

// Whether an address is typed there and proved, on the way into an account.
val Page.isOfSignIn: Boolean
    get() = when (this) {
        Page.EmailAddress, is Page.EmailCode -> true
        Page.Introduction,
        Page.WhereToStart,
        Page.BringingBack,
        is Page.InRoom,
        is Page.OfLink,
        Page.You,
        Page.AboutWindmill,
        Page.Account,
        Page.Plan,
        Page.AiServices,
        Page.BlockedPeople,
        Page.DeleteAccount,
        Page.AccountDeleted,
        -> false
    }

// The pages one on another. At the foot stands a room, or the way in before one is chosen, and Back from it leaves the
// app.
@Stable
class Pages private constructor(private val stack: SnapshotStateList<Page>) {
    constructor(first: Page) : this(mutableStateListOf(first))

    val all: List<Page>
        get() = stack

    fun standAt(page: Page): Boolean = stack.toList() == listOf(page)

    // A second tap, while the first is still on its way, asks for what is there already.
    fun open(page: Page) {
        if (stack.last() != page) stack += page
    }

    // One link at a time. What it lies over stays as it was.
    fun open(link: Page.OfLink) {
        if (stack.last() == link) return

        stack.removeAll { it is Page.OfLink }
        stack += link
    }

    fun close(link: Page.OfLink) {
        stack.remove(link)
    }

    // Nothing of what stood before stays under it.
    fun replaceAll(page: Page) {
        if (stack.toList() == listOf(page)) return

        stack.clear()
        stack += page
    }

    fun back() {
        if (stack.size > 1) stack.removeAt(stack.lastIndex)
    }

    // The pages of the way in are done with, and what a person came from stands there again.
    fun leaveSignIn() {
        stack.removeAll(Page::isOfSignIn)
    }

    companion object {
        private val written = ListSerializer(Page.serializer())

        // What an older version of the app has kept may name a page that is gone. Then nothing is kept.
        val Saver = Saver<Pages, SavedState>(
            save = { pages -> encodeToSavedState(written, pages.all.toList()) },
            restore = { kept ->
                try {
                    val pages = decodeFromSavedState(written, kept)
                    Pages(mutableStateListOf(*pages.toTypedArray()))
                } catch (_: IllegalArgumentException) {
                    null
                }
            },
        )
    }
}
