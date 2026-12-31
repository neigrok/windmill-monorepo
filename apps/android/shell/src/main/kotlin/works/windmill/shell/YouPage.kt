package works.windmill.shell

import androidx.annotation.StringRes
import androidx.compose.foundation.background
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.core.AiAnswers
import works.windmill.core.GymHoldingKind
import works.windmill.core.PhoneHoldings
import works.windmill.design.R as Design
import works.windmill.design.acts.ButtonSize
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuChoice
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText
import works.windmill.design.words.number

// How light a person wants the app to be. The rooms keep their own colours in each.
enum class Appearance(@StringRes internal val words: Int) {
    Light(R.string.light),
    Dark(R.string.dark),
    System(R.string.system);

    val dark: Boolean
        @Composable get() = when (this) {
            Light -> false
            Dark -> true
            System -> isSystemInDarkTheme()
        }
}

// Whose rooms these are. `holdings` counts what this phone alone holds, and is none until that is counted. There is a way to
// sign in once the app has one.
sealed interface Owner {
    class Phone(val holdings: PhoneHoldings? = null, val doors: SignInDoors? = null) : Owner

    // `isBackedUp` is none until that is known.
    class Person(
        val name: String,
        val email: String,
        val isBackedUp: Boolean?,
        val onAccount: () -> Unit,
        val paused: Paused? = null,
    ) : Owner
}

// Nothing of the person's is sent or taken until they sign in again.
class Paused(val onSignInAgain: () -> Unit)

// Why a sign-in stands before its end. The server did not answer, serves a newer app alone, or does not know the person
// any more, or the phone could not read its own files.
enum class SignInStand(@StringRes internal val words: Int) {
    NoConnection(R.string.sign_in_needs_connection_work),
    NoAnswer(R.string.sign_in_not_now),
    NewerAppAlone(R.string.update_finishes_sign_in),
    Refused(R.string.sign_in_not_now),
    Unread(R.string.account_unread),
}

// A sign-in that is not whole yet, and what its person can do about it.
class UnfinishedSignIn(
    val stand: SignInStand,
    val isUnderWay: Boolean,
    val onTryAgain: () -> Unit,
    val onSignInAgain: () -> Unit,
    val onCancel: () -> Unit,
)

// The way to the services that Coach, Talk and Echoes may work with, and which of the three do.
class AiServicesDoor(val answers: AiAnswers?, val onOpen: () -> Unit)

// What is the person's and belongs to no room. A row comes with the step that gives it something to do.
@Composable
fun YouPage(
    appearance: Appearance,
    onAppearance: (Appearance) -> Unit,
    onAbout: () -> Unit,
    onBack: () -> Unit,
    owner: Owner = Owner.Phone(),
    isOffline: Boolean = false,
    unfinished: UnfinishedSignIn? = null,
    aiServices: AiServicesDoor? = null,
    plan: PlanDoor? = null,
    onUpdate: (() -> Unit)? = null,
    blocked: BlockedDoor? = null,
) {
    Scaffold(topBar = { TopBar(stringResource(R.string.you), lead = { BackButton(onBack) }) }) { bars ->
        Column(
            Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(bars)
                .padding(start = Space.side, top = Space.close, end = Space.side, bottom = Space.group)
                .wrapContentWidth()
                .widthIn(max = ColumnWidth)
                .fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(Space.group),
        ) {
            unfinished?.let { FinishSigningIn(it) }
            when (owner) {
                is Owner.Phone -> {
                    ThisPhone(owner, isOffline)
                    onUpdate?.let { GetUpdate(RowPlace.Alone, it) }
                }
                is Owner.Person -> Person(owner, plan, onUpdate)
            }

            Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
                AppearanceRow(appearance, onAppearance)
                aiServices?.let {
                    ListRow(
                        RowWords(stringResource(R.string.ai_services), second = it.answers.named()),
                        voice = RowVoice.Body,
                        place = RowPlace.Middle,
                        acts = RowActs(it.onOpen),
                    )
                }
                blocked?.let {
                    ListRow(
                        RowWords(stringResource(R.string.blocked_people), meta = number(it.count)),
                        voice = RowVoice.Body,
                        place = RowPlace.Middle,
                        acts = RowActs(it.onOpen),
                    )
                }
                ListRow(
                    RowWords(stringResource(R.string.about_windmill)),
                    voice = RowVoice.Body,
                    place = RowPlace.Bottom,
                    acts = RowActs(onAbout),
                )
            }
        }
    }
}

