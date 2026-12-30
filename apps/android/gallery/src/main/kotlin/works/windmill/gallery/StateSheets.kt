package works.windmill.gallery

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.height
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import works.windmill.design.R
import works.windmill.design.acts.Button
import works.windmill.design.state.LoadingPage
import works.windmill.design.state.StatePage
import works.windmill.design.state.StateSymbol

internal val stateSheets = listOf(
    Sheet("State") {
        Column {
            StatePage(R.drawable.flag, "No roadmaps yet") { Button("New roadmap", {}) }
            StatePage(StateSymbol.Unread, "Couldn’t read this page", words = "Its words are saved on this phone.") {
                Button("Try again", {})
            }
            StatePage(StateSymbol.Offline, "No connection", words = "This needs one.")
        }
    },
    Sheet("Loading") { LoadingPage(Modifier.height(160.dp)) },
)
