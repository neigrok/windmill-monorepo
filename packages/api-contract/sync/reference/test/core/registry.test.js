import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import { composeRegistry } from '../../core/composition.js';
import { mintId, seededId } from '../../core/derive.js';
import { Registry, RegistryError, isPortablePattern } from '../../core/registry.js';

const CONTRACT = fileURLToPath(new URL('../../../', import.meta.url));
const read = (name) => JSON.parse(readFileSync(`${CONTRACT}${name}`, 'utf8'));
const SCHEMA = read('registry.schema.json');
const PROBE = read('probe.registry.json');
// The registries the products ship: every registry file but the test-only probe's.
const PRODUCTS = readdirSync(CONTRACT).filter((name) => name.endsWith('.registry.json') && name !== 'probe.registry.json').sort().map(read);
// The registries a deployment composes (§2.4): composition.json names them.
const COMPOSITION = read('composition.json');
const COMPOSED = COMPOSITION.registries.map(read);
// A product's rails (roadmap-service.md and gym-service.md §6.1): their composition and its registry, beside its contract.
const readRails = (product, name) => JSON.parse(readFileSync(`${CONTRACT}../${product}/sync/${name}`, 'utf8'));

// The JSON Schema 2020-12 keywords registry.schema.json uses, and no others: a failed keyword throws.
function errorsOf(schema, value, path = '$', root = schema) {
  if (schema === true) return [];
  if (schema === false) return [`${path}: nothing is allowed here`];
  const errors = [];
  const add = (message) => errors.push(`${path}: ${message}`);
  const typeOf = (v) => (v === null ? 'null' : Array.isArray(v) ? 'array' : Number.isInteger(v) ? 'integer' : typeof v);
  const known = new Set(['$schema', '$id', 'title', 'description', '$defs', '$ref', 'type', 'properties', 'required', 'additionalProperties',
    'propertyNames', 'enum', 'const', 'pattern', 'minimum', 'exclusiveMinimum', 'exclusiveMaximum', 'minItems', 'minLength', 'minProperties', 'uniqueItems', 'items', 'oneOf', 'allOf', 'if', 'then', 'not']);
  for (const keyword of Object.keys(schema)) if (!known.has(keyword)) throw new Error(`the test validator lacks ${keyword}`);
  if (schema.$ref) {
    const target = schema.$ref.replace('#/', '').split('/').reduce((node, key) => node[key], root);
    errors.push(...errorsOf(target, value, path, root));
  }
  if (schema.type !== undefined) {
    const actual = typeOf(value);
    const fits = schema.type === actual || (schema.type === 'number' && actual === 'integer');
    if (!fits) return [...errors, `${path}: expected ${schema.type}, got ${actual}`];
  }
  if (schema.const !== undefined && JSON.stringify(schema.const) !== JSON.stringify(value)) add(`expected ${JSON.stringify(schema.const)}`);
  if (schema.enum && !schema.enum.some((option) => JSON.stringify(option) === JSON.stringify(value))) add(`not one of ${JSON.stringify(schema.enum)}`);
  if (typeof value === 'string' && schema.pattern && !new RegExp(schema.pattern, 'u').test(value)) add(`does not match ${schema.pattern}`);
  if (typeof value === 'string' && schema.minLength !== undefined && [...value].length < schema.minLength) add(`shorter than ${schema.minLength}`);
  if (typeof value === 'number') {
    if (schema.minimum !== undefined && value < schema.minimum) add(`below ${schema.minimum}`);
    if (schema.exclusiveMinimum !== undefined && value <= schema.exclusiveMinimum) add(`not above ${schema.exclusiveMinimum}`);
    if (schema.exclusiveMaximum !== undefined && value >= schema.exclusiveMaximum) add(`not below ${schema.exclusiveMaximum}`);
  }
  if (Array.isArray(value)) {
    if (schema.minItems !== undefined && value.length < schema.minItems) add(`fewer than ${schema.minItems} items`);
    if (schema.uniqueItems && new Set(value.map((item) => JSON.stringify(item))).size !== value.length) add('items repeat');
    if (schema.items) value.forEach((item, index) => errors.push(...errorsOf(schema.items, item, `${path}[${index}]`, root)));
  }
  if (typeOf(value) === 'object') {
    const keys = Object.keys(value);
    if (schema.minProperties !== undefined && keys.length < schema.minProperties) add(`fewer than ${schema.minProperties} properties`);
    for (const key of schema.required ?? []) if (!keys.includes(key)) add(`missing ${key}`);
    for (const key of keys) {
      if (schema.propertyNames) errors.push(...errorsOf(schema.propertyNames, key, `${path}{${key}}`, root));
      if (schema.properties && Object.hasOwn(schema.properties, key)) errors.push(...errorsOf(schema.properties[key], value[key], `${path}.${key}`, root));
      else if (schema.additionalProperties !== undefined) errors.push(...errorsOf(schema.additionalProperties, value[key], `${path}.${key}`, root));
    }
  }
  for (const part of schema.allOf ?? []) errors.push(...errorsOf(part, value, path, root));
  if (schema.oneOf) {
    const matches = schema.oneOf.filter((option) => errorsOf(option, value, path, root).length === 0).length;
    if (matches !== 1) add(`matches ${matches} of oneOf`);
  }
  if (schema.not && errorsOf(schema.not, value, path, root).length === 0) add('matches not');
  if (schema.if !== undefined && errorsOf(schema.if, value, path, root).length === 0 && schema.then) errors.push(...errorsOf(schema.then, value, path, root));
  return errors;
}

