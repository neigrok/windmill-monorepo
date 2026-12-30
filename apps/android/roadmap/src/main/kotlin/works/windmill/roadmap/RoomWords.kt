package works.windmill.roadmap

import android.text.format.DateFormat
import androidx.annotation.PluralsRes
import androidx.annotation.StringRes
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import java.text.DecimalFormat
import java.text.DecimalFormatSymbols
import java.time.Clock
import java.time.Instant
import java.time.LocalDate
import java.time.format.DateTimeFormatter
import java.util.Locale
import works.windmill.design.theme.WindmillTheme
import works.windmill.roadmap.kept.Counts
import works.windmill.roadmap.kept.Hue
import works.windmill.roadmap.kept.Kind
import works.windmill.roadmap.kept.Refusal

// A count as the person's language groups it, in Latin digits.
@Composable
internal fun number(count: Int): String {
    val language = DecimalFormatSymbols.getInstance(LocalConfiguration.current.locales[0])
    val latin = DecimalFormatSymbols(Locale.ROOT).apply { groupingSeparator = language.groupingSeparator }

    return DecimalFormat("#,##0", latin).format(count)
}

@Composable
internal fun counted(@PluralsRes sentence: Int, count: Int): String = pluralStringResource(sentence, count, number(count))

@Composable
internal fun stepTitle(title: String?): String = title ?: stringResource(R.string.untitled_step)

@Composable
internal fun roadmapTitle(title: String?, isOnItsWay: Boolean = false): String =
    title ?: stringResource(if (isOnItsWay) R.string.still_syncing else R.string.untitled_roadmap)

@Composable
@ReadOnlyComposable
internal fun isPhone() = LocalConfiguration.current.smallestScreenWidthDp < 600

@Composable
internal fun progress(counts: Counts): String {
    if (counts.total == 0) return stringResource(R.string.no_steps_yet)

    return stringResource(R.string.done_of_total, number(counts.done), number(counts.total))
}

// Today, Yesterday, Nov 3, and with its year where that is another.
@Composable
internal fun day(at: Instant, clock: Clock): String {
    val locale = LocalConfiguration.current.locales[0]
    val today = LocalDate.now(clock)
    val day = at.atZone(clock.zone).toLocalDate()

    return when (day) {
        today -> stringResource(R.string.today)
        today.minusDays(1) -> stringResource(R.string.yesterday)
        else -> {
            val pattern = DateFormat.getBestDateTimePattern(locale, if (day.year == today.year) "MMMd" else "yMMMd")
            DateTimeFormatter.ofPattern(pattern, locale).format(day)
        }
    }
}

// 9:41, by the clock that the person's phone shows.
@Composable
internal fun time(at: Instant, clock: Clock): String {
    val locale = LocalConfiguration.current.locales[0]
    val hours = if (DateFormat.is24HourFormat(LocalContext.current)) "Hm" else "hm"

    return DateTimeFormatter.ofPattern(DateFormat.getBestDateTimePattern(locale, hours), locale).format(at.atZone(clock.zone))
}

@Composable
internal fun kindName(kind: Kind): String = kind.name ?: stringResource(hueName(kind.hue))

@StringRes
internal fun hueName(hue: Hue): Int = when (hue) {
    Hue.Terracotta -> R.string.terracotta
    Hue.Olive -> R.string.olive
    Hue.Gold -> R.string.gold
    Hue.Brick -> R.string.brick
    Hue.Sky -> R.string.sky
    Hue.Plum -> R.string.plum
}

// The kinds' own colours, Figma's "roadmap/kind-…" by day and by night.
internal val Hue.colour: Color
    @Composable @ReadOnlyComposable get() {
        val dark = WindmillTheme.dark

        return when (this) {
            Hue.Terracotta -> if (dark) Color(0xFFD98B5F) else Color(0xFFBC6C42)
            Hue.Olive -> if (dark) Color(0xFF9DAF5C) else Color(0xFF7D8C43)
            Hue.Gold -> if (dark) Color(0xFFD9AE45) else Color(0xFFA17822)
            Hue.Brick -> if (dark) Color(0xFFC86B50) else Color(0xFFA84E35)
            Hue.Sky -> if (dark) Color(0xFF7BA6B8) else Color(0xFF5F8494)
            Hue.Plum -> if (dark) Color(0xFFB06FA6) else Color(0xFF8D4F83)
        }
    }

@Composable
internal fun refusalWords(why: Refusal): String = when (why) {
    Refusal.Full -> stringResource(R.string.roadmap_at_its_limit)
    Refusal.KeepsOneStart -> stringResource(R.string.keeps_one_starting_step)
    Refusal.ChangedElsewhere, Refusal.Overtaken -> stringResource(R.string.roadmap_changed_elsewhere)
    Refusal.Unfit -> stringResource(R.string.steps_cannot_be_added)
    Refusal.IsThisRoadmap -> stringResource(R.string.is_this_roadmap)
    Refusal.HoldsThisRoadmap -> stringResource(R.string.holds_this_roadmap)
    Refusal.OpensThisRoadmap -> stringResource(R.string.opens_this_roadmap)
    Refusal.NothingOpens -> stringResource(R.string.nothing_opens_link)
    Refusal.NotExported -> stringResource(R.string.file_not_saved)
    Refusal.KindIsWorn -> stringResource(R.string.worn_kinds_stay)
    is Refusal.FolderNameTaken -> stringResource(R.string.folder_name_taken, why.holder)
    Refusal.FolderGone -> stringResource(R.string.folder_deleted_elsewhere)
    Refusal.FullOfFolders -> stringResource(R.string.full_of_folders)
    Refusal.Other -> stringResource(R.string.not_saved)
}
