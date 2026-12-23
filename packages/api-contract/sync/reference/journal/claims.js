// A.3 the device rows under `pendingClaim:`, of two kinds told apart by their key: the claims of what was written signed
// out, and the editor's draft, which holds writing the device's own rules refused.

import { hashText } from "../core/encoding.js";
import { jcs } from "../core/jcs.js";
import { DOCUMENT_FIELDS, isBlank, normalized } from "./join.js";

const PREFIX = "pendingClaim:";
const RECOVERY_PREFIX = `${PREFIX}__editorRecovery__`;
export const EDITOR_DRAFT_KEY = `${PREFIX}__editorDraft__`;

export const pendingClaimKey = (claimId) => `${PREFIX}${claimId}`;
export const isDraftKey = (key) => key === EDITOR_DRAFT_KEY || key.startsWith(RECOVERY_PREFIX);
export const isClaimKey = (key) => key.startsWith(PREFIX) && !isDraftKey(key);

// A draft another took the place of keeps its words under the digest of what it holds.
export const recoveryKey = (draft) => `${RECOVERY_PREFIX}${hashText(jcs(draft))}`;

export const claimEdited = (claim, latest) => ({
  ...claim, latest, touched: DOCUMENT_FIELDS.filter((name) => claim.touched.includes(name) || latest[name] !== claim.latest[name]),
});

// The text a claim's frozen document was added to, where `body` ends with it, and otherwise null.
export function bodyBefore(claim, body) {
  const suffix = `\n\n${claim.base.body.trimStart()}`;
  if (body === claim.base.body) return "";
  return !isBlank(claim.base.body) && body.endsWith(suffix) ? body.slice(0, -suffix.length) : null;
}

// The day's page once a claim that landed in `page` holds what was edited since: the claim's frozen text gives way to its
// latest, and what was not touched stays the page's.
export function reconciledClaim(join, page, claim) {
  const edited = Object.fromEntries(claim.touched.map((name) => [name, claim.latest[name]]));
  if (claim.touched.includes("body")) edited.body = join.body(bodyBefore(claim, page.body) ?? page.body, claim.latest.body);
  return normalized({ ...page, ...edited, ...(page.source === "spoken" ? { source: "spoken" } : {}) });
}
