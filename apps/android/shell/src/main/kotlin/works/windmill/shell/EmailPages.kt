package works.windmill.shell

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.relocation.BringIntoViewRequester
import androidx.compose.foundation.relocation.bringIntoViewRequester
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.InputTransformation
import androidx.compose.foundation.text.input.TextFieldBuffer
import androidx.compose.foundation.text.input.clearText
import androidx.compose.foundation.text.input.rememberTextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.autofill.ContentType
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.contentType
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonState
import works.windmill.design.acts.ButtonStyle
import works.windmill.design.acts.Field
import works.windmill.design.bars.BackButton
import works.windmill.design.bars.TopBar
import works.windmill.design.theme.ColumnWidth
import works.windmill.design.theme.Space

// Why the last try did not sign anybody in, as its person is told.
enum class SignInRefusal(@StringRes internal val words: Int, internal val isFailure: Boolean = true) {
    UnfinishedAddress(R.string.address_unfinished),
    WrongCode(R.string.code_refused),
    TooManyCodes(R.string.codes_in_a_row),
    NoConnection(R.string.sign_in_needs_connection_work),
    NotNow(R.string.sign_in_not_now),
    NewerAppAlone(R.string.update_to_sign_in),
    AnotherAccount(R.string.same_account_required),

    // The phone could not write down who signed in.
    NotKept(R.string.account_unread),
    AppleFailed(R.string.apple_not_finished),
    AppleNeedsBrowser(R.string.apple_needs_browser, isFailure = false),
    GoogleFailed(R.string.google_not_finished),
    GoogleNeedsAccount(R.string.google_needs_account, isFailure = false),
}

const val CODE_DIGITS = 6

// What the code is for.
enum class CodeUse(@StringRes internal val title: Int, @StringRes internal val words: Int, @StringRes internal val note: Int?) {
    SignIn(R.string.sign_in_with_email, R.string.we_send_a_code, R.string.new_here),

    // It proves the account that Apple shall open from now on, so it makes none.
    AppleAccount(R.string.your_windmill_email, R.string.we_send_a_code_to_confirm, note = null),
}

// Where the code goes. The address is typed once more only where this page is opened anew, and whoever signs in again
// finds theirs.
@Composable
fun AddressPage(
    isSending: Boolean,
    refusal: SignInRefusal?,
    onSend: (String) -> Unit,
    onBack: () -> Unit,
    known: String = "",
    use: CodeUse = CodeUse.SignIn,
) {
    val address = rememberTextFieldState(known)
    val typed = address.text.toString().trim()
    val mayBeOne = '@' in typed
    val send = { if (mayBeOne && !isSending) onSend(typed) }

    OverKeyboard(
        use.title,
        onBack,
        act = {
            Button(
                stringResource(R.string.send_code),
                send,
                Modifier.fillMaxWidth(),
                style = ButtonStyle.Filled,
                state = when {
                    isSending -> ButtonState.Working
                    mayBeOne -> ButtonState.Enabled
                    else -> ButtonState.Disabled
                },
            )
        },
    ) {
        Text(
            stringResource(use.words),
            Modifier.padding(top = Space.hair, bottom = Space.side),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.bodyLarge,
        )

        val unfinished = refusal == SignInRefusal.UnfinishedAddress
        InSightTogether(refusal) {
            Field(
                address,
                stringResource(R.string.email_address),
                Modifier.focusedAtFirst().semantics { contentType = ContentType.EmailAddress },
                error = if (unfinished) stringResource(refusal.words) else null,
                keyboardOptions = KeyboardOptions(
                    autoCorrectEnabled = false,
                    keyboardType = KeyboardType.Email,
                    imeAction = ImeAction.Send,
                ),
                onKeyboardAction = { send() },
            )
            if (!unfinished) UnderField(refusal, otherwise = use.note)
        }
    }
}

// The code that went to `address`, told with each digit as it stands in the field. The keyboard's Done asks about it once more. For
// `resendsIn` seconds no other is sent.
@Composable
fun CodePage(
    address: String,
    resendsIn: Int,
    isChecking: Boolean,
    refusal: SignInRefusal?,
    onCode: (String) -> Unit,
    onDone: () -> Unit,
    onResend: () -> Unit,
    onChange: () -> Unit,
    onBack: () -> Unit,
) {
    val code = rememberTextFieldState()
    val tell by rememberUpdatedState(onCode)
    LaunchedEffect(code) {
        snapshotFlow { code.text.toString() }.collect { tell(it) }
    }

    OverKeyboard(R.string.check_your_email, onBack) {
        FlowRow(Modifier.fillMaxWidth(), itemVerticalAlignment = Alignment.CenterVertically) {
            Text(
                stringResource(R.string.code_sent_to, address),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyLarge,
            )
            Button(stringResource(R.string.change_address), onChange, style = ButtonStyle.Text, size = ButtonSize.Small)
        }

        val isWrong = refusal == SignInRefusal.WrongCode
        InSightTogether(refusal) {
            Field(
                code,
                stringResource(R.string.six_digit_code),
                Modifier.focusedAtFirst().padding(top = Space.hair).semantics { contentType = ContentType.SmsOtpCode },
                error = if (isWrong) stringResource(refusal.words) else null,
                isWorking = isChecking,
                inputTransformation = DigitsAlone,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
                onKeyboardAction = { hideKeyboard ->
                    onDone()
                    hideKeyboard()
                },
            )
            if (!isWrong) UnderField(refusal, otherwise = R.string.code_lasts)
        }

        ResendCode(resendsIn, isFree = !isChecking) {
            code.clearText()
            onResend()
        }
    }
}