function broken(edit) {
  const copy = structuredClone(PROBE);
  edit(copy);
  return copy;
}

const card = (registry) => registry.types.find((type) => type.type === 'card');
const command = (registry, name) => registry.commands.find((entry) => entry.name === name);

test('the probe registry is valid against registry.schema.json', () => {
  assert.deepEqual(errorsOf(SCHEMA, PROBE), []);
});

test('registry.schema.json refuses broken registries', () => {
  const cases = {
    'no types': broken((r) => delete r.types),
    'capture without scoped effects': broken((r) => delete command(r, 'probe.capture').scopedEffects),
    'capture with arguments': broken((r) => { command(r, 'probe.capture').args.id = { type: 'ref<card>' }; }),
    'unknown engine command': broken((r) => { command(r, 'probe.capture').engine = 'replay'; }),
    'false scoped effects': broken((r) => { command(r, 'probe.capture').scopedEffects = false; }),
    'a restore without predictions': broken((r) => { delete command(r, 'probe.restore').predicts; }),
    'a restore with typed references': broken((r) => { command(r, 'probe.restore').refPaths = [{ path: ['x'], type: 'card', scope: { kind: 'origin' } }]; }),
    'an inverse command without scoped effects': broken((r) => { delete command(r, 'probe.unbranch').scopedEffects; }),
    'an inverse command with another argument': broken((r) => { command(r, 'probe.unbranch').args.evidence = { type: 'json' }; }),
    'an inverse engine command': broken((r) => { command(r, 'probe.unbranch').engine = 'restore'; }),
    'an unknown identity class': broken((r) => { card(r).identity = 'random'; }),
    'a ranked field without ranks': broken((r) => { delete card(r).fields.tier.rank; }),
    'a serial field written by clients': broken((r) => { r.types.find((t) => t.type === 'lap').fields.no.writer = 'client'; }),
    'a minted type without an id space': broken((r) => { delete card(r).idSpace; }),
    'an unknown field kind': broken((r) => { card(r).fields.title.kind = 'counter'; }),
    'a singleton with life': broken((r) => { r.types.find((t) => t.type === 'meta').life = true; }),
    'a tuple key of one part': broken((r) => { r.types.find((t) => t.type === 'link').key.tuple.pop(); }),
    'a malformed argument type': broken((r) => { command(r, 'probe.start').args.id.type = 'ref<Run>'; }),
    'an unknown type property': broken((r) => { card(r).colour = 'red'; }),
    'a parent without a ref': broken((r) => { delete r.types.find((t) => t.type === 'lap').fields.runId.ref; }),
    'a derived type without its rule': broken((r) => { delete r.types.find((t) => t.type === 'tag').derive; }),
    'an unanchored id pattern': broken((r) => { card(r).idPattern = '[a-z]+'; }),
    'a quantum of zero': broken((r) => { card(r).fields.size.domain.quantum = 0; }),
    'a quantum above 1 that is not an integer': broken((r) => { card(r).fields.size.domain.quantum = 2.5; }),
    'a quantum on the field rather than its number domain': broken((r) => { card(r).fields.size.quantum = 0.01; }),
    'a quantum on a string domain': broken((r) => { card(r).fields.title.domain.quantum = 1; }),
    'a product code that is not kebab-case': broken((r) => { r.products.probe.codes = ['Bad_Code']; }),
    'a whole put on a minted type': broken((r) => { card(r).wholePut = true; }),
    'a whole put on a keyed type without life': broken((r) => { r.types.find((t) => t.type === 'mark').wholePut = true; }),
    'a keyed type that is revivable': broken((r) => { r.types.find((t) => t.type === 'link').revivable = true; }),
    'a whole put type with a client field that is not lww': broken((r) => { r.types.find((t) => t.type === 'fact').fields.at.kind = 'fww'; }),
    'a whole put type with a server-written text field': broken((r) => { Object.assign(r.types.find((t) => t.type === 'fact').fields, { note: { kind: 'text', writer: 'server', unit: 'bytes', max: 40 } }); }),
    'a minted type without its mint': broken((r) => { delete card(r).mint; }),
    'a mint alphabet of one character': broken((r) => { card(r).mint.alphabet = 'a'; }),
    'an opens field a client writes': broken((r) => { r.types.find((t) => t.type === 'meta').fields.visibility.writer = 'client'; }),
    'a beforePull command that is not server-internal': broken((r) => { command(r, 'probe.tick').serverInternal = false; }),
    'an order field on a keyed type': broken((r) => { r.types.find((t) => t.type === 'day').fields.ord = { kind: 'lww', writer: 'client', domain: { type: 'fracKey' } }; }),
    'a governing type with scoped ids': broken((r) => { r.types.find((t) => t.type === 'board').idSpace = 'scope'; }),
    'a bound without its unit': broken((r) => { delete card(r).fields.title.unit; }),
    'a string domain bound without its unit': broken((r) => { delete command(r, 'probe.start').args.label.domain.unit; }),
    'a pattern outside printable ASCII': broken((r) => { card(r).idPattern = '^[a-zé]{8,64}$'; }),
    'an order field on a singleton': broken((r) => { r.types.find((t) => t.type === 'meta').fields.ord = { kind: 'lww', writer: 'client', domain: { type: 'fracKey' } }; }),
  };
  for (const [name, registry] of Object.entries(cases)) assert.notDeepEqual(errorsOf(SCHEMA, registry), [], name);
});

