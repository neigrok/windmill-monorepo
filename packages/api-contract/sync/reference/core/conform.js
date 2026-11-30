// A pending write under the replica's registry, whatever registry it was committed under. The sender conforms what it
// pushes (§7.4): it drops only the names the registry retires, so a name a newer registry adds, which an older bundle
// leading a shared store does not know, reaches the server as committed. The views and restores read only declared
// names (§7.6, §7.3 Materialize). Pure and idempotent.

const isPlainObject = (value) => value !== null && typeof value === 'object' && !Array.isArray(value);

// A value without the object properties its domain retires, at any depth, through array items and nested objects. A
// property the domain does not declare, and a value off its domain's shape, are left as they are.
function conformToDomain(domain, value) {
  if (domain === undefined || value === null) return value;
  switch (domain.type) {
    case 'array':
      return Array.isArray(value) ? value.map((item) => conformToDomain(domain.items, item)) : value;
    case 'object':
      return isPlainObject(value) ? Object.fromEntries(Object.entries(value).filter(([key]) => !domain.retired?.includes(key))
        .map(([key, inner]) => [key, conformToDomain(Object.hasOwn(domain.properties, key) ? domain.properties[key] : undefined, inner)])) : value;
    default:
      return value;
  }
}

// A record-shaped `{t, f?, x?}` keeping the fields and texts `keeps(type, name)` answers for; a type the registry does
// not declare keeps them all.
function keeping(delta, registry, keeps) {
  const type = registry.type(delta.t);
  if (type === undefined) return delta;
  const kept = { ...delta };
  for (const registers of ['f', 'x']) {
    if (delta[registers] === undefined) continue;
    const names = Object.entries(delta[registers]).filter(([name]) => keeps(type, name));
    if (names.length) kept[registers] = Object.fromEntries(names);
    else delete kept[registers];
  }
  return kept;
}

// A delta, or any record-shaped `{t, f?, x?}`, keeping only the fields and texts its type declares: what a view draws
// and a restore names.
export function declaredDelta(delta, registry) {
  return keeping(delta, registry, (type, name) => type.field(name) !== undefined);
}

// An intent as a push carries it: a delta without the fields and texts its type retires, gone once it holds neither a
// life nor a field or text; a guard gone with its retired field; each command argument without the object properties
// its domain retires. Every other name stays as committed, for admission.
export function conform(intent, registry) {
  const retires = (type, name) => type.retired?.includes(name) === true;
  const conformed = { ...intent };
  const d = (intent.d ?? []).map((delta) => keeping(delta, registry, (type, name) => !retires(type, name)))
    .filter((delta) => delta.life !== undefined || delta.f !== undefined || delta.x !== undefined);
  const guard = (intent.guard ?? []).filter(({ t, field }) => registry.type(t) === undefined || !retires(registry.type(t), field));
  for (const [key, list] of [['d', d], ['guard', guard]]) {
    if (list.length) conformed[key] = list;
    else delete conformed[key];
  }
  const command = intent.cmd && registry.command(intent.cmd.name);
  const args = intent.cmd?.args;
  if (command && isPlainObject(args)) {
    conformed.cmd = { ...intent.cmd, args: Object.fromEntries(Object.entries(args)
      .map(([name, value]) => [name, conformToDomain(Object.hasOwn(command.args, name) ? command.args[name].domain : undefined, value)])) };
  }
  return conformed;
}
