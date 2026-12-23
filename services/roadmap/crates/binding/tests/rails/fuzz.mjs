// `node fuzz.mjs <seed> <count>`: an admit corpus of rails vectors each changed by one to three draws, as the reference admits them.

import { readFileSync } from 'node:fs';

const reference = new URL('../../../../../../packages/api-contract/sync/reference/', import.meta.url);
const corpus = new URL('../../../../../../packages/api-contract/roadmap/sync/corpus/admit.json', import.meta.url);

const { CONSTANTS } = await import(new URL('core/constants.js', reference));
const { admit } = await import(new URL('server/admit.js', reference));
const { ServerState } = await import(new URL('server/state.js', reference));
const { roadmapRegistry, roadmapProduct } = await import(new URL('vectors/roadmap.js', reference));

const ORIGINS = {
  owner: { kind: 'replica', account: 'A', replica: 'rp_0000000000000000000000000000000a', n: 1 },
  reader: { kind: 'replica', account: 'B', replica: 'rp_0000000000000000000000000000000b', n: 1 },
  door: { kind: 'server', account: 'A' },
};

// splitmix64, as sync_conformance's `Draws` draws.
class Draws {
  constructor(seed) {
    this.state = BigInt.asUintN(64, BigInt(seed));
  }

  draw() {
    this.state = BigInt.asUintN(64, this.state + 0x9e3779b97f4a7c15n);
    let mixed = BigInt.asUintN(64, (this.state ^ (this.state >> 30n)) * 0xbf58476d1ce4e5b9n);
    mixed = BigInt.asUintN(64, (mixed ^ (mixed >> 27n)) * 0x94d049bb133111ebn);
    return mixed ^ (mixed >> 31n);
  }

  below(bound) {
    return bound === 0 ? 0 : Number(this.draw() % BigInt(bound));
  }

  pick(items) {
    return items[this.below(items.length)];
  }
}

// What the corpus writes: each type's ids, each register's values, each command argument's values, the intents' scopes.
function poolsOf(vectors) {
  const pools = { ids: {}, values: {}, args: {}, scopes: new Set() };
  const add = (map, key, value) => {
    map[key] ??= new Map();
    map[key].set(JSON.stringify(value), value);
  };
  const rows = (row) => {
    add(pools.ids, row.t, row.id);
    for (const [field, register] of Object.entries(row.f ?? {})) add(pools.values, `${row.t}.${field}`, register[0]);
  };
  for (const { input } of vectors) {
    for (const scoped of Object.values(input.state.rows ?? {})) scoped.forEach(rows);
    const { intent } = input;
    pools.scopes.add(intent.scope);
    (intent.d ?? []).forEach(rows);
    for (const [name, value] of Object.entries(intent.cmd?.args ?? {})) {
      if (name === 'input') for (const [inner, held] of Object.entries(value)) add(pools.args, `input.${inner}`, held);
      else add(pools.args, name, value);
    }
  }
  const listed = (map) => Object.fromEntries(Object.entries(map).map(([key, values]) => [key, [...values.values()]]));
  return { ids: listed(pools.ids), values: listed(pools.values), args: listed(pools.args), scopes: [...pools.scopes] };
}