test('the Registry refuses what the schema cannot express', () => {
  const cases = {
    'capture without scoped effects': broken((r) => delete command(r, 'probe.capture').scopedEffects),
    'capture with arguments': broken((r) => { command(r, 'probe.capture').args.id = { type: 'ref<card>' }; }),
    'unknown engine command': broken((r) => { command(r, 'probe.capture').engine = 'replay'; }),
    'false scoped effects': broken((r) => { command(r, 'probe.capture').scopedEffects = false; }),
    'a restore of a governing type': broken((r) => { command(r, 'probe.restore').predicts.push('board'); }),
    'a restore of a type in another scope': broken((r) => { command(r, 'probe.restore').predicts.push('meta'); }),
    'an inverse command with an optional input': broken((r) => { command(r, 'probe.unbranch').args.input.optional = true; }),
    'unknown scoped prediction type': broken((r) => { command(r, 'probe.capture').predicts.push('missing'); }),
    'a ref to an unknown type': broken((r) => { card(r).fields.attachment.ref = 'ghost'; }),
    'origins without replica': broken((r) => { card(r).origins = ['server']; }),
    'a revivable type whose dead rows are spent': broken((r) => { card(r).revivable = true; }),
    'serialNext naming an unknown field': broken((r) => { r.types.find((t) => t.type === 'lap').fields.no.serialNext = ['ghost']; }),
    'a server-internal command a replica may call': broken((r) => { command(r, 'probe.tick').origins = ['replica', 'server']; }),
    'a mint whose ids miss idPattern': broken((r) => { card(r).mint.length = 4; }),
    'a mint alphabet outside idPattern': broken((r) => { card(r).mint.alphabet = 'ab!'; }),
    'opens on a field of a product-scope type': broken((r) => { card(r).fields.claim.opens = ['x']; card(r).fields.claim.writer = 'server'; }),
    'opens values outside the domain': broken((r) => { r.types.find((t) => t.type === 'meta').fields.visibility.opens = ['secret']; }),
    'a default off the field\'s domain': broken((r) => { card(r).fields.size.default = 1.005; }),
    'a default on a serial field': broken((r) => { r.types.find((t) => t.type === 'lap').fields.no.default = 1; }),
    'a product code that is an engine code': broken((r) => { r.products.probe.codes = ['stale']; }),
    'a whole put on a type with a text field': broken((r) => { Object.assign(r.types.find((t) => t.type === 'fact').fields, { note: { kind: 'text', writer: 'client', unit: 'bytes', max: 40 } }); }),
    'a whole put type with a client field that is not lww': broken((r) => { r.types.find((t) => t.type === 'fact').fields.at.kind = 'const'; }),
    'a command that predicts a whole put type': broken((r) => { command(r, 'probe.start').predicts.push('fact'); }),
    'a quantum that is neither an integer nor 1/k': broken((r) => { card(r).fields.size.domain.quantum = 0.3; }),
    'a key that names its own type': broken((r) => { r.types.find((t) => t.type === 'mark').key.ref = 'mark'; }),
    'two keys that name each other': broken((r) => {
      r.types.find((t) => t.type === 'mark').key.ref = 'link';
      r.types.find((t) => t.type === 'link').key.tuple[0].ref = 'mark';
    }),
    'a tuple key part that leads back to its own type': broken((r) => { r.types.find((t) => t.type === 'link').key.tuple[1].ref = 'link'; }),
    'a string domain bound without its unit': broken((r) => { delete command(r, 'probe.start').args.label.domain.unit; }),
    'an idPattern with a dot': broken((r) => { r.types.find((t) => t.type === 'run').idPattern = '^.{8,64}$'; }),
    'a domain pattern with a class escape': broken((r) => { card(r).fields.attachment.domain.properties.id.pattern = '^\\S{8,64}$'; }),
    'a keyPattern with a negated class': broken((r) => { r.products.probe.device.picture.keyPattern = '^picture:[^/]{8,64}$'; }),
  };
  for (const [name, registry] of Object.entries(cases)) assert.throws(() => new Registry(registry), RegistryError, name);
});