// One that waits for a newer app has nothing to try, and one whose person is not known any more begins anew.
@Composable
private fun FinishSigningIn(unfinished: UnfinishedSignIn) {
    val stand = unfinished.stand
    val said = if (unfinished.isUnderWay) R.string.signing_in else stand.words
    val again = when (stand) {
        SignInStand.NoConnection, SignInStand.NoAnswer, SignInStand.Unread -> Design.string.try_again to unfinished.onTryAgain
        SignInStand.Refused -> R.string.sign_in_again to unfinished.onSignInAgain
        SignInStand.NewerAppAlone -> null
    }

    Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
        SectionHead(stringResource(R.string.finish_signing_in), voice = HeadVoice.Quiet)
        ListRow(RowPlace.Top) {
            Text(
                stringResource(said),
                Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
        if (again != null && !unfinished.isUnderWay) {
            ActRow(again.first, MaterialTheme.colorScheme.primary, RowPlace.Middle, again.second)
        }
        ActRow(R.string.cancel_sign_in, MaterialTheme.colorScheme.error, RowPlace.Bottom, unfinished.onCancel)
    }
}

@Composable
internal fun ActRow(@StringRes words: Int, ink: Color, place: RowPlace, onTap: () -> Unit, trail: (@Composable () -> Unit)? = null) {
    ListRow(place, acts = RowActs(onTap), trail = trail) {
        Text(stringResource(words), color = ink, style = MaterialTheme.typography.bodyLarge)
    }
}

// Some have no name at the server, and are known by their address alone. In large text the portrait goes, and the words
// have the whole width.
@Composable
private fun Person(person: Owner.Person, plan: PlanDoor?, onUpdate: (() -> Unit)?) {
    val name = person.name.ifBlank { person.email }
    val standing = when {
        person.paused != null || onUpdate != null -> R.string.syncing_paused
        person.isBackedUp == null -> null
        person.isBackedUp -> R.string.backed_up
        else -> R.string.not_backed_up_yet
    }

    val isAlone = person.paused == null && onUpdate == null && plan == null
    val abovePlan = if (plan == null) RowPlace.Bottom else RowPlace.Middle

    Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
        ListRow(
            RowWords(name, second = standing?.let { stringResource(it) }),
            place = if (isAlone) RowPlace.Alone else RowPlace.Top,
            acts = RowActs(person.onAccount),
            lead = if (largeText) null else ({ Portrait(name) }),
        )
        person.paused?.let {
            val place = if (onUpdate == null) abovePlan else RowPlace.Middle
            ActRow(R.string.sign_in_again, MaterialTheme.colorScheme.primary, place, it.onSignInAgain)
        }
        onUpdate?.let { GetUpdate(abovePlan, it) }
        plan?.let { PlanRow(it, RowPlace.Bottom) }
    }
}

// It leads out of the app.
@Composable
private fun GetUpdate(place: RowPlace, onUpdate: () -> Unit) {
    val ink = MaterialTheme.colorScheme.primary

    ActRow(R.string.get_update, ink, place, onUpdate) {
        Icon(painterResource(Design.drawable.arrow_outward), contentDescription = null, tint = ink)
    }
}

// Nobody's picture is kept, so their first letter stands for it.
@Composable
private fun Portrait(name: String) {
    Box(
        Modifier
            .padding(end = Space.line)
            .size(48.dp)
            .background(MaterialTheme.colorScheme.primary, CircleShape)
            .clearAndSetSemantics { },
        Alignment.Center,
    ) {
        Text(name.take(1).uppercase(), color = MaterialTheme.colorScheme.onPrimary, style = MaterialTheme.typography.titleLargeEmphasized)
    }
}

