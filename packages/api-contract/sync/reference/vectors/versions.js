// envelope/versions.json: the registry version a request carries (`Sync-Schema`, or the live upgrade's `schema`
// parameter) as its HTTP framework presents it, null when it carries none. The expected refusal is the first check's
// answer: `malformed` (400), `upgrade-required` (426), or null when the request goes on to the next.

import { versionRefusal } from '../server/version.js';
import { vector } from './fixtures.js';

function carried(name, version, minSchema = 2) {
  return vector(name, { version, minSchema }, { refusal: versionRefusal(version, minSchema) });
}

function versions() {
  return [
    carried('a version above minSchema is served', '6'),
    carried('a version at minSchema is served', '2'),
    carried('a version below minSchema must upgrade', '1'),
    carried('zero must upgrade', '0'),
    carried('a negative version is a JSON integer below minSchema: it must upgrade', '-6'),
    carried('minus zero is a JSON integer, zero: it must upgrade', '-0'),
    carried('the greatest safe integer is served', '9007199254740991'),
    carried('the least safe integer must upgrade', '-9007199254740991'),
    carried('a version past the safe-integer range is malformed', '9007199254740992'),
    carried('a negative version past the safe-integer range is malformed', '-9007199254740992'),
    carried('a version of 400 digits is malformed', `1${'0'.repeat(399)}`),
    carried('no version is malformed', null),
    carried('an empty version is malformed', ''),
    carried('a leading zero is not a JSON integer: malformed', '06'),
    carried('a plus sign is not a JSON integer: malformed', '+6'),
    carried('a lone minus sign is malformed', '-'),
    carried('a fraction is malformed, even a whole one', '6.0'),
    carried('an exponent is malformed', '1e1'),
    carried('a hexadecimal version is malformed', '0x6'),
    carried('space around the version is no part of a JSON integer: malformed', ' 6'),
    carried('a digit of another script is malformed: ARABIC-INDIC DIGIT SIX', '٦'),
    carried('a fullwidth digit is malformed', '６'),
  ];
}

export function files() {
  return { 'envelope/versions.json': versions() };
}
