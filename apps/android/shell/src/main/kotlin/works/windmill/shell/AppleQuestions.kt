package works.windmill.shell

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.acts.Button
import works.windmill.design.acts.ButtonSize
import works.windmill.design.acts.ButtonState
import works.windmill.design.over.BottomSheet
import works.windmill.design.theme.Space

// What is asked of whoever came back from Apple's page and opens no account by it yet.
sealed interface AppleQuestion {
    // Apple may hide the address, so only the person knows whether there is an account.
    data object Whose : AppleQuestion

    data class NoAccount(val address: String) : AppleQuestion

    // Apple's word for them is held for fifteen minutes, and those are over.
    data object Again : AppleQuestion
}

// What each answer does. The ways in by Apple and by email begin anew, where the question is over.
class AppleAnswers(
    val onOwnAccount: () -> Unit,
    val onNewAccount: () -> Unit,
    val onApple: () -> Unit,
    val onEmail: () -> Unit,
)

// The question rises over the page the sign-in began on. Back or a drag down leaves the sign-in.
@Composable
fun AppleQuestionSheet(
    question: AppleQuestion,
    isOpen: Boolean,
    isCreating: Boolean,
    refusal: SignInRefusal?,
    answers: AppleAnswers,
    onClose: () -> Unit,
) {
    BottomSheet(isOpen, onClose) { Asked(question, isCreating, refusal, answers) }
}

@Composable
internal fun Asked(question: AppleQuestion, isCreating: Boolean, refusal: SignInRefusal?, answers: AppleAnswers) = Column(
    Modifier
        .fillMaxWidth()
        .verticalScroll(rememberScrollState())
        .navigationBarsPadding()
        .padding(start = Space.group, top = Space.side, end = Space.group, bottom = Space.line),
) {
    when (question) {
        AppleQuestion.Whose -> {
            Said(Design.drawable.account_circle, R.string.already_on_windmill, stringResource(R.string.already_on_windmill_words))
            Either(R.string.use_my_account, isCreating, answers)
        }
        is AppleQuestion.NoAccount -> {
            Said(Design.drawable.account_circle, R.string.no_account_at_email, stringResource(R.string.no_account_at_email_words, question.address))
            Either(R.string.try_another_email, isCreating, answers)
        }
        AppleQuestion.Again -> {
            Said(Design.drawable.history, R.string.continue_with_apple_again, stringResource(R.string.apple_ran_out))
            Column(verticalArrangement = Arrangement.spacedBy(Space.line)) {
                AppleButton(ButtonSize.Large, isResting = false, answers.onApple)
                EmailDoor(ButtonSize.Large, ButtonState.Enabled, answers.onEmail)
            }
        }
    }

    if (refusal != null) {
        Text(
            stringResource(refusal.words),
            Modifier.padding(top = Space.line).semantics { liveRegion = LiveRegionMode.Polite },
            color = MaterialTheme.colorScheme.error,
            style = MaterialTheme.typography.bodyMedium,
        )
    }
}

@Composable
private fun Said(@DrawableRes symbol: Int, @StringRes title: Int, words: String) {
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
        style = MaterialTheme.typography.titleLargeEmphasized,
    )
    Text(
        words,
        Modifier.padding(top = Space.close, bottom = 20.dp),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyLarge,
    )
}

// Neither answer is the better one, so the two look alike.
@Composable
private fun Either(@StringRes own: Int, isCreating: Boolean, answers: AppleAnswers) = Column(verticalArrangement = Arrangement.spacedBy(Space.line)) {
    Button(
        stringResource(own),
        answers.onOwnAccount,
        Modifier.fillMaxWidth(),
        state = if (isCreating) ButtonState.Disabled else ButtonState.Enabled,
    )
    Button(
        stringResource(R.string.create_account),
        answers.onNewAccount,
        Modifier.fillMaxWidth(),
        state = if (isCreating) ButtonState.Working else ButtonState.Enabled,
    )
}
