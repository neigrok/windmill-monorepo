package works.windmill.gym.ui

import androidx.compose.foundation.text.TextAutoSize
import androidx.compose.material3.LocalTextStyle
import androidx.compose.material3.Typography
import androidx.compose.runtime.Composable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.Hyphens
import androidx.compose.ui.text.style.LineBreak
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.em
import androidx.compose.ui.unit.sp
import works.windmill.platform.design.WindmillFont

// The Material roles Material's own parts read. Native system faces with tabular figures keep changing weights and
// clocks steady.
val gymTypography: Typography = Typography(
    displayLarge = WindmillFont.display(44).tabular(),
    displayMedium = WindmillFont.display(38).tabular(),
    displaySmall = WindmillFont.display(32).tabular(),
    headlineLarge = WindmillFont.display(30).tabular(),
    headlineMedium = WindmillFont.display(26).tabular(),
    headlineSmall = WindmillFont.display(22).tabular(),
    titleLarge = WindmillFont.display(24).tabular(),
    titleMedium = WindmillFont.display(17).tabular(),
    titleSmall = WindmillFont.display(15).tabular(),
    bodyLarge = WindmillFont.body(16).tabular(),
    bodyMedium = WindmillFont.body(15).tabular(),
    bodySmall = WindmillFont.body(13).tabular(),
    labelLarge = WindmillFont.body(16, FontWeight.Bold).tabular(),
    labelMedium = WindmillFont.body(14, FontWeight.Bold).tabular(),
    labelSmall = WindmillFont.body(12, FontWeight.Bold).tabular(),
)

// The platform's own outlined-field type: body-large for what is typed, body-small for the label once it floats.
fun Typography.withStockFields(family: FontFamily): Typography = copy(
    bodyLarge = TextStyle(fontFamily = family, fontSize = 16.sp, lineHeight = 24.sp, letterSpacing = .5.sp),
    bodySmall = TextStyle(fontFamily = family, fontSize = 12.sp, lineHeight = 16.sp, letterSpacing = .4.sp),
)

// The platform's own snackbar type: its supporting text and its action.
fun Typography.withStockSnackbar(): Typography = copy(
    bodyMedium = bodyMedium.copy(fontSize = 14.sp, lineHeight = 20.sp, letterSpacing = .25.sp),
    labelLarge = labelLarge.copy(fontSize = 14.sp, lineHeight = 20.sp, letterSpacing = .1.sp, fontWeight = FontWeight.Medium),
)

// Where the room's layouts reflow for the system text size: past its 130 % step a layout opens up (the receipt fills
// its sheet, a set row stacks its readout), and from 150 % side-by-side parts stack.
object GymTextScale {
    val large: Boolean @Composable @ReadOnlyComposable get() = LocalDensity.current.fontScale > 1.3f
    val stacked: Boolean @Composable @ReadOnlyComposable get() = LocalDensity.current.fontScale >= 1.5f
}

// Every text role a gym screen draws that Material has no slot for, at the size, weight and line height it is drawn.
// Prose shared with the shell reads `WindmillType`. Every numeral is tabular, or a column of sets shimmers.
object GymType {
    // The room's chrome: top bar, account seat, navigation, the status line under a screen.
    val topBarTitle = sans(22, FontWeight.Bold, leading = 28)
    val topBarAction = sans(14, FontWeight.Bold, leading = 20, tracking = .1)
    val accountInitial = sans(16, FontWeight.Bold, leading = 20)
    val navigationLabel = sans(12, FontWeight.Bold, leading = 16, tracking = .5)
    val statusLine = sans(12, leading = 16)

    // Native controls and the rows that sit among them.
    val button = sans(16, FontWeight.Bold, leading = 22)
    val extendedFabLabel = button.copy(lineHeight = 24.sp)
    val nativeRowTitle = button
    val noteTitle = button.copy(fontSize = 15.sp)
    val nativeBody = sans(16, leading = 24)
    val nativeSupporting = sans(14, leading = 20)
    val nativeDetail = sans(13, leading = 18)
    val connectionRow = nativeBody.copy(fontSize = 17.sp, fontWeight = FontWeight.Bold, letterSpacing = .5.sp)
    val connectionDetail = nativeSupporting.copy(letterSpacing = .25.sp)
    val segmentLabel = nativeSupporting.copy(letterSpacing = .1.sp, fontWeight = FontWeight.Medium)
    val emptyRoutinesTitle = sans(24, FontWeight.ExtraBold, leading = 32)

