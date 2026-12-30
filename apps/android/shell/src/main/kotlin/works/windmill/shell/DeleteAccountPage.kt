package works.windmill.shell

import android.text.format.DateFormat
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.SizeTransform
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import kotlin.time.Duration.Companion.milliseconds
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.drop
import works.windmill.core.PlanCharge
import works.windmill.core.Shop
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.Field
import works.windmill.design.acts.IconButton
import works.windmill.design.acts.Progress
import works.windmill.design.acts.ProgressSize
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.over.Answer
import works.windmill.design.over.Dialog
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space
import works.windmill.design.theme.largeText

// What goes from this phone with the account and is nowhere else: `unsent` changes, and the file of a store that was
// broken, where one was set aside.
class GoesToo(val unsent: Int, val hasSetAside: Boolean)

// Why the account is not deleted, as its person is told.
enum class DeletionRefusal(@StringRes internal val words: Int) {
    NoAnswer(R.string.deletion_no_answer),
    NotNow(R.string.deletion_not_now),
    NewerAppAlone(R.string.update_to_delete),

    // Its session has ended, before anybody asked for the deletion.
    SignedOut(R.string.sign_in_to_delete),

    // Its session has ended, and the deletion may have come before that.
    Unconfirmed(R.string.deletion_unconfirmed),

    // The phone could not begin.
    NotBegun(R.string.deletion_not_begun),
}

// What the one button of the page does, by what stands in the way, and what follows as another address is typed.
class DeletionActs(
    val onType: () -> Unit,
    val onDelete: () -> Unit,
    val onTryAgain: () -> Unit,
    val onGetUpdate: () -> Unit,
    val onSignInAgain: () -> Unit,
)

// What a person reads before their account is deleted. They type its address to show that they mean it, and `confirms`
// says whether they did. Nothing of `goes` is known before the phone has counted it. Nothing is deleted before that, nor
// while the plan loads, so nobody deletes their account before they could read who goes on charging them.
@Composable
fun DeleteAccountPage(
    email: String,
    plan: KnownPlan,
    goes: GoesToo?,
    isUnderWay: Boolean,
    refusal: DeletionRefusal?,
    confirms: (typed: String) -> Boolean,
    acts: DeletionActs,
    onBack: () -> Unit,
) {
    val typed = rememberTextFieldState()
    val scroll = rememberScrollState()
    LaunchedEffect(typed) { snapshotFlow { typed.text.toString() }.drop(1).collect { acts.onType() } }

    Scaffold(
        Modifier.imePadding(),
        topBar = {
            TopBar(
                stringResource(R.string.delete_account),
                lead = { IconButton(Design.drawable.arrow_back, stringResource(Design.string.back), onBack, enabled = !isUnderWay) },
            )
        },
        bottomBar = {
            val isTold = goes != null && plan != KnownPlan.Loading
            DeletionFoot(isConfirmed = confirms(typed.text.toString()), isTold, isUnderWay, refusal, acts)
        },
    ) { bars ->
        Column(
            Modifier
                .fillMaxSize()
                .padding(bars)
                .fade(scroll)
                .verticalScroll(scroll)
                .wrapContentWidth()
                .widthIn(max = ColumnWidth)
                .fillMaxWidth()
                .padding(start = Space.side, top = Space.close, end = Space.side, bottom = Space.group),
        ) {
            Text(
                stringResource(R.string.delete_account_question),
                Modifier.padding(Space.close).semantics { heading() },
                color = MaterialTheme.colorScheme.onSurface,
                style = MaterialTheme.typography.headlineLarge,
            )
            WhatGoes(plan, goes, Modifier.padding(top = Space.side, bottom = Space.group))
            TypedEmail(typed, email, isResting = isUnderWay)
        }
    }
}

@Composable
private fun WhatGoes(plan: KnownPlan, goes: GoesToo?, modifier: Modifier) {
    val unsent = goes?.unsent ?: 0
    val sentences = listOfNotNull(
        Design.drawable.delete to stringResource(R.string.deletes_everywhere),
        Design.drawable.history to stringResource(R.string.deletion_can_be_undone),
        (Design.drawable.cloud_off to pluralStringResource(R.plurals.unsent_at_deletion, unsent, unsent.toString())).takeIf { unsent > 0 },
        (Design.drawable.warning to stringResource(R.string.set_aside_at_deletion)).takeIf { goes?.hasSetAside == true },
    )
    val shown = if (plan == KnownPlan.Loading && !isLate()) null else plan
    val above = shown?.let { sentences(it).size } ?: 0

    Column(modifier) {
        Charges(shown, below = sentences.size)
        Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
            sentences.forEachIndexed { index, (symbol, words) -> Sentence(symbol, words, RowPlace.at(above + index, above + sentences.size)) }
        }
    }
}