test('§2.4 patterns: only the portable subset, which every dialect reads alike, repeat counts at most 65 535', () => {
  const patterns = [
    '^b_[0-9a-f]{8}$', '^[A-Za-z0-9_-]{8,64}$', '^[-a]$', '^(?:ab|cd)+$', '^(a|b)?c{2,}$', '^a\\.b\\/c$', '^[\\]\\-]$',
    'b_[0-9a-f]{8}$', '^b_[0-9a-f]{8}', '^a|b$', '^.{1,64}$', '^\\s+$', '^\\d+$', '^\\w+$', '^a\\b$', '^\\_$',
    '^[^/]+$', '^[]$', '^[z-a]$', '^[a-b-c]$', '^[a--]$', '^[a&&b]$', '^[[a]]$', '^a+?$', '^a**$', '^a{3,2}$', '^a{,2}$',
    '^(?=a)a$', '^(a)\\1$', '^a$b$', '^é$', '^a\\$',
    '^a{65535}$', '^a{1,65535}$', '^[a:]$', '^a{65536}$', '^a{2,65536}$', '^[:a]$', '^[\\--a]$',
  ];
  assert.deepEqual(patterns.map(isPortablePattern), [
    true, true, true, true, true, true, true,
    false, false, false, false, false, false, false, false, false,
    false, false, false, false, false, false, false, false, false, false, false,
    false, false, false, false, false,
    true, true, true, false, false, false, false,
  ]);
});

