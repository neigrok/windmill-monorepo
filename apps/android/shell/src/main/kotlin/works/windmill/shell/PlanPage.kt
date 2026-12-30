package works.windmill.shell

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.Crossfade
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
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalWindowInfo
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import java.time.Instant
import java.time.LocalDate
import works.windmill.core.AiAllowance
import works.windmill.core.Money
import works.windmill.core.PlanCharge
import works.windmill.core.PlanStanding
import works.windmill.core.PurchaseEnd
import works.windmill.core.SeenPlan
import works.windmill.core.Shop
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.Progress
import works.windmill.design.acts.ProgressSize
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.Foot
import works.windmill.design.bars.TopBar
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
import works.windmill.design.words.Dates
import works.windmill.design.words.price
import works.windmill.design.words.rememberDates

// What the phone knows of the plan of whoever is signed in, for every page that shows it.
sealed interface KnownPlan {
    data object Loading : KnownPlan

    // No answer came, so asking again may help.
    data object Unread : KnownPlan

    // An answer came, and a newer app alone can read it.
    data object NewerAppAlone : KnownPlan

    // `charge` is none where a shop may go on charging that a newer app alone knows, and `left` where the AI service did not
    // say. Days are told as they are from `today`.
    data class Read(val seen: SeenPlan, val charge: PlanCharge?, val left: AiAllowance?, val today: LocalDate) : KnownPlan
}

// The way to the plan from You.
class PlanDoor(val plan: KnownPlan, val onOpen: () -> Unit)

// What You says of it. Without Windmill One it is a plain row that names nothing that could be bought here.
private sealed interface PlanLine {
    data class Plain(val words: String?) : PlanLine

    data class Named(@StringRes val name: Int, val words: String, val needsPerson: Boolean = false) : PlanLine
}

@Composable
private fun line(plan: KnownPlan): PlanLine {
    val read = when (plan) {
        KnownPlan.Loading -> return PlanLine.Plain(null)
        KnownPlan.Unread, KnownPlan.NewerAppAlone -> return PlanLine.Plain(stringResource(R.string.could_not_load))
        is KnownPlan.Read -> plan
    }
    val on = PlanLine.Named(R.string.windmill_one_is_on, stringResource(R.string.windmill_one_gives))
    val paidTwice = PlanLine.Named(R.string.windmill_one, stringResource(R.string.you_pay_twice), needsPerson = true)

    return when (val standing = read.seen.standing) {
        PlanStanding.Free, is PlanStanding.Ended, is PlanStanding.Refunded -> PlanLine.Plain(stringResource(R.string.free))
        PlanStanding.Given -> on
        is PlanStanding.Renews -> if (read.seen.isPaidTwice) paidTwice else on
        is PlanStanding.Renewing ->
            if (read.seen.isPaidTwice) paidTwice else PlanLine.Named(R.string.windmill_one, stringResource(R.string.renewing))
        is PlanStanding.Ends -> {
            val dates = rememberDates(read.today)
            PlanLine.Named(R.string.windmill_one, stringResource(R.string.ends, dates.short(dates.day(standing.atMs))))
        }
        is PlanStanding.PaymentFails, is PlanStanding.OnHold ->
            PlanLine.Named(R.string.windmill_one, stringResource(R.string.payment_did_not_go_through), needsPerson = true)
        is PlanStanding.Paused -> PlanLine.Named(R.string.windmill_one, stringResource(R.string.paused))
        PlanStanding.NewerAppAlone -> PlanLine.Plain(stringResource(R.string.could_not_load))
    }
}

// It is as high in every state, so the rows under it stay where they are as the account answers. In large text the picture
// goes, and the words have the whole width.
@Composable
internal fun PlanRow(door: PlanDoor, place: RowPlace) = ListRow(
    place,
    acts = RowActs(door.onOpen),
    padding = PaddingValues(horizontal = Space.side, vertical = Space.line),
) {
    Crossfade(line(door.plan), Modifier.fillMaxWidth(), MaterialTheme.motionScheme.defaultEffectsSpec(), label = "plan") { shown ->
        Row(
            Modifier.fillMaxWidth().heightIn(min = 48.dp),
            horizontalArrangement = Arrangement.spacedBy(Space.side),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            when (shown) {
                is PlanLine.Plain -> Column {
                    Text(stringResource(R.string.plan), style = MaterialTheme.typography.bodyLarge)
                    shown.words?.let { QuietWords(it) }
                }
                is PlanLine.Named -> {
                    if (!largeText) Roundel(R.drawable.windmill_one, 48.dp, Modifier.padding(end = Space.line), rimWidth = 2.dp)
                    Column {
                        Text(stringResource(shown.name), style = MaterialTheme.typography.titleMedium)
                        if (shown.needsPerson) WaitingWords(shown.words) else QuietWords(shown.words)
                    }
                }
            }
        }
    }
}

