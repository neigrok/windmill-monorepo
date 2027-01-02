package works.windmill.gym.routines

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.TwoChoices
import works.windmill.design.bars.CloseButton
import works.windmill.design.bars.TopBar
import works.windmill.design.bars.fade
import works.windmill.design.over.Menu
import works.windmill.design.over.MenuChoice
import works.windmill.design.pages.PageColumn
import works.windmill.design.rows.HeadVoice
import works.windmill.design.rows.ListRow
import works.windmill.design.rows.RowActs
import works.windmill.design.rows.RowGap
import works.windmill.design.rows.RowPlace
import works.windmill.design.rows.RowVoice
import works.windmill.design.rows.RowWords
import works.windmill.design.rows.SectionHead
import works.windmill.design.theme.Space
import works.windmill.gym.R

// What a person can say a movement is lifted with, in the order of the menu.
private val Choices = listOf(
    Equipment.Barbell,
    Equipment.Dumbbell,
    Equipment.Machine,
    Equipment.Cable,
    Equipment.Kettlebell,
    Equipment.Bodyweight,
)

// The rests that the menu offers, in seconds.
private val Rests = listOf(30, 60, 90, 120, 150, 180, 240, 300)

// A movement and what it aims at in this routine. Its verb puts it into the editor's draft, and nothing is kept before the
// routine is. A workout plans its sets elsewhere, so there `isPlanned` is false and its verb keeps the movement at once. Where
// what was begun `stays` for whoever comes back, leaving asks nothing.
@Composable
fun MovementForm(
    draft: MovementDraft,
    onChange: (MovementDraft) -> Unit,
    store: ProgramStore,
    onDone: () -> Unit,
    onClose: () -> Unit,
    isPlanned: Boolean = true,
    isSaving: Boolean = false,
    snackbar: @Composable () -> Unit = {},
    stays: Boolean = false,
) {
    val now by rememberUpdatedState(draft)
    val change by rememberUpdatedState(onChange)
    val scroll = rememberScrollState()
    val fault = store.nameFault(draft.name, draft.kept?.name)
    val isAssistable = store.takesAssistance(draft.equipment, draft.isPair)
    val canBe = draft.targets.fault(store.limits, isAssistable) == null

    val leave = asksBeforeLeaving(draft.isChanged && !stays, stringResource(R.string.discard_movement_changes), onClose)

    PageColumn(
        bar = {
            TopBar(stringResource(draft.title), lead = { CloseButton(leave) }) {
                FormVerb(
                    if (draft.isAdding) R.string.add else R.string.save,
                    onDone,
                    isReady = fault == null && canBe && (draft.isAdding || draft.isChanged),
                    isWorking = isSaving,
                )
            }
        },
        snackbar = snackbar,
    ) { inside ->
        Column(
            Modifier
                .fillMaxSize()
                .padding(top = inside.calculateTopPadding())
                .fade(scroll)
                .verticalScroll(scroll)
                .padding(Space.side, Space.close, Space.side, Space.side + inside.calculateBottomPadding()),
        ) {
            NameField(
                draft.name,
                onName = { change(now.copy(name = it)) },
                label = stringResource(R.string.movement_name),
                fault = fault.takeUnless { it == NameFault.Missing && draft.isNew },
                longest = store.limits.nameLength,
                takesFocus = draft.isNew && draft.name.isEmpty(),
            )

            EquipmentRows(draft, { change(it) }, Modifier.padding(top = Space.line))
            if (!isPlanned) return@Column

            if (!draft.isNew) QuietLine(stringResource(R.string.name_and_equipment_apply_everywhere))

            SectionHead(stringResource(R.string.targets), voice = HeadVoice.Quiet)
            TargetRows(
                draft.targets,
                onTargets = { change(now.copy(targets = it)) },
                loading = Loading(draft.equipment, draft.isPair, isAssistable),
                limits = store.limits,
            )

            RestRow(draft.restSeconds, { change(now.copy(restSeconds = it)) }, Modifier.padding(top = Space.line))
        }
    }
}

private val MovementDraft.title: Int
    get() = when {
        isNew && isAdding -> R.string.new_movement
        isAdding -> R.string.add_movement
        else -> R.string.edit_movement
    }