// Whether the plan has loaded for so long that its person is told. Nearly nobody has one, and the answer that says so mostly
// comes before that.
@Composable
internal fun isLate(): Boolean {
    var isLate by remember { mutableStateOf(false) }
    LaunchedEffect(Unit) {
        delay(500.milliseconds)
        isLate = true
    }

    return isLate
}

// Who goes on charging, above what goes. It comes after the page has opened, so the rows below it move aside for it and
// back, and whoever cannot see it is told.
@Composable
private fun Charges(plan: KnownPlan?, below: Int) {
    val motion = MaterialTheme.motionScheme

    AnimatedContent(
        plan,
        transitionSpec = {
            fadeIn(motion.defaultEffectsSpec()) togetherWith fadeOut(motion.fastEffectsSpec()) using
                SizeTransform { _, _ -> motion.defaultSpatialSpec() }
        },
        label = "charges",
    ) { shown ->
        val charges = shown?.let { sentences(it) }.orEmpty()
        val symbol = Design.drawable.credit_card.takeIf { shown != KnownPlan.Loading }

        Column(Modifier.fillMaxWidth()) {
            charges.forEachIndexed { index, words ->
                val told = Modifier.semantics { liveRegion = LiveRegionMode.Polite }
                Box(Modifier.padding(bottom = RowGap)) { Sentence(symbol, words, RowPlace.at(index, charges.size + below), told) }
            }
        }
    }
}

@Composable
private fun sentences(plan: KnownPlan): List<String> {
    val charge = when (plan) {
        KnownPlan.Loading -> return listOf(stringResource(R.string.loading_plan))
        KnownPlan.Unread, KnownPlan.NewerAppAlone -> null
        is KnownPlan.Read -> plan.charge
    }

    return when (charge) {
        null -> listOf(stringResource(R.string.unknown_plan_charges))
        PlanCharge.Nothing -> emptyList()
        is PlanCharge.GoesOn -> charge.shops.map { stringResource(it.charges) }
        is PlanCharge.RunsOut -> listOf(stringResource(charge.shop.chargesNoMore))
    }
}

// Each shop has a sentence of its own, since some of them say where to cancel.
@get:StringRes
private val Shop.charges: Int
    get() = when (this) {
        Shop.GOOGLE_PLAY -> R.string.google_play_charges
        Shop.APP_STORE -> R.string.apple_charges
        Shop.WEB -> R.string.web_charges
    }

@get:StringRes
private val Shop.chargesNoMore: Int
    get() = when (this) {
        Shop.GOOGLE_PLAY -> R.string.google_play_charges_no_more
        Shop.APP_STORE -> R.string.apple_charges_no_more
        Shop.WEB -> R.string.web_charges_no_more
    }

// The symbol stands beside the first line, or a ring where the words are still to come. In large text the words need its
// room.
@Composable
private fun Sentence(@DrawableRes symbol: Int?, words: String, place: RowPlace, modifier: Modifier = Modifier) {
    ListRow(place, padding = PaddingValues(horizontal = Space.side, vertical = Space.line)) {
        Row(horizontalArrangement = Arrangement.spacedBy(Space.side)) {
            when {
                largeText -> {}
                symbol == null -> Progress(ProgressSize.Line, colour = MaterialTheme.colorScheme.primary)
                else -> Icon(painterResource(symbol), contentDescription = null)
            }
            Text(
                words,
                modifier,
                color = if (symbol == null) MaterialTheme.colorScheme.onSurfaceVariant else Color.Unspecified,
                style = MaterialTheme.typography.bodyLarge,
            )
        }
    }
}

@Composable
private fun TypedEmail(typed: TextFieldState, email: String, isResting: Boolean) {
    Text(
        stringResource(R.string.type_email_to_confirm),
        Modifier.padding(start = Space.side, end = Space.side, bottom = Space.close),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyMedium,
    )
    Field(
        typed,
        stringResource(R.string.email),
        enabled = !isResting,
        keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, keyboardType = KeyboardType.Email, imeAction = ImeAction.Done),
    )
    Text(
        stringResource(R.string.signed_in_as, email),
        Modifier.padding(start = Space.side, top = Space.hair, end = Space.side),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodySmall,
    )
}