test('the Registry, like the schema, keeps a governing type global', () => {
  assert.throws(() => new Registry(broken((r) => { r.types.find((type) => type.type === 'board').idSpace = 'scope'; })), RegistryError);
});

test('the Registry, like the schema, keeps order fields on minted and derived types', () => {
  const order = { kind: 'lww', writer: 'client', domain: { type: 'fracKey' } };
  for (const t of ['day', 'meta']) {
    assert.throws(() => new Registry(broken((r) => { r.types.find((type) => type.type === t).fields.ord = order; })), RegistryError, t);
  }
});

test('scope references map to registry scope kinds', () => {
  const registry = new Registry(PROBE);
  assert.deepEqual(
    ['self/probe', 'self/overlay/b_00000001', 'tree/b_00000001', 'device/probe', 'self/gym', 'tree/', 'self/overlay/', 'other/x'].map((ref) => registry.scopeKindOf(ref)),
    ['product:probe', 'overlay', 'tree', 'device', null, null, null, null],
  );
  assert.deepEqual(
    ['tree/b_0000\u000001', 'self/overlay/b_0000\u000001', 'tree/b_0000/0001', 'self/overlay/b_0000/0001'].map((ref) => registry.scopeKindOf(ref)),
    [null, null, null, null],
  );
  assert.deepEqual(['self/probe', 'tree/b_00000001', 'self/overlay/b_00000001', 'device/probe'].map((ref) => registry.productOfRef(ref)), ['probe', 'probe', 'probe', 'probe']);
});

test('the registry exposes the opening field and the before-pull commands', () => {
  const registry = new Registry(PROBE);
  assert.deepEqual(registry.opening, { type: 'meta', id: 'meta', field: 'visibility', values: ['unlisted', 'public'] });
  assert.deepEqual(registry.beforePullCommands('product:probe').map((entry) => entry.name), ['probe.tick']);
  assert.deepEqual(registry.beforePullCommands('tree'), []);
});

test('the product registries are gym, journal and roadmap, each valid against registry.schema.json and the Registry', () => {
  assert.deepEqual(PRODUCTS.map((registry) => registry.registry), ['gym', 'journal', 'roadmap']);
  for (const registry of PRODUCTS) {
    assert.deepEqual(errorsOf(SCHEMA, registry), [], registry.registry);
    assert.doesNotThrow(() => new Registry(registry), registry.registry);
  }
});

// A deployment composes the registries composition.json names into one registry: one version, the version every
// request carries (§9.1), and no product, type, command or refusal code a second registry declares again. It names
// gym, journal and roadmap (§2.4).
test('composition.json names the composed registries: gym, journal and roadmap, each a product registry', () => {
  assert.deepEqual(Object.keys(COMPOSITION).sort(), ['composition', 'registries']);
  assert.deepEqual(COMPOSITION.registries, ['gym.registry.json', 'journal.registry.json', 'roadmap.registry.json']);
  for (const name of COMPOSITION.registries) assert.ok(PRODUCTS.some((registry) => `${registry.registry}.registry.json` === name), name);
});

// So a product registry joins the composition without a rename, no two product registries, composed or not, declare a
// name twice.
test('the composed registries declare one version, and no product registry declares a name another does', () => {
  assert.deepEqual(COMPOSED.map((registry) => [registry.version, registry.minVersion]), [[16, 16], [16, 16], [16, 16]]);
  const names = (pick) => PRODUCTS.flatMap(pick);
  const codes = names((r) => Object.values(r.products).flatMap((product) => product.codes ?? []));
  for (const declared of [names((r) => Object.keys(r.products)), names((r) => r.types.map((t) => t.type)), names((r) => r.commands.map((c) => c.name)), codes]) {
    assert.deepEqual(declared.filter((name, index) => declared.indexOf(name) !== index), []);
  }
});