@Composable
private fun QuietWords(words: String) =
    Text(words, color = MaterialTheme.colorScheme.onSurfaceVariant, style = MaterialTheme.typography.bodyMedium)

// What waits for the person has the ink of the name over it, and its symbol stands beside the first line.
@Composable
private fun WaitingWords(words: String) = Row(horizontalArrangement = Arrangement.spacedBy(Space.hair)) {
    val style = MaterialTheme.typography.bodyMedium
    val firstLine = with(LocalDensity.current) { style.lineHeight.toDp() }

    Box(Modifier.heightIn(min = firstLine), Alignment.Center) {
        Icon(painterResource(Design.drawable.error), contentDescription = null, Modifier.size(16.dp))
    }
    Text(words, style = style)
}

// What the account holds of Windmill One, and who bills it. It sells nothing.
@Composable
fun PlanPage(plan: KnownPlan, onTryAgain: () -> Unit, onBack: () -> Unit) {
    val name = when (line(plan)) {
        is PlanLine.Plain -> R.string.plan
        is PlanLine.Named -> R.string.windmill_one
    }
    val motion = MaterialTheme.motionScheme

    Scaffold(
        topBar = { TopBar(stringResource(name), lead = { BackButton(onBack) }) },
        bottomBar = {
            if (plan == KnownPlan.Unread) {
                Foot { Button(stringResource(Design.string.try_again), onTryAgain, Modifier.fillMaxWidth(), style = ButtonStyle.Filled) }
            }
        },
    ) { bars ->
        Column(
            Modifier
                .fillMaxSize()
                .verticalScroll(rememberScrollState())
                .padding(bars)
                .padding(start = Space.side, top = Space.close, end = Space.side, bottom = Space.group)
                .wrapContentWidth()
                .widthIn(max = ColumnWidth)
                .fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(Space.side),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            val isLow = LocalWindowInfo.current.containerDpSize.height <= 800.dp
            Roundel(R.drawable.windmill_one, if (isLow) 120.dp else 160.dp)

            AnimatedContent(
                plan,
                transitionSpec = {
                    fadeIn(motion.defaultEffectsSpec()) togetherWith fadeOut(motion.fastEffectsSpec()) using
                        SizeTransform { _, _ -> motion.defaultSpatialSpec() }
                },
                contentKey = { it::class },
                label = "plan",
            ) { shown ->
                when (shown) {
                    KnownPlan.Loading -> Loading()
                    KnownPlan.Unread -> Headline(stringResource(R.string.could_not_load_plan))
                    KnownPlan.NewerAppAlone -> Headline(stringResource(R.string.update_to_see_plan))
                    is KnownPlan.Read -> Standing(shown)
                }
            }
        }
    }
}

@Composable
private fun Loading() = Row(
    Modifier.fillMaxWidth().heightIn(min = 40.dp),
    horizontalArrangement = Arrangement.spacedBy(Space.line, Alignment.CenterHorizontally),
    verticalAlignment = Alignment.CenterVertically,
) {
    if (!isLate()) return@Row

    Progress(ProgressSize.Line, colour = MaterialTheme.colorScheme.primary)
    Text(
        stringResource(R.string.loading_plan),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyLarge,
    )
}

// It comes after the page has opened, so whoever cannot see it is told.
@Composable
private fun Headline(words: String) = Text(
    words,
    Modifier.fillMaxWidth().semantics {
        heading()
        liveRegion = LiveRegionMode.Polite
    },
    color = MaterialTheme.colorScheme.onSurface,
    textAlign = TextAlign.Center,
    style = MaterialTheme.typography.headlineLarge,
)