// Why the account is not deleted, over the one button. Where a newer app or a sign-in comes first the button deletes
// nothing, so it is not red and needs no address.
@Composable
private fun DeletionFoot(isConfirmed: Boolean, isTold: Boolean, isUnderWay: Boolean, refusal: DeletionRefusal?, acts: DeletionActs) = Foot {
    refusal?.let {
        Text(
            stringResource(it.words),
            Modifier
                .fillMaxWidth()
                .padding(start = Space.side, end = Space.side, bottom = Space.hair)
                .semantics { liveRegion = LiveRegionMode.Polite },
            color = MaterialTheme.colorScheme.error,
            textAlign = TextAlign.Center,
            style = MaterialTheme.typography.bodyMedium,
        )
    }

    when (refusal) {
        null -> RedButton(R.string.delete_account, isConfirmed && isTold, isUnderWay, acts.onDelete)
        DeletionRefusal.NoAnswer,
        DeletionRefusal.NotNow,
        DeletionRefusal.NotBegun,
        -> RedButton(Design.string.try_again, isConfirmed, isUnderWay, acts.onTryAgain)
        DeletionRefusal.NewerAppAlone ->
            Button(stringResource(R.string.get_update), acts.onGetUpdate, Modifier.fillMaxWidth(), style = ButtonStyle.Filled)
        DeletionRefusal.SignedOut, DeletionRefusal.Unconfirmed ->
            Button(stringResource(R.string.sign_in_again), acts.onSignInAgain, Modifier.fillMaxWidth(), style = ButtonStyle.Filled)
    }
}

@Composable
private fun RedButton(@StringRes words: Int, isReady: Boolean, isUnderWay: Boolean, act: () -> Unit) = Button(
    stringResource(if (isUnderWay) R.string.deleting else words),
    act,
    Modifier.fillMaxWidth(),
    style = ButtonStyle.FilledDanger,
    state = when {
        isUnderWay -> ButtonState.Working
        isReady -> ButtonState.Enabled
        else -> ButtonState.Disabled
    },
)

// Asked once more before the account goes.
@Composable
fun DeletionQuestion(onDelete: () -> Unit, onCancel: () -> Unit) = Dialog(
    title = stringResource(R.string.delete_account_now),
    yes = Answer(stringResource(R.string.delete_account), destroys = true, act = onDelete),
    onNo = onCancel,
    text = stringResource(R.string.deletion_takes),
    no = stringResource(R.string.cancel_deleting),
)

// The account is deleted, and before `until` a sign-in brings it back. Where the phone could not let go of it yet, its
// person tries that again and is not done.
@Composable
fun AccountDeletedPage(until: LocalDate, isStillHere: Boolean, isUnderWay: Boolean, onTryAgain: () -> Unit, onDone: () -> Unit) {
    val locale = LocalConfiguration.current.locales[0]
    val day = DateTimeFormatter.ofPattern(DateFormat.getBestDateTimePattern(locale, "MMMd"), locale).format(until)

    Scaffold(
        bottomBar = {
            Foot {
                when {
                    !isStillHere -> Button(stringResource(R.string.done), onDone, Modifier.fillMaxWidth(), style = ButtonStyle.Filled)
                    isUnderWay -> Button(stringResource(R.string.deleting), {}, Modifier.fillMaxWidth(), style = ButtonStyle.Filled, state = ButtonState.Working)
                    else -> Button(stringResource(Design.string.try_again), onTryAgain, Modifier.fillMaxWidth(), style = ButtonStyle.Filled)
                }
            }
        },
    ) { bars ->
        Box(Modifier.fillMaxSize().padding(bars), Alignment.Center) {
            Column(
                Modifier.verticalScroll(rememberScrollState()).widthIn(max = ColumnWidth).padding(Space.part),
                verticalArrangement = Arrangement.spacedBy(Space.hair),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Icon(
                    painterResource(Design.drawable.check_circle),
                    contentDescription = null,
                    Modifier.padding(bottom = Space.close).size(40.dp),
                    tint = MaterialTheme.colorScheme.primary,
                )
                Text(
                    stringResource(R.string.account_deleted),
                    Modifier.semantics {
                        heading()
                        liveRegion = LiveRegionMode.Polite
                    },
                    color = MaterialTheme.colorScheme.onSurface,
                    textAlign = TextAlign.Center,
                    style = MaterialTheme.typography.titleLargeEmphasized,
                )
                if (isStillHere) {
                    Text(
                        stringResource(R.string.deleted_still_here),
                        color = MaterialTheme.colorScheme.onSurface,
                        textAlign = TextAlign.Center,
                        style = MaterialTheme.typography.bodyLarge,
                    )
                }
                Text(
                    stringResource(R.string.back_until, day),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    textAlign = TextAlign.Center,
                    style = MaterialTheme.typography.bodyLarge,
                )
            }
        }
    }
}