@Composable
private fun EquipmentRows(draft: MovementDraft, onChange: (MovementDraft) -> Unit, modifier: Modifier = Modifier) {
    val hasCount = draft.equipment == Equipment.Dumbbell

    Column(modifier, Arrangement.spacedBy(RowGap)) {
        ChoiceRow(
            title = stringResource(R.string.equipment),
            chosen = stringResource(equipmentName(draft.equipment)),
            symbol = equipmentSymbol(draft.equipment),
            place = RowPlace.at(0, if (hasCount) 2 else 1),
            menuWidth = 224.dp,
        ) { close ->
            // Older movements may be lifted with something else, which nobody can choose anew.
            for (equipment in Choices + listOf(draft.before.equipment).filter { it !in Choices }) {
                MenuChoice(
                    stringResource(equipmentName(equipment)),
                    chosen = equipment == draft.equipment,
                    onClick = {
                        close()
                        onChange(draft.copy(equipment = equipment))
                    },
                    symbol = equipmentSymbol(equipment),
                )
            }
        }

        if (hasCount) {
            FormRow(stringResource(R.string.dumbbells), RowPlace.Bottom) {
                TwoChoices(
                    stringResource(R.string.one),
                    stringResource(R.string.two),
                    isSecond = draft.isPair,
                    onChoose = { onChange(draft.copy(isPair = it)) },
                )
            }
        }
    }
}

@Composable
internal fun RestRow(
    seconds: Int?,
    onRest: (Int?) -> Unit,
    modifier: Modifier = Modifier,
    choices: List<Int> = Rests,
    menuWidth: Dp = 168.dp,
) {
    val default = stringResource(R.string.default_rest)
    val rests = (choices + listOfNotNull(seconds)).distinct().sorted()

    Box(modifier) {
        ChoiceRow(
            title = stringResource(R.string.rest),
            chosen = seconds?.let(::clock) ?: default,
            symbol = null,
            place = RowPlace.Alone,
            menuWidth = menuWidth,
        ) { close ->
            for (rest in listOf(null) + rests) {
                MenuChoice(
                    rest?.let(::clock) ?: default,
                    chosen = rest == seconds,
                    onClick = {
                        close()
                        onRest(rest)
                    },
                )
            }
        }
    }
}

// A row with what is chosen under its name, and the choices behind it.
@Composable
private fun ChoiceRow(
    title: String,
    chosen: String,
    symbol: Int?,
    place: RowPlace,
    menuWidth: Dp,
    choices: @Composable (close: () -> Unit) -> Unit,
) {
    var isOpen by rememberSaveable { mutableStateOf(false) }

    Box {
        ListRow(
            RowWords(title, chosen),
            voice = RowVoice.Body,
            place = place,
            acts = RowActs(onTap = { isOpen = true }),
            lead = symbol?.let { { Icon(painterResource(it), contentDescription = null) } },
            trail = { Icon(painterResource(Design.drawable.keyboard_arrow_down), contentDescription = null, Modifier.size(20.dp)) },
        )

        Menu(isOpen, onDismiss = { isOpen = false }, minWidth = menuWidth, atEnd = true) { choices { isOpen = false } }
    }
}

// A name at the start and what sets it at the end, with what is wrong beneath. Where large text leaves no room beside the
// longest word of the name, what sets it stands under it.
@Composable
internal fun FormRow(
    title: String,
    place: RowPlace,
    modifier: Modifier = Modifier,
    fault: String? = null,
    acts: RowActs? = null,
    control: @Composable () -> Unit,
) {
    ListRow(
        place = place,
        modifier = modifier,
        voice = RowVoice.Body,
        acts = acts,
        padding = PaddingValues(horizontal = Space.side, vertical = Space.hair),
    ) {
        Column {
            FlowRow(
                Modifier.heightIn(min = 48.dp),
                horizontalArrangement = Arrangement.spacedBy(Space.close, Alignment.End),
                verticalArrangement = Arrangement.Center,
                itemVerticalAlignment = Alignment.CenterVertically,
            ) {
                Text(title, Modifier.weight(1f), style = MaterialTheme.typography.bodyLarge)
                Row(horizontalArrangement = Arrangement.spacedBy(Space.close), verticalAlignment = Alignment.CenterVertically) {
                    control()
                }
            }
            fault?.let {
                Text(
                    it,
                    modifier = Modifier.padding(bottom = Space.close),
                    color = MaterialTheme.colorScheme.error,
                    style = MaterialTheme.typography.bodySmall,
                )
            }
        }
    }
}
