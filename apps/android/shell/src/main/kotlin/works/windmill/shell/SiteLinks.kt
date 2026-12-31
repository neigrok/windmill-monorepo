package works.windmill.shell

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.unit.dp
import works.windmill.design.R as Design
import works.windmill.design.theme.Space

// The part of the policy that names the services.
@Composable
internal fun PolicyLink(modifier: Modifier = Modifier) = SiteLink(
    stringResource(R.string.privacy_policy),
    "https://windmill.works/privacy.html#processors",
    MaterialTheme.typography.labelLarge,
    MaterialTheme.colorScheme.primary,
    modifier,
)

// What whoever signs in agrees to.
@Composable
internal fun TermsLink(modifier: Modifier = Modifier) = SiteLink(
    stringResource(R.string.signing_in_agrees_to_terms),
    "https://windmill.works/terms.html",
    MaterialTheme.typography.bodyMedium,
    MaterialTheme.colorScheme.onSurfaceVariant,
    modifier,
)

// Leaves the app for a page of the site. Where the phone has nothing to open it with, a line says so.
@Composable
private fun SiteLink(words: String, address: String, style: TextStyle, colour: Color, modifier: Modifier) {
    val browser = LocalUriHandler.current
    var nothingOpens by remember { mutableStateOf(false) }

    Column(modifier) {
        TextButton(
            onClick = {
                nothingOpens = try {
                    browser.openUri(address)
                    false
                } catch (_: IllegalArgumentException) {
                    true
                }
            },
            shapes = ButtonDefaults.shapes(),
            colors = ButtonDefaults.textButtonColors(contentColor = colour),
            contentPadding = ButtonDefaults.contentPaddingFor(40.dp),
        ) {
            Text(words, Modifier.weight(1f, fill = false), style = style)
            Icon(painterResource(Design.drawable.arrow_outward), contentDescription = null, Modifier.padding(start = Space.close).size(18.dp))
        }

        if (nothingOpens) {
            Text(
                stringResource(Design.string.nothing_opens_link),
                Modifier.padding(horizontal = Space.side).semantics { liveRegion = LiveRegionMode.Polite },
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                style = MaterialTheme.typography.bodyMedium,
            )
        }
    }
}
