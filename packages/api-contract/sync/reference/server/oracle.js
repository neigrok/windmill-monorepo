// The reference server as a process, the oracle a server is run beside: one JSON request
// per line on stdin, one canonical JSON answer per line on stdout, over the probe. It serves with the reference's
// own functions and adds no rule of its own. Its clock is the process's (`ProcessState`), so a refused
// admission's ticks stay in it, as they stay in the Rust engine's. It never throws: a request it cannot serve is
// answered {op, error}, naming the request.
//
//   {op: 'seed', state}                                         -> {op, seeded: true}
//   {op: 'push', account, credential?, schema?, serverNow, request} -> {op, response, live}
//   {op: 'call', account, requestId?, tool, args, intents, serverNow} -> {op, result, live}
//   {op: 'pull', account, credential?, schema?, serverNow, request} -> {op, response, live}
//   {op: 'hello', account, credential?, schema?, serverNow}     -> {op, response}
//   {op: 'dump'}                                                -> {op, state}
//   {op: 'digests'}                                             -> {op, digests: {[scope]: {head, rows}}}
//
// `live` is the request's live events in order, {key, frame} for a change and {key, dead: true} for a death; a
// digest's `rows` is the sum over the rows the scope holds, beside the one its head keeps. `schema` is the registry
// version a request's `Sync-Schema` carries where it is not the probe's own; one the server refuses is answered
// before the request is served, with no live events.

import { readFileSync } from 'node:fs';
import { createInterface } from 'node:readline';
import { CONSTANTS } from '../core/constants.js';
import { scopeDigest } from '../core/digest.js';
import { jcs } from '../core/jcs.js';
import { Registry } from '../core/registry.js';
import { ProbeProduct } from '../probe/product.js';
import { hello, pull } from './pull.js';
import { push } from './push.js';
import { serverCall } from './requests.js';
import { ServerState } from './state.js';
import { versionResponse } from './version.js';

const registry = new Registry(JSON.parse(readFileSync(new URL('../../probe.registry.json', import.meta.url), 'utf8')));
const product = new ProbeProduct();
// Limits over CONSTANTS for every request, from the one argument: `node oracle.js '{"PUSH_RESPONSE_MAX_BYTES": 400}'`.
const limits = { ...CONSTANTS, ...JSON.parse(process.argv[2] ?? '{}') };

// The state as a server process holds it, beside the one clock of the process (sync-server.md R-10): every copy an
// admission works on shares that clock, so the ticks of its passes stay whether the copy commits or is dropped
// with a refusal. engine.md §10.3 lets a refused intent's ticks stay or go; the Rust engine keeps them.
class ProcessState extends ServerState {
  #shared;

  constructor(json, shared = { clock: { ...json.clock } }) {
    super(json);
    this.#shared = shared;
    Object.defineProperty(this, 'clock', {
      get: () => this.#shared.clock,
      set: (clock) => {
        this.#shared.clock = clock;
      },
    });
  }

  clone() {
    return new ProcessState(this.toJSON(), this.#shared);
  }
}

let state = null;

function served(request) {
  if (request.op === 'seed') {
    state = new ProcessState(request.state);
    return { seeded: true };
  }
  if (state === null) throw new Error('no state is seeded yet');
  const refused = request.schema === undefined || !['push', 'pull', 'hello'].includes(request.op)
    ? null
    : versionResponse(request.schema, registry.minVersion, { epoch: state.epoch, serverTime: request.serverNow });
  if (refused !== null) return request.op === 'hello' ? { response: refused } : { response: refused, live: [] };
  switch (request.op) {
    case 'push': {
      const out = push({ state, registry, product, account: request.account, credential: request.credential, request: request.request, serverNow: request.serverNow, limits });
      state = out.state;
      return { response: out.response, live: out.live };
    }
    case 'call': {
      const out = serverCall({ state, registry, product, account: request.account, requestId: request.requestId, tool: request.tool, args: request.args, intents: request.intents, serverNow: request.serverNow, limits });
      state = out.state;
      return { result: out.result, live: out.live };
    }
    case 'pull': {
      const out = pull({ state, registry, product, account: request.account, credential: request.credential, request: request.request, serverNow: request.serverNow, limits });
      state = out.state;
      return { response: out.response, live: out.live };
    }
    case 'hello':
      return { response: hello({ state, registry, account: request.account, credential: request.credential, serverTime: request.serverNow }) };
    case 'dump':
      return { state: state.toJSON() };
    case 'digests':
      return { digests: Object.fromEntries(Object.keys(state.scopes).sort().map((key) => [key, { head: state.scopes[key].digest, rows: scopeDigest(state.rowsOf(key)) }])) };
    default:
      throw new Error('no such request');
  }
}

function answer(line) {
  let request;
  try {
    request = JSON.parse(line);
  } catch (error) {
    return jcs({ op: null, error: `the line is not JSON: ${error.message}` });
  }
  const op = typeof request?.op === 'string' ? request.op : null;
  try {
    return jcs({ op, ...served(request) });
  } catch (error) {
    return jcs({ op, error: `${op ?? 'a request with no op'}: ${error?.message ?? String(error)}` });
  }
}

for await (const line of createInterface({ input: process.stdin, crlfDelay: Infinity })) {
  process.stdout.write(`${answer(line)}\n`);
}