// Roadmap's rails compose roadmap's registry alone. It continues the shared numbering, at version 18 and minimum 17, so
// every behaviour a client gates by version holds, and it is the shared roadmap registry with folders added (the `folder`
// type, `tree.folder` and the restore of a folder) and the server's `roadmap.createRoadmap`, which no replica sends.
test('roadmap\'s rails compose their registry alone at version 18, minimum 17: the shared roadmap registry with folders and the server\'s createRoadmap', () => {
  const composition = readRails('roadmap', 'composition.json');
  assert.deepEqual(composition, { composition: 'roadmap', registries: ['roadmap.registry.json'] });
  const rails = readRails('roadmap', 'roadmap.registry.json');
  assert.deepEqual(errorsOf(SCHEMA, rails), []);
  assert.doesNotThrow(() => new Registry(composeRegistry(composition, { 'roadmap.registry.json': rails })));

  const unfoldered = structuredClone(rails);
  unfoldered.types = unfoldered.types.filter((type) => type.type !== 'folder');
  delete unfoldered.types.find((type) => type.type === 'tree').fields.folder;
  const restore = unfoldered.commands.find((command) => command.name === 'roadmap.restore');
  restore.predicts = restore.predicts.filter((type) => type !== 'folder');
  unfoldered.commands = unfoldered.commands.filter((command) => command.name !== 'roadmap.createRoadmap');
  const shared = PRODUCTS.find((registry) => registry.registry === 'roadmap');
  assert.deepEqual(unfoldered, { ...shared, $schema: '../../sync/registry.schema.json', version: 18, minVersion: 17 });

  assert.deepEqual(rails.types.find((type) => type.type === 'folder'), {
    type: 'folder', scope: 'product:roadmap', identity: 'minted', idSpace: 'scope', idPattern: '^f_[0-9a-f]{16}$',
    mint: { prefix: 'f_', alphabet: '0123456789abcdef', length: 16 }, life: true, revivable: false, deadRows: 'keep', origins: ['replica', 'server'], cap: 200,
    fields: {
      name: { kind: 'lww', writer: 'client', unit: 'chars', min: 1, max: 200, domain: { type: 'string' } },
      guide: { kind: 'lww', writer: 'client', unit: 'chars', max: 5000, domain: { type: 'string' }, default: '' },
    },
  });
  assert.deepEqual(rails.types.find((type) => type.type === 'tree').fields.folder,
    { kind: 'lww', writer: 'client', ref: 'folder', domain: { type: 'string', nullable: true }, default: null });
  const created = rails.commands.find((command) => command.name === 'roadmap.createRoadmap');
  assert.deepEqual([created.origins, Object.keys(created.args), created.predicts],
    [['server'], ['tree', 'title', 'folder', 'kinds'], ['tree', 'meta', 'kind']]);
});

// Gym's rails compose gym's registry alone, at version 17 and minimum 17: the shared gym registry with the conversation a
// proposal names declared a ref. It is no parent, so a proposal may name a conversation that no longer exists.
test('gym\'s rails compose their registry alone at version 17, minimum 17: the shared gym registry with a proposal\'s threadId a ref and no parent', () => {
  const composition = readRails('gym', 'composition.json');
  assert.deepEqual(composition, { composition: 'gym', registries: ['gym.registry.json'] });
  const rails = readRails('gym', 'gym.registry.json');
  assert.deepEqual(errorsOf(SCHEMA, rails), []);
  assert.doesNotThrow(() => new Registry(composeRegistry(composition, { 'gym.registry.json': rails })));

  const unlinked = structuredClone(rails);
  for (const name of ['proposal', 'workoutProposal']) {
    const { threadId } = unlinked.types.find((type) => type.type === name).fields;
    assert.deepEqual(threadId, { kind: 'lww', writer: 'server', ref: 'thread', domain: { type: 'string', pattern: '^[A-Za-z0-9_-]{8,64}$', nullable: true } });
    delete threadId.ref;
  }
  const shared = PRODUCTS.find((registry) => registry.registry === 'gym');
  assert.deepEqual(unlinked, { ...shared, $schema: '../../sync/registry.schema.json', version: 17, minVersion: 17 });
});