// One draw changing a case in place; it names what it changed, or nothing where it found nothing to change.
function change(draws, input, vectors, pools) {
  const { intent } = input;
  const deltas = intent.d ?? [];
  const kinds = ['intent', 'origin', 'scope', 'now'];
  if (deltas.length) kinds.push('life', 'drop', 'value', 'value', 'id', 'id', 'born');
  if (intent.cmd) kinds.push('arg', 'arg', 'arg', 'unarg');

  switch (draws.pick(kinds)) {
    case 'intent': {
      const other = draws.pick(vectors);
      input.intent = structuredClone(other.input.intent);
      input.origin = structuredClone(other.input.origin);
      return `the intent of «${other.name}»`;
    }
    case 'origin': {
      const name = draws.pick(Object.keys(ORIGINS));
      input.origin = structuredClone(ORIGINS[name]);
      return `from the ${name}`;
    }
    case 'scope': {
      intent.scope = draws.pick(pools.scopes);
      return `in ${intent.scope}`;
    }
    case 'now': {
      input.serverNow = draws.pick([1, 2500, 10_000, 1_000_000]);
      return `at ${input.serverNow}`;
    }
    case 'life': {
      const delta = draws.pick(deltas);
      const stamp = delta.life?.[1] ?? delta.born ?? '5000:0:r_aaaaaaaaaaaa';
      const state = delta.life?.[0] === 'alive' ? 'dead' : 'alive';
      delta.life = [state, stamp];
      return `${delta.t} ${JSON.stringify(delta.id)} ${state}`;
    }
    case 'drop': {
      const delta = draws.pick(deltas);
      const fields = Object.keys(delta.f ?? {});
      if (!fields.length) {
        delete delta.life;
        return `${delta.t} ${JSON.stringify(delta.id)} without life`;
      }
      const field = draws.pick(fields);
      delete delta.f[field];
      if (!Object.keys(delta.f).length) delete delta.f;
      return `${delta.t} ${JSON.stringify(delta.id)} without ${field}`;
    }
    case 'value': {
      const delta = draws.pick(deltas);
      const fields = Object.keys(delta.f ?? {});
      if (!fields.length) return null;
      const field = draws.pick(fields);
      const values = pools.values[`${delta.t}.${field}`] ?? [null];
      const value = draws.pick([...values, null]);
      delta.f[field] = [structuredClone(value), delta.f[field][1]];
      return `${delta.t} ${JSON.stringify(delta.id)} ${field} ${JSON.stringify(value)}`;
    }
    case 'id': {
      const delta = draws.pick(deltas);
      const id = draws.pick(pools.ids[delta.t] ?? [delta.id]);
      delta.id = structuredClone(id);
      return `${delta.t} ${JSON.stringify(id)}`;
    }
    case 'born': {
      const delta = draws.pick(deltas);
      if (delta.born === undefined) return null;
      delete delta.born;
      return `${delta.t} ${JSON.stringify(delta.id)} unborn`;
    }
    case 'arg': {
      const names = Object.keys(pools.args).filter((name) => name.startsWith('input.') === ('input' in intent.cmd.args));
      const name = draws.pick(names);
      const value = structuredClone(draws.pick(pools.args[name]));
      if (name.startsWith('input.')) intent.cmd.args.input[name.slice(6)] = value;
      else intent.cmd.args[name] = value;
      return `${intent.cmd.name} ${name} ${JSON.stringify(value).slice(0, 60)}`;
    }
    case 'unarg': {
      const args = 'input' in intent.cmd.args ? intent.cmd.args.input : intent.cmd.args;
      const names = Object.keys(args);
      if (!names.length) return null;
      const name = draws.pick(names);
      delete args[name];
      return `${intent.cmd.name} without ${name}`;
    }
    default:
      throw new Error('a draw names no change');
  }
}

function expected(input) {
  try {
    const outcome = admit({
      state: new ServerState(input.state), registry: roadmapRegistry, product: roadmapProduct, origin: input.origin,
      intent: input.intent, serverNow: input.serverNow, limits: CONSTANTS,
    });
    return { result: outcome.result, state: outcome.state.toJSON() };
  } catch (error) {
    return { thrown: String(error?.message ?? error).slice(0, 200) };
  }
}

const [seed, count] = process.argv.slice(2).map(Number);
const vectors = JSON.parse(readFileSync(corpus, 'utf8'));
const pools = poolsOf(vectors);
const draws = new Draws(seed);
const cases = [];
for (let index = 0; index < count; index += 1) {
  const base = draws.pick(vectors);
  const input = structuredClone(base.input);
  const changes = [];
  const wanted = 1 + draws.below(3);
  while (changes.length < wanted) {
    const changed = change(draws, input, vectors, pools);
    if (changed) changes.push(changed);
  }
  const name = `${seed}/${index} «${base.name}»: ${changes.join('; ')}`;
  cases.push({ name, input, expect: expected(input) });
}
process.stdout.write(JSON.stringify(cases));
