# Transactional emails

Resend templates have `.html` and plain-text `.txt` parts; send both. Backend senders mint
credentials and URLs; templates never hardcode them. The drawings are the Marketing file's Emails
page, section `416:2729`; its NOTEs carry each element's values.

An email is a hosted surface with one verb: at most one button, the raw URL beneath it as its
fallback, and quiet brand chrome. A second action goes in the footer or not at all.

## Templates

| Files | Resend id | Subject / trigger |
|---|---|---|
| `magic-link.html`, `.txt` | `magic-link` | Your sign-in link; new and returning addresses. |
| `magic-code.html`, `.txt` | `magic-code` | Your sign-in code; native `door:"app"` requests. |
| `magic-link-fork.html`, `.txt` | `magic-link-fork` | Your sign-in link — and your copy of "{{{tree_title}}}"; signed-out forks. |
| `reminder.html`, `.txt` | `reminder` | {{{ready_phrase}}} ready · {{{tree_name}}}; eligible weekly roadmap reminders. |

`ResendNudgeSender` references `journal-nudge`, but its template source is not checked in.

`ResendClient` sets the actual sender from `RESEND_FROM`; template-header `From:` lines do not
control delivery. Keep provider-side Reply-to at `hello@windmill.works`. A hidden preheader at the
top of each HTML file supplies preview text; its padding keeps body text out of the preview. The
sign-in code appears in neither the subject nor the preheader.

## Layout

Every HTML file is the same shell: nested `role="presentation"` tables with inline CSS on the cream
canvas `#F9F5EB`, a 520px column held by an MSO wrapper table for Outlook, and one sheet (`#FDFBF6`,
1px `#E5D9C0` border, radius 12). The sheet opens with a hairline header: the Windmill wordmark as
live text, so blocked images never hide it, and a small mono tag naming the mail. A heading, one
paragraph, then the mail's object (the code, the tree copy, the tree with its ready steps), the one
button, fact rows, the raw URL in a quoted block and a closing line; the footer sits under the sheet.

Faces are stacks and no web font is linked: Inter,system-ui,-apple-system,'Segoe UI',Roboto,sans-serif
for text, ui-monospace,'SF Mono',Menlo,Consolas,monospace for the code, the tag and raw URLs. The code
and the reminder's done/total count carry `font-variant-numeric: tabular-nums`. There are no images.

One `@media (max-width: 560px)` block makes the column full width, narrows the gutter, the sheet
padding, the heading and the vertical rhythm, and makes the button full width. Outlook's Word engine
draws no radii, so its sheet, blocks and button are square; the MSO wrapper holds the column at 520.

## Variables

Use triple-brace `{{{var}}}` substitution. It is raw: URL punctuation survives, but user text must
be sanitized by the sender for its context. `test/emails/templates.test.js` checks each template's
variable inventory against this table, the brace form and the shell rules.

| Template | Variable | Value |
|---|---|---|
| magic-link, magic-link-fork | `{{{magic_link}}}` | `${WINDMILL_APP_URL}/#/auth?token=<secret>`; button and paste fallback. |
| magic-code | `{{{sign_in_code}}}` | Six server-minted decimal digits, once in text content; no link/button. |
| magic-link-fork | `{{{tree_title}}}` | Subject, preheader, body and tree copy title; `emailSafeTitle` strips markup and control bytes. |
| magic-link-fork | `{{{tree_meta}}}` | Finished count `ForkSignup` supplies, such as `17 steps`; the template appends ` · progress clear`. |
| reminder | `{{{tree_name}}}` | Tree display name. |
| reminder | `{{{tree_url}}}` | Owner's `https://windmill.works/#/app/<treeId>` URL, not a public share URL; button and raw fallback. |
| reminder | `{{{done}}}`, `{{{total}}}` | Progress counters. |
| reminder | `{{{ready_phrase}}}` | Finished count, e.g. `1 step` or `3 steps`, for subject, preheader and body. |
| reminder | `{{{more_on_tree}}}` | Finished remainder sentence, or empty. |
| reminder | `{{{more_ready}}}` | Finished sentence counting other **trees**, or empty. |
| reminder | `{{{settings_url}}}` | `https://windmill.works/#/settings`; preserve the hash. |
| reminder | `{{{pause_url}}}` | `https://windmill.works/pause.html#t=<secret>`; pauses only on button press. |
| reminder | `{{{step_1_label}}}`, `{{{step_1_color}}}` | First ready step and its hex hue. |
| reminder | `{{{step_2_label}}}`, `{{{step_2_color}}}` | Second ready step, or both empty. |
| reminder | `{{{step_3_label}}}`, `{{{step_3_color}}}` | Third ready step, or both empty. |

Reminder slots are fixed, at most three; there is no `{{#each}}`. Colour values come only from the
six server-defined node hues because they enter a style attribute. An empty slot takes no height: a
step row is as tall as its label's line, and the dot's negative margins keep it from adding any;
`{{{more_on_tree}}}` and `{{{more_ready}}}` carry no padding of their own. Plain-text empty slots are
empty lines with no trailing whitespace. `{{{more_on_tree}}}` and `{{{more_ready}}}` count different
things and remain separate finished phrases.

Pause tokens stay in the URL fragment, outside ordinary HTTP requests/logs. A mail rewriter that
encodes the whole URL can still see them.

## Dark mode

Templates are light-only: each declares light `color-scheme` and `supported-color-schemes` metadata
plus `color-scheme: only light` on root, body and the body tag's inline style. Assets and logo rules
live in [brand foundations](../../docs/design/brand-foundations.md#logo).

## Unsubscribe

Auth messages are transactional and have no unsubscribe link. Roadmap reminders keep the pause
and settings links and the promise "once a week, only while a tree has steps ready". Eligibility
also requires the activity window and new-account grace in
[Reminders.h](../../backend/products/roadmap/domain/Reminders.h).

`reminderUnsubscribeHeaders` supplies `List-Unsubscribe` and
`List-Unsubscribe-Post: List-Unsubscribe=One-Click`. Roadmap reminders use
`POST /v1/reminders/unsubscribe?t=<secret>`; journal nudges use
`POST /v1/journal/nudge/unsubscribe?t=<secret>`. GET does not unsubscribe, protecting against
mail scanners. The headers use the same secret as the body link and are pinned by
`ResendEmailSenderTest.cpp`.
