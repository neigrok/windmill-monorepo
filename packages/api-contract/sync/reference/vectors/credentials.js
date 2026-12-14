// envelope/credentials.json: §9.1 the principal a request is served as, from its raw headers as
// received, every occurrence kept. The expected principal is the `account` and `credential` pull, push
// and hello take.

import { principalOf } from '../server/credentials.js';
import { vector } from './fixtures.js';

const SESSIONS = { 's-ann': 'A', 's-ann-phone': 'A', 's-bob': 'B' };

function served(name, headers, sessions = SESSIONS) {
  return vector(name, { headers, sessions }, { principal: principalOf(headers, sessions) });
}

// A token outside the Bearer form, held by a live session of B: the header still resolves to no one.
function outsideTheForm(name, token) {
  return served(name, [['Authorization', `Bearer ${token}`]], { ...SESSIONS, [token]: 'B' });
}

function credentials() {
  return [
    served('no credential is anonymous', [['Accept', 'application/json']]),
    served('cookies other than the session cookie are no credential', [['Cookie', 'theme=dark; lang=en']]),
    served('a session cookie that resolves serves its account', [['Cookie', 'theme=dark; wm_session=s-ann']]),
    served('a Bearer Authorization header that resolves serves its account', [['Authorization', 'Bearer s-bob']]),
    served('header names compare case-insensitively', [['authorization', 'Bearer s-bob']]),
    served('header names fold ASCII case only: a Kelvin sign (U+212A) for the K of Cookie names another header', [['Coo\u212Aie', 'wm_session=s-ann']]),
    served('a session cookie no live session holds does not resolve', [['Cookie', 'wm_session=s-gone']]),
    served('a bare session cookie with no = is a credential that does not resolve', [['Cookie', 'theme=dark; wm_session']]),
    served('an empty session cookie is a credential that does not resolve', [['Cookie', 'wm_session=']]),
    served('a session cookie\'s token is its value verbatim: a quoted token does not resolve', [['Cookie', 'wm_session="s-ann"']]),
    served('space and tab around a session cookie\'s name and value are trimmed (RFC 6265)', [['Cookie', 'theme=dark;\t wm_session = \ts-ann\t ']]),
    served('only space and tab are trimmed: a no-break space around the value stays, so the token does not resolve', [['Cookie', 'wm_session=\u00A0s-ann']]),
    served('a session cookie\'s token is its value verbatim: an escaped token does not resolve', [['Cookie', 'wm_session=s%2Dann']]),
    served('two session cookies in one header do not resolve, even when both name the account', [['Cookie', 'wm_session=s-ann; wm_session=s-ann']]),
    served('two session cookies in two Cookie headers do not resolve', [['Cookie', 'wm_session=s-ann'], ['Cookie', 'wm_session=s-bob']]),
    served('two Authorization headers do not resolve, even when both name the account', [['Authorization', 'Bearer s-ann'], ['Authorization', 'Bearer s-ann-phone']]),
    served('an Authorization header of another shape does not resolve', [['Authorization', 'Basic czphbm4=']]),
    served('a Bearer header without a token does not resolve', [['Authorization', 'Bearer']]),
    served('space and tab around an Authorization value are trimmed', [['Authorization', ' \tBearer s-bob\t ']]),
    served('the Bearer scheme compares in ASCII case', [['Authorization', 'bEARER s-bob']]),
    served('a b64token may end in = padding', [['Authorization', 'Bearer czbob==']], { ...SESSIONS, 'czbob==': 'B' }),
    served('a tab between the scheme and the token is not the form', [['Authorization', 'Bearer\ts-bob']]),
    served('two spaces between the scheme and the token are not the form', [['Authorization', 'Bearer  s-bob']]),
    outsideTheForm('a token holding a line tabulation (U+000B) does not resolve', 's-\u000Bbob'),
    outsideTheForm('a token holding a form feed (U+000C) does not resolve', 's-\u000Cbob'),
    outsideTheForm('a token holding a no-break space (U+00A0) does not resolve', 's-\u00A0bob'),
    outsideTheForm('a token holding a line separator (U+2028) does not resolve', 's-\u2028bob'),
    outsideTheForm('a token holding an ideographic space (U+3000) does not resolve', 's-\u3000bob'),
    outsideTheForm('a token holding a zero width no-break space (U+FEFF) does not resolve', 's-\uFEFFbob'),
    outsideTheForm('a token ending in a no-break space does not resolve: only space and tab are trimmed', 's-bob\u00A0'),
    outsideTheForm('a token holding a character outside b64token does not resolve', 's!bob'),
    outsideTheForm('a token with = before its end does not resolve', 's=bob'),
    outsideTheForm('a token of = padding alone does not resolve: a b64token holds a character before its padding', '='),
    served('a cookie and a header naming one account serve it', [['Cookie', 'wm_session=s-ann'], ['Authorization', 'Bearer s-ann-phone']]),
    served('a cookie and a header naming different accounts do not resolve', [['Cookie', 'wm_session=s-ann'], ['Authorization', 'Bearer s-bob']]),
    served('a malformed cookie beside a header that resolves does not resolve', [['Cookie', 'wm_session'], ['Authorization', 'Bearer s-ann']]),
  ];
}

export function files() {
  return { 'envelope/credentials.json': credentials() };
}