// The rooms are the phone's as long as nobody has signed in. In large text its picture goes, and the words have the
// whole width.
@Composable
private fun ThisPhone(phone: Owner.Phone, isOffline: Boolean) {
    val doors = phone.doors

    Column(verticalArrangement = Arrangement.spacedBy(Space.close)) {
        Surface(shape = MaterialTheme.shapes.large, color = MaterialTheme.colorScheme.surfaceContainerLow) {
            Column(Modifier.padding(horizontal = Space.side, vertical = Space.line), Arrangement.spacedBy(Space.close)) {
                PhoneItself(phone.holdings?.let { counted(it) })
                if (doors != null) Doors(doors, ButtonSize.Small, isOffline)
            }
        }
        if (doors != null) UnderDoors(doors, isOffline, Modifier.padding(horizontal = Space.side))
    }
}

// *3 pages, 1 workout, 1 roadmap*: one count for each room that holds something, and none where none does.
@Composable
private fun counted(holdings: PhoneHoldings): String? {
    val gym = holdings.gym?.let { held ->
        val words = when (held.kind) {
            GymHoldingKind.WORKOUTS -> R.plurals.held_workouts
            GymHoldingKind.ROUTINES -> R.plurals.held_routines
            GymHoldingKind.WEIGH_INS -> R.plurals.held_weigh_ins
            GymHoldingKind.NOTES -> R.plurals.held_notes
            GymHoldingKind.OWN_MOVEMENTS -> R.plurals.count_of_custom_movements
        }
        held.count to words
    }
    val rooms = listOfNotNull(holdings.pages to R.plurals.count_of_pages, gym, holdings.roadmaps to R.plurals.held_roadmaps)
    // No line ends between a number and what it counts.
    val counts = rooms.filter { (count, _) -> count > 0u }.map { (count, words) ->
        pluralStringResource(words, count.toInt(), number(count.toInt())).replaceFirst(' ', '\u00A0')
    }

    var counted = counts.firstOrNull() ?: return null
    for (next in counts.drop(1)) counted = stringResource(R.string.list_so_far, counted, next)
    return counted
}

@Composable
private fun PhoneItself(holds: String?) {
    val tablet = LocalConfiguration.current.smallestScreenWidthDp >= 600
    val picture = if (tablet) Design.drawable.tablet_android else Design.drawable.smartphone

    Row(
        Modifier
            .fillMaxWidth()
            .semantics(mergeDescendants = true) { }
            .heightIn(min = 48.dp),
        horizontalArrangement = Arrangement.spacedBy(Space.side),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (!largeText) {
            Box(Modifier.size(48.dp), Alignment.Center) {
                Icon(
                    painterResource(picture),
                    contentDescription = null,
                    Modifier.size(40.dp),
                    tint = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }

        Column {
            Text(
                stringResource(if (holds == null) R.string.not_signed_in else R.string.only_on_this_phone),
                color = MaterialTheme.colorScheme.onSurface,
                style = MaterialTheme.typography.titleMedium,
            )
            holds?.let {
                Text(
                    it,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodyMedium,
                )
            }
        }
    }
}

@Composable
private fun AppearanceRow(appearance: Appearance, onAppearance: (Appearance) -> Unit) {
    var open by rememberSaveable { mutableStateOf(false) }

    Box {
        ListRow(
            RowWords(stringResource(R.string.appearance), second = stringResource(appearance.words)),
            voice = RowVoice.Body,
            place = RowPlace.Top,
            acts = RowActs(onTap = { open = true }),
            trail = {
                Icon(painterResource(Design.drawable.unfold_more), contentDescription = null, Modifier.size(20.dp))
            },
        )

        Box(Modifier.align(Alignment.BottomEnd).padding(end = Space.close, bottom = Space.hair)) {
            Menu(open, onDismiss = { open = false }, Modifier.widthIn(min = 160.dp), atEnd = true) {
                for (choice in Appearance.entries) {
                    MenuChoice(
                        stringResource(choice.words),
                        chosen = choice == appearance,
                        onClick = {
                            open = false
                            onAppearance(choice)
                        },
                    )
                }
            }
        }
    }
}