    // The number stepper: its value at display and inline size, its unit, label and refusal. A display value shrinks to
    // fit: beside its unit down to `stepperDisplayBesideUnit` sp, under it down to `stepperDisplayFloor` sp.
    val stepperDisplay = sans(88, FontWeight.ExtraBold, leading = 92)
    val stepperInline = sans(20, FontWeight.Medium, leading = 24)
    val stepperUnitDisplay = sans(22, leading = 28)
    val stepperUnitInline = nativeBody
    val stepperLabel = TextStyle(fontFamily = FontFamily.SansSerif, fontSize = 12.sp, lineHeight = 16.sp)
    val stepperRefusal = nativeSupporting
    val stepperDisplayBesideUnit = 64
    val stepperDisplayFloor = 32
    val stepperInlineFloor = 12
    val stockFieldInput = TextStyle(fontFamily = FontFamily.SansSerif, fontSize = 16.sp, lineHeight = 24.sp, letterSpacing = .5.sp)

    // Readouts.
    val numeral = sans(13)
    val numeralSmall = sans(12)
    val numeralTiny = sans(11)
    val numeralMedium = sans(14)
    val numeralLarge = sans(16)
    val numeralDetail = sans(13).copy(lineHeight = 18.sp)
    val numeralReadout = sans(15).copy(lineHeight = 20.sp)
    val dismiss = sans(11, FontWeight.Bold)
    val setPosition = sans(12).copy(lineHeight = 16.sp)
    val setLoad = sans(18, FontWeight.Medium).copy(lineHeight = 24.sp)
    val setLoadFit = TextAutoSize.StepBased(minFontSize = 14.sp, maxFontSize = setLoad.fontSize)

    // The workout: the rack's primary, the movement in hand, the band under a stranded set.
    val logSet = sans(16, FontWeight.Bold)
    val movementName = sans(22, FontWeight.Bold)
    val strandedLine = gymTypography.bodySmall.copy(lineHeight = 17.sp)
    val sheetHeadline = sans(28, FontWeight.Bold, leading = 36)
    val subtitle = sans(16, leading = 21)
    val movementRow = sans(17, FontWeight.Bold, leading = 24)
    val sheetAction = sans(17, FontWeight.Bold)
    val supportingTight = sans(14, leading = 18)
    val noteInput = gymTypography.bodyLarge.copy(lineHeight = 24.sp)

    // Finish: the receipt's headline, facts and actions.
    val finishHeadline = sans(44, FontWeight.ExtraBold, leading = 52)
    val finishSubhead = sans(18, leading = 24)
    val finishSentence = sans(17, leading = 24)
    val finishStat = sans(32, FontWeight.ExtraBold, leading = 40).copy(textAlign = TextAlign.Center)
    val finishStatFloor = finishStat.copy(fontSize = 16.sp, lineHeight = 20.sp)
    val finishStatFit = TextAutoSize.StepBased(minFontSize = finishStatFloor.fontSize, maxFontSize = finishStat.fontSize)
    val finishStatUnit = SpanStyle(fontSize = .5.em, fontWeight = FontWeight.Normal)
    val emptyFinishLine = sans(16, leading = 23)
    val performedName = sans(15)
    val actionLabel = gymTypography.labelLarge.copy(lineHeight = 22.sp)

    // The log, a workout, the record and the weigh-ins.
    val emptyLogTitle = sans(28, FontWeight.Bold, leading = 39)
    val heading = sans(18, FontWeight.Bold, leading = 24)
    val headingCompact = sans(18, FontWeight.Bold)
    val listHeading = sans(18, FontWeight.Bold, leading = 25)
    val screenHeading = sans(24, FontWeight.Bold)
    val cardTitle = sans(20, FontWeight.Bold)
    val sessionVolume = sans(34, FontWeight.ExtraBold, leading = 40)
    val recordTile = sans(30, FontWeight.ExtraBold, leading = 36)
    val statValue = sans(22, FontWeight.Bold, leading = 30)
    val captionLoose = sans(12, leading = 17)
    val chartAxis = sans(11, leading = 14)
    val smallParagraph = sans(13, leading = 20)
    val groupLabel = sans(14, FontWeight.Bold)
    val weighInTitle = sans(22, FontWeight.ExtraBold, leading = 30)
    val weighInListTitle = sans(18, FontWeight.ExtraBold, leading = 24)
    val weighInInput = gymTypography.bodyLarge.copy(fontFamily = FontFamily.Default, lineHeight = 24.sp)
    val windowOption = gymTypography.labelLarge.copy(fontSize = 14.sp, lineHeight = 20.sp)

    // Routines, the routine editor and its questions.
    val routineSheetTitle = sans(28, FontWeight.Bold)
    val movementTarget = sans(15, leading = 21)
    val historyTitle = sans(17, FontWeight.Bold, leading = 23)

    // Confirmations, proposals and sharing.
    val confirmTitle = sans(19, FontWeight.Bold)
    val quietParagraph = sans(14, leading = 21)
    val strongAction = sans(15, FontWeight.Bold)
    val quietAction = sans(15, FontWeight.SemiBold)
    val proposalTitle = sans(26, FontWeight.Bold, leading = 36)
    val proposalSummary = sans(20, FontWeight.Bold, leading = 28)
    val proposalBadge = sans(12, FontWeight.SemiBold)
    val shareTitle = sans(26, FontWeight.ExtraBold)

