// §7.4 conformance: a pending write as the replica's registry declares it, whatever registry it was committed under.
// The sender conforms what it pushes, and the views draw a pending delta as conformance leaves it (§7.6). A type or
// command the registry does not declare, and an engine command's fixed arguments, are left as they are, for
// admission to refuse. Pure and idempotent.

const isPlainObject = (value) => value !== null && typeof value === 'object' && !Array.isArray(value);

// A value holding only the object properties its domain declares, at any depth, through array items and nested
// objects. A value off its domain's shape is left as it is.
function conformToDomain(domain, value) {
  if (domain === undefined || value === null) return value;
  switch (domain.type) {
    case 'array':
      return Array.isArray(value) ? value.map((item) => conformToDomain(domain.items, item)) : value;
    case 'object':
      return isPlainObject(value) ? Object.fromEntries(Object.entries(value).filter(([key]) => Object.hasOwn(domain.properties, key))
        .map(([key, inner]) => [key, conformToDomain(domain.properties[key], inner)])) : value;
    default:
      return value;
  }
}

// A delta, or any record-shaped `{t, f?, x?}`, keeping only the fields and texts its type declares.
export function conformDelta(delta, registry) {
  const type = registry.type(delta.t);
  if (type === undefined) return delta;
  const conformed = { ...delta };
  for (const registers of ['f', 'x']) {
    if (delta[registers] === undefined) continue;
    const declared = Object.entries(delta[registers]).filter(([name]) => type.field(name) !== undefined);
    if (declared.length) conformed[registers] = Object.fromEntries(declared);
    else delete conformed[registers];
  }
  return conformed;
}

// An intent as a push carries it: each delta conformed, and gone once it holds neither a life nor a field or text;
// a guard gone with its undeclared field; a product command keeping the arguments it declares (an inverse command
// its engine-built evidence too), each holding only the object properties its domain declares.
export function conform(intent, registry) {
  const conformed = { ...intent };
  const d = (intent.d ?? []).map((delta) => conformDelta(delta, registry))
    .filter((delta) => delta.life !== undefined || delta.f !== undefined || delta.x !== undefined);
  const guard = (intent.guard ?? []).filter(({ t, field }) => registry.type(t) === undefined || registry.type(t).field(field) !== undefined);
  for (const [key, list] of [['d', d], ['guard', guard]]) {
    if (list.length) conformed[key] = list;
    else delete conformed[key];
  }
  const command = intent.cmd && registry.command(intent.cmd.name);
  const args = intent.cmd?.args;
  if (command && command.engine === undefined && isPlainObject(args)) {
    const kept = Object.keys(args).filter((name) => Object.hasOwn(command.args, name) || (command.inverse && name === 'evidence'));
    conformed.cmd = { ...intent.cmd, args: Object.fromEntries(kept.map((name) => [name, conformToDomain(command.args[name]?.domain, args[name])])) };
  }
  return conformed;
}
