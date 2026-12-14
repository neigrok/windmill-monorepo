// envelope/bodies.json: a body the server refuses as it parses it, before reading its shape, on every endpoint
// (400 malformed): a key repeated in one object, arrays and objects nested deeper than 1000, a number literal that is
// not a finite double or a nonzero one that rounds to zero, a string holding a lone surrogate.

import { parseBody } from '../core/wire.js';
import { vector } from './fixtures.js';

function read(name, body) {
  return vector(name, { body }, { malformed: parseBody(body) === undefined });
}

function bodies() {
  return [
    read('distinct keys parse', '{"a":1,"b":2}'),
    read('one key in two objects parses', '[{"a":1},{"a":2}]'),
    read('a key repeated in one object is malformed', '{"scopes":[],"scopes":[]}'),
    read('a key repeated through an escape is malformed: "\\u0061" is "a"', '{"a":1,"\\u0061":2}'),
    read('arrays nested 1000 deep parse', `${'['.repeat(1000)}${']'.repeat(1000)}`),
    read('arrays nested 1001 deep are malformed', `${'['.repeat(1001)}${']'.repeat(1001)}`),
    read('objects and arrays nested 1000 deep parse', `${'{"a":['.repeat(500)}${']}'.repeat(500)}`),
    read('objects and arrays nested 1001 deep are malformed', `${'{"a":['.repeat(500)}{}${']}'.repeat(500)}`),
    read('a number beyond a finite double is malformed', '{"n":1e400}'),
    read('a nonzero number that rounds to zero is malformed', '{"n":1e-400}'),
    read('a zero written with a large exponent parses', '{"n":0e-400}'),
    read('an escaped lone surrogate is malformed', '{"s":"\\ud800"}'),
    read('an escaped surrogate pair parses', '{"s":"\\ud83d\\ude00"}'),
  ];
}

export function files() {
  return { 'envelope/bodies.json': bodies() };
}