    // Coach: its answers, choices, sources, access and history.
    val coachParagraph = sans(16, leading = 22)
    val coachHeading = sans(17, FontWeight.Bold, leading = 24)
    val coachTitle = sans(16, FontWeight.Bold, leading = 24)
    val coachDraft = sans(16, leading = 24)
    val coachComposer = sans(16, leading = 24, tracking = .5)
    val coachSupporting = sans(14, leading = 20)
    val coachDetail = sans(14, leading = 20, tracking = .25)
    val coachReceiptTitle = sans(16, FontWeight.Bold, leading = 24, tracking = .5)
    val coachStrong = sans(14, FontWeight.Bold, leading = 20)
    val coachAction = sans(14, FontWeight.Bold, leading = 20, tracking = .1)
    val coachLine = sans(14)
    val coachNote = sans(12, leading = 16)
    val coachBubbleLabel = sans(12, FontWeight.Bold, leading = 16)
    val coachCode = WindmillFont.mono(15)
    val coachSourcesTitle = sans(28, FontWeight.ExtraBold, leading = 36)
    val coachSheetTitle = sans(28, FontWeight.Bold, leading = 36)
    val coachProposalSummary = sans(20, FontWeight.Bold, leading = 28)
    val coachCaption = sans(12, leading = 17)
    val coachSourceTitle = sans(15, FontWeight.Bold, leading = 20)
    val coachSourceLine = sans(13, leading = 18)
    val coachAccessTitle = sans(22, FontWeight.ExtraBold, leading = 28)
    val coachAccessLine = sans(16, leading = 23)
    val coachAccessNote = sans(18, leading = 26)
    val coachElsewhere = sans(15, leading = 23)
    val coachDeleteTitle = sans(24, FontWeight.Bold, leading = 32)

    // What a Text sets over the style its container provides, read through `overContainer`: a dialog's title, text and
    // actions take the rest from the dialog, a chip's label from the chip, a text button's glyph from the button.
    val discardWorkoutTitle = TextStyle(fontFamily = FontFamily.Default, fontSize = 24.sp, lineHeight = 32.sp)
    val discardRoutineTitle = discardWorkoutTitle.copy(fontWeight = FontWeight.Normal)
    val discardText = TextStyle(fontFamily = FontFamily.Default, fontWeight = FontWeight.Normal, fontSize = 14.sp, lineHeight = 20.sp)
    val discardAction = TextStyle(fontFamily = FontFamily.Default, fontWeight = FontWeight.Medium, fontSize = 14.sp, lineHeight = 20.sp)
    val onboardingBackGlyph = TextStyle(fontSize = 32.sp)

    // Onboarding. A page's title and body stand centred in balanced lines, unhyphenated.
    val wordmark = sans(30, FontWeight.Bold, leading = 36)
    val onboardingKicker = sans(11, FontWeight.Medium, leading = 16, tracking = 2.2)
    val onboardingTitle = gymTypography.headlineLarge.copy(lineHeight = 38.sp).balanced()
    val onboardingBody = gymTypography.bodyLarge.copy(lineHeight = 24.sp).balanced()
    val onboardingChip = gymTypography.labelSmall.copy(lineHeight = 16.sp, letterSpacing = .1.sp, textAlign = TextAlign.Center)

    // The debug native-parts specimen's captions.
    val specimenCaption = sans(11, FontWeight.Medium, leading = 15, tracking = 0.0)
}

// A stepper value at `size` sp, its line as far above the type as its role's.
fun GymType.stepperValue(role: TextStyle, size: Int): TextStyle =
    role.copy(fontSize = size.sp, lineHeight = (size + role.lineHeight.value.toInt() - role.fontSize.value.toInt()).sp)

// A role that sets only what a Text overrides, drawn over the style its container provides.
@Composable
@ReadOnlyComposable
fun TextStyle.overContainer(): TextStyle = LocalTextStyle.current.merge(this)

private fun TextStyle.tabular(): TextStyle = copy(fontFeatureSettings = "tnum")

private fun TextStyle.balanced(): TextStyle = copy(textAlign = TextAlign.Center, lineBreak = LineBreak.Heading, hyphens = Hyphens.None)

private fun sans(size: Int, weight: FontWeight = FontWeight.Normal, leading: Int? = null, tracking: Double? = null): TextStyle =
    WindmillFont.body(size, weight).tabular()
        .let { if (leading == null) it else it.copy(lineHeight = leading.sp) }
        .let { if (tracking == null) it else it.copy(letterSpacing = tracking.sp) }