// What the page says of one purchase: a headline, what follows from it, the facts in their rows, and who `bills` it as long
// as it is not over.
private class Told(val headline: String, val sentence: String? = null, val facts: List<RowWords> = emptyList(), val bills: Shop? = null)

@Composable
private fun Standing(plan: KnownPlan.Read) {
    val told = told(plan.seen.standing, plan)
    if (plan.seen.standing == PlanStanding.NewerAppAlone) return Headline(told.headline)
    val others = plan.seen.others.map { told(it, plan) }

    Column(verticalArrangement = Arrangement.spacedBy(Space.group)) {
        Column(verticalArrangement = Arrangement.spacedBy(Space.close), horizontalAlignment = Alignment.CenterHorizontally) {
            Headline(told.headline)
            if (plan.seen.isTest && told.bills != null) TestPurchase()
            told.sentence?.let { Follows(it) }
        }

        if (plan.seen.isPaidTwice) Others(others, R.string.you_pay_twice, HeadVoice.Strong, R.string.cancel_one_of_two)
        Facts(told)
        if (!plan.seen.isPaidTwice) Others(others, R.string.other_subscriptions, HeadVoice.Quiet)
        if (line(plan) is PlanLine.Named) Gives()
    }
}

@Composable
private fun told(standing: PlanStanding, plan: KnownPlan.Read): Told {
    val dates = rememberDates(plan.today)
    val runsFree = plan.seen.runsFree
    val left = plan.left?.let { fact(R.string.ai_left, stringResource(R.string.left_of_all, price(it.remaining), price(it.limit))) }

    return when (standing) {
        PlanStanding.Free -> Told(stringResource(R.string.free), facts = listOfNotNull(left))
        PlanStanding.Given -> Told(stringResource(R.string.active), stringResource(R.string.nothing_is_charged), listOfNotNull(left))
        is PlanStanding.Renews -> Told(
            stringResource(R.string.active),
            facts = listOfNotNull(
                fact(R.string.renews, dates.withYear(dates.day(standing.atMs))),
                standing.price?.let { fact(R.string.next_charge, price(it)) },
                left,
            ),
            bills = standing.shop,
        )
        is PlanStanding.Renewing -> Told(
            stringResource(R.string.active),
            if (runsFree) stringResource(R.string.waits_for_renewal, stringResource(standing.shop.charger)) else null,
            listOfNotNull(
                fact(R.string.renews, stringResource(R.string.renewing)),
                standing.price?.let { fact(R.string.next_charge, price(it)) },
                if (runsFree) fact(R.string.ai_allowance, stringResource(R.string.free_until_renewed)) else left,
            ),
            standing.shop,
        )
        is PlanStanding.Ends -> Told(
            stringResource(R.string.ends, dates.short(dates.day(standing.atMs))),
            stringResource(R.string.renewal_is_off, stringResource(standing.shop.charger)),
            listOfNotNull(left),
            standing.shop,
        )
        is PlanStanding.PaymentFails -> Told(
            stringResource(R.string.payment_problem),
            if (runsFree) stringResource(R.string.retries_payment, stringResource(standing.shop.charger)) else null,
            listOfNotNull(if (runsFree) fact(R.string.ai_allowance, stringResource(R.string.free_until_paid)) else left),
            standing.shop,
        )
        is PlanStanding.OnHold -> Told(
            stringResource(R.string.on_hold),
            if (plan.seen.isOn) null else stringResource(R.string.could_not_charge_yet, stringResource(standing.shop.charger)),
            bills = standing.shop,
        )
        is PlanStanding.Paused -> Told(stringResource(R.string.paused), bills = standing.shop)
        is PlanStanding.Ended -> {
            val why = when (standing.why) {
                PurchaseEnd.CANCELLED -> stringResource(R.string.renewal_was_off)
                PurchaseEnd.UNPAID -> stringResource(R.string.could_not_charge, stringResource(standing.shop.charger))
                null -> null
            }
            Told(
                stringResource(R.string.ended, dates.short(dates.day(standing.atMs))),
                listOfNotNull(why, stringResource(R.string.what_you_made_stays)).joinToString(" "),
            )
        }
        is PlanStanding.Refunded ->
            Told(stringResource(R.string.refunded, dates.short(dates.day(standing.atMs))), stringResource(R.string.refund_ended_it))
        PlanStanding.NewerAppAlone -> Told(stringResource(R.string.update_to_see_plan))
    }
}