// Journal's rails compose journal's registry alone, at version 17 and minimum 17: the shared journal registry with one more
// device row, the unsent page of a day, which never leaves the device, and with what a clearing had seen: the page a save
// names in `over`, and the page a clearing was made on in `clearedOver` (A.3).
test('journal\'s rails compose their registry alone at version 17, minimum 17: the shared journal registry with the unsent page\'s device row, a save\'s over and a page\'s clearedOver', () => {
  const composition = readRails('journal', 'composition.json');
  assert.deepEqual(composition, { composition: 'journal', registries: ['journal.registry.json'] });
  const rails = readRails('journal', 'journal.registry.json');
  assert.deepEqual(errorsOf(SCHEMA, rails), []);
  assert.doesNotThrow(() => new Registry(composeRegistry(composition, { 'journal.registry.json': rails })));

  const { unsentPage, ...device } = rails.products.journal.device;
  const scale = { type: 'number', integer: true, min: 0, max: 10, nullable: true };
  const stamp = {
    type: 'object', required: ['ms', 'counter', 'actor'],
    properties: {
      ms: { type: 'number', integer: true, min: 0, max: 9007199254740991 },
      counter: { type: 'number', integer: true, min: 0, max: 4294967295 },
      actor: { type: 'string', unit: 'bytes', max: 64 },
    },
  };
  const base = {
    type: 'object', required: [],
    properties: { rev: { type: 'number', integer: true, min: 0, max: 9007199254740991 }, text: { type: 'string' } },
  };
  assert.deepEqual(unsentPage, {
    keyPattern: '^unsentPage:[0-9]{4}-[0-9]{2}-[0-9]{2}$',
    localOnly: true,
    value: {
      type: 'object', required: ['latest', 'stamp', 'seen', 'over'],
      properties: {
        latest: {
          type: 'object', required: ['body', 'mood', 'energy', 'source'],
          properties: { body: { type: 'string' }, mood: scale, energy: scale, source: { type: 'string', enum: ['typed', 'spoken'] } },
        },
        stamp, seen: { type: 'array', items: stamp }, over: { type: 'array', items: base },
      },
    },
  });

  const earlier = structuredClone({ ...rails, products: { journal: { ...rails.products.journal, device } } });
  const { args } = earlier.commands.find((command) => command.name === 'journal.savePage');
  const { fields } = earlier.types.find((type) => type.type === 'page');
  assert.deepEqual(args.over, { type: 'json', domain: { ...stamp, nullable: true } });
  assert.deepEqual(fields.clearedOver, { kind: 'lww', writer: 'server', domain: { ...stamp, nullable: true } });
  delete args.over;
  delete fields.clearedOver;

  const shared = PRODUCTS.find((registry) => registry.registry === 'journal');
  assert.deepEqual(earlier, { ...shared, $schema: '../../sync/registry.schema.json', version: 17, minVersion: 17 });
});

test('gym authoritative metadata preserves server writers, frozen values and unknown creation counts', () => {
  const gym = PRODUCTS.find((registry) => registry.registry === 'gym');
  const fields = (name) => gym.types.find((type) => type.type === name).fields;
  assert.deepEqual({
    revision: fields('routine').revision,
    createdEntries: fields('routine').createdEntries,
    baseRevision: fields('proposal').baseRevision,
    baseName: fields('proposal').baseName,
    changeCount: fields('proposal').changeCount,
    updatedAt: fields('note').updatedAt,
    planRevision: fields('session').planRevision,
    routineRevision: fields('session').routineRevision,
    workoutBaseRevision: fields('workoutProposal').baseRevision,
    workoutChangeCount: fields('workoutProposal').changeCount,
  }, {
    revision: { kind: 'lww', writer: 'server', domain: { type: 'number', integer: true, min: 1, max: 2147483647 } },
    createdEntries: { kind: 'const', writer: 'server', domain: { type: 'number', integer: true, min: 0, max: 2147483647 } },
    baseRevision: { kind: 'const', writer: 'server', domain: { type: 'number', integer: true, min: 1, max: 2147483647 } },
    baseName: { kind: 'const', writer: 'server', unit: 'bytes', max: 240, domain: { type: 'string' } },
    changeCount: { kind: 'const', writer: 'server', domain: { type: 'number', integer: true, min: 0, max: 2147483647 } },
    updatedAt: { kind: 'lww', writer: 'server', domain: { type: 'number', integer: true, min: 0 } },
    planRevision: { kind: 'lww', writer: 'server', domain: { type: 'number', integer: true, min: 1, max: 2147483647 } },
    routineRevision: { kind: 'const', writer: 'server', domain: { type: 'number', integer: true, min: 1, max: 2147483647 } },
    workoutBaseRevision: { kind: 'const', writer: 'server', domain: { type: 'number', integer: true, min: 1, max: 2147483647 } },
    workoutChangeCount: { kind: 'const', writer: 'server', domain: { type: 'number', integer: true, min: 0, max: 2147483647 } },
  });
});