// The code was right, and Apple opens the account from now on. The sign-in goes on by itself, so there is nothing to do here.
@Composable
fun AppleAddedPage(address: String, code: String) = OverKeyboard(
    R.string.apple_added,
    onBack = null,
    bar = R.string.apple,
    symbol = Design.drawable.check_circle,
) {
    Text(
        stringResource(R.string.apple_now_opens, address),
        Modifier.padding(top = Space.hair, bottom = Space.side).semantics { liveRegion = LiveRegionMode.Polite },
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyLarge,
    )
    Surface(
        Modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.medium,
        color = MaterialTheme.colorScheme.secondaryContainer,
        contentColor = MaterialTheme.colorScheme.onSurface,
    ) {
        Text(code, Modifier.padding(Space.side), style = MaterialTheme.typography.bodyLarge)
    }
}

// It rests while it counts, in a colour its time can be read in.
@Composable
private fun ResendCode(resendsIn: Int, isFree: Boolean, onResend: () -> Unit) {
    if (resendsIn == 0) {
        val state = if (isFree) ButtonState.Enabled else ButtonState.Disabled
        Button(stringResource(R.string.resend_code), onResend, style = ButtonStyle.Text, size = ButtonSize.Small, state = state)
        return
    }

    Box(Modifier.padding(horizontal = Space.side).heightIn(min = 48.dp), Alignment.CenterStart) {
        Text(
            stringResource(R.string.resend_code_in, "0:" + resendsIn.toString().padStart(2, '0')),
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            style = MaterialTheme.typography.labelLarge,
        )
    }
}

// A pasted code may come with spaces, and in the digits of another language.
private object DigitsAlone : InputTransformation {
    override fun TextFieldBuffer.transformInput() {
        val typed = asCharSequence().toString()
        val digits = typed.filter(Char::isDigit).take(CODE_DIGITS).map(Char::digitToInt).joinToString("")
        if (digits != typed) replace(0, length, digits)
    }
}

// A form of one field stands on the keyboard, in the thumb's reach. With too little room it scrolls, and its button stays whole.
@Composable
private fun OverKeyboard(
    @StringRes title: Int,
    onBack: (() -> Unit)?,
    @StringRes bar: Int = R.string.sign_in,
    @DrawableRes symbol: Int = Design.drawable.mail,
    act: (@Composable () -> Unit)? = null,
    form: @Composable ColumnScope.() -> Unit,
) {
    Scaffold(topBar = { TopBar(stringResource(bar), lead = onBack?.let { back -> { BackButton(back) } }) }) { bars ->
        Column(
            Modifier.fillMaxSize().padding(bars).consumeWindowInsets(bars).imePadding(),
            Arrangement.Bottom,
            Alignment.CenterHorizontally,
        ) {
            val inColumn = Modifier.widthIn(max = ColumnWidth).fillMaxWidth()

            Column(
                Modifier
                    .weight(1f, fill = false)
                    .verticalScroll(rememberScrollState())
                    .then(inColumn)
                    .padding(start = Space.side, top = Space.side, end = Space.side),
            ) {
                Icon(
                    painterResource(symbol),
                    contentDescription = null,
                    Modifier.padding(bottom = Space.line).size(32.dp),
                    tint = MaterialTheme.colorScheme.primary,
                )
                Text(
                    stringResource(title),
                    Modifier.semantics { heading() },
                    color = MaterialTheme.colorScheme.onSurface,
                    style = MaterialTheme.typography.headlineLarge,
                )
                form()
                if (act == null) Spacer(Modifier.height(Space.side))
            }

            if (act != null) Box(inColumn.padding(Space.side)) { act() }
        }
    }
}

// What the page says of its field, or why the last try failed for a reason that is not in the field.
@Composable
private fun UnderField(refusal: SignInRefusal?, @StringRes otherwise: Int?) {
    val words = refusal?.words ?: otherwise ?: return

    Text(
        stringResource(words),
        Modifier
            .padding(start = Space.side, top = Space.hair, end = Space.side)
            .semantics { if (refusal != null) liveRegion = LiveRegionMode.Polite },
        color = if (refusal == null) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.error,
        style = MaterialTheme.typography.bodySmall,
    )
}

// Typing keeps only the field in sight, so the words under it are brought along. With no room for both, their end is shown.
@Composable
private fun InSightTogether(refusal: SignInRefusal?, field: @Composable ColumnScope.() -> Unit) {
    val place = remember { BringIntoViewRequester() }
    var height by remember { mutableIntStateOf(0) }
    LaunchedEffect(refusal, height) {
        place.bringIntoView()
        place.bringIntoView(Rect(left = 0f, top = height - 1f, right = 1f, bottom = height.toFloat()))
    }

    Column(Modifier.bringIntoViewRequester(place).onSizeChanged { height = it.height }, content = field)
}

@Composable
private fun Modifier.focusedAtFirst(): Modifier {
    val field = remember { FocusRequester() }
    LaunchedEffect(field) { field.requestFocus() }

    return focusRequester(field)
}