@Composable
private fun fact(@StringRes name: Int, value: String) = RowWords(stringResource(name), value)

@Composable
private fun Follows(sentence: String) = Text(
    sentence,
    color = MaterialTheme.colorScheme.onSurfaceVariant,
    textAlign = TextAlign.Center,
    style = MaterialTheme.typography.bodyLarge,
)

@Composable
private fun TestPurchase() {
    Surface(shape = MaterialTheme.shapes.small, color = MaterialTheme.colorScheme.surfaceContainerLow) {
        Text(
            stringResource(R.string.sandbox),
            Modifier.padding(horizontal = Space.line, vertical = Space.hair),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.labelLarge,
        )
    }
    Follows(stringResource(R.string.test_purchase))
}

@Composable
private fun Facts(told: Told) {
    val facts = told.facts + listOfNotNull(told.bills?.let { fact(R.string.billed_by, stringResource(it.named)) })
    if (facts.isEmpty()) return

    Column(verticalArrangement = Arrangement.spacedBy(Space.close)) {
        Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
            facts.forEachIndexed { index, fact -> ListRow(fact, voice = RowVoice.Body, place = RowPlace.at(index, facts.size)) }
        }
        told.bills?.cancelledWhere?.let { UnderRows(it) }
    }
}

// The subscriptions beside the one that the page is about.
@Composable
private fun Others(others: List<Told>, @StringRes title: Int, voice: HeadVoice, @StringRes under: Int? = null) {
    if (others.isEmpty()) return

    Column(verticalArrangement = Arrangement.spacedBy(Space.close)) {
        Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
            SectionHead(stringResource(title), voice = voice)
            others.forEachIndexed { index, other ->
                val shop = other.bills?.let { stringResource(it.named) }
                val words = if (shop == null) RowWords(other.headline) else RowWords(shop, other.headline)
                ListRow(words, voice = RowVoice.Body, place = RowPlace.at(index, others.size))
            }
        }
        under?.let { UnderRows(it) }
    }
}

// What Windmill One gives, and what stays free without it.
@Composable
private fun Gives() = Column(verticalArrangement = Arrangement.spacedBy(Space.close)) {
    Column(verticalArrangement = Arrangement.spacedBy(RowGap)) {
        SectionHead(stringResource(R.string.whats_included), voice = HeadVoice.Quiet)
        Gift.entries.forEach { gift ->
            ListRow(
                RowWords(stringResource(gift.title), stringResource(gift.words)),
                voice = RowVoice.Body,
                place = RowPlace.at(gift.ordinal, Gift.entries.size),
                lead = { Icon(painterResource(gift.symbol), contentDescription = null) },
            )
        }
    }
    UnderRows(R.string.stays_free)
}

private enum class Gift(@DrawableRes val symbol: Int, @StringRes val title: Int, @StringRes val words: Int) {
    Coach(Design.drawable.forum, R.string.more_answers, R.string.more_answers_words),
    Talk(Design.drawable.mic, R.string.talk_to_your_journal, R.string.talk_to_your_journal_words),
    Devices(Design.drawable.devices, R.string.on_all_devices, R.string.on_all_devices_words),
}

private fun Dates.day(atMs: Long): LocalDate = day(Instant.ofEpochMilli(atMs))

@Composable
private fun price(money: Money): String = price(money.amount.toBigDecimal(), money.currency)

@get:StringRes
private val Shop.named: Int
    get() = when (this) {
        Shop.GOOGLE_PLAY -> R.string.google_play
        Shop.APP_STORE -> R.string.app_store
        Shop.WEB -> R.string.paddle
    }

// Whoever takes the money there.
@get:StringRes
private val Shop.charger: Int
    get() = when (this) {
        Shop.GOOGLE_PLAY -> R.string.google_play
        Shop.APP_STORE -> R.string.apple
        Shop.WEB -> R.string.paddle
    }

// Nothing here leads to another shop than Google Play, so of those the page says where alone.
@get:StringRes
private val Shop.cancelledWhere: Int?
    get() = when (this) {
        Shop.GOOGLE_PLAY -> null
        Shop.APP_STORE -> R.string.bought_in_app_store
        Shop.WEB -> R.string.bought_on_the_web
    }