test('gym creation receipts keep independent string identities and exact server snapshots after routine death', () => {
  const gym = PRODUCTS.find((registry) => registry.registry === 'gym');
  const receiptIndex = gym.types.findIndex((type) => type.type === 'routineCreation');
  assert.equal(gym.types[receiptIndex - 1].type, 'routine');
  assert.deepEqual(gym.types[receiptIndex], {
    type: 'routineCreation',
    scope: 'product:gym',
    identity: 'keyed',
    idPattern: gym.types[receiptIndex - 1].idPattern,
    life: false,
    origins: ['replica', 'server'],
    fields: { snapshot: { kind: 'const', writer: 'server', domain: { type: 'json' } } },
  });
});

// D-8: a type that declares seeded ids fits its widest seeded id, a seed at the bound and the largest ordinal, in its id
// pattern, in every product registry.
test('every seeded type of every product fits its widest seeded id in its pattern', () => {
  const seeded = PRODUCTS.flatMap((json) => [...new Registry(json).types.values()]).filter((type) => type.seeded);
  for (const type of seeded) {
    assert.doesNotThrow(() => seededId(type, 'Z'.repeat(type.seeded.seedMax), type.seeded.ordinalMax), type.type);
  }
});

// A.2: every minted gym type is seeded.
test('every minted gym type is seeded', () => {
  const gym = new Registry(PRODUCTS.find((json) => json.registry === 'gym'));
  const minted = [...gym.types.values()].filter((type) => type.identity === 'minted');
  assert.deepEqual(minted.filter((type) => type.seeded).map((type) => type.type), minted.map((type) => type.type));
  assert.deepEqual(minted.map((type) => type.type), ['routine', 'exercise', 'session', 'set', 'note', 'proposal', 'workoutProposal', 'thread', 'message']);
});

test('Unicode ID domains round-trip and mint whole scalar values', () => {
  const document = read('corpus/registry/refusals.json').find((v) => v.name === 'a mint draws Unicode scalars within the id domain').input.registry;
  assert.deepEqual(errorsOf(SCHEMA, document), []);
  const registry = new Registry(document);
  const type = registry.type('node');
  assert.equal(mintId(type, (size) => { assert.equal(size, 2); return 1; }), '界' + '🚀'.repeat(127));
  for (const change of [
    (t) => { t.idDomain.nullable = false; }, (t) => { t.idDomain.unit = 'bytes'; },
    (t) => { delete t.idDomain.max; }, (t) => { t.idDomain.min = 0; },
    (t) => { t.idDomain.max = 2 ** 53; }, (t) => { t.idPattern = '^a+$'; },
    (t) => { t.key = { ref: 'kind' }; }, (t) => { t.identity = 'minted'; },
    (t) => { t.idSpace = 'global'; }, (t) => { t.singletonId = 'node'; },
  ]) {
    const invalid = structuredClone(document);
    change(invalid.types[0]);
    assert.notDeepEqual(errorsOf(SCHEMA, invalid), []);
    assert.throws(() => new Registry(invalid), RegistryError);
  }
});
