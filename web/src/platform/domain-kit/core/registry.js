// @ts-check
// A product's registry as the kit reads it (engine §2.4): what its document declares of a type, a field and a command.
// It checks nothing: an engine opened on a malformed document refuses it, and CI checks every document a build ships.

/** @typedef {{ kind: string, writer: string, ref?: string, parent?: boolean, [declared: string]: unknown }} Field */
/** @typedef {{ seedMax: number, ordinalMax: number }} Seeding */
/**
 * @typedef {{ type: string, scope: string, identity: string, fields?: Record<string, Field>, life?: boolean, revivable?: boolean,
 *   wholePut?: boolean, governs?: string, cap?: number, singletonId?: string, idPattern?: string, seeded?: Seeding, visibleWhen?: string[] }} TypeDocument
 */
/**
 * @typedef {{ name: string, scope: string, args: Record<string, { type: string }>, predicts?: string[], scopedEffects?: boolean,
 *   engine?: string }} CommandDocument
 */
/** @typedef {{ device?: Record<string, { value?: unknown }> }} ProductDocument the device rows the product keeps */
/** @typedef {{ version: number, products: Record<string, ProductDocument>, types: TypeDocument[], commands: CommandDocument[] }} RegistryDocument */

const LATTICE_KINDS = new Set(['lww', 'ranked', 'fww', 'const', 'time']);

// One registry type as the kit reads it (ER-16).
export class TypeDef {
  /** @param {TypeDocument} declared */
  constructor(declared) {
    this.type = declared.type;
    this.scope = declared.scope;
    this.identity = declared.identity;
    this.fields = declared.fields ?? {};
    this.life = declared.life === true;
    this.revivable = declared.revivable === true;
    this.wholePut = declared.wholePut === true;
    this.governs = declared.governs;
    this.cap = declared.cap;
    this.singletonId = declared.singletonId;
    this.idPattern = declared.idPattern;
    this.seeded = declared.seeded;
    this.visibleWhen = declared.visibleWhen;
    Object.freeze(this);
  }

  get hasBorn() {
    return this.identity === 'minted' || this.identity === 'derived';
  }

  // Whether a creation of its record can be taken back by a delete: a type with life that governs no tree and is not
  // saved whole.
  get canUndoCreation() {
    return this.life && this.governs === undefined && !this.wholePut;
  }

  /** @param {string} name */
  field(name) {
    return Object.hasOwn(this.fields, name) ? this.fields[name] : undefined;
  }

  // Whether the field is a lattice register, `[value, stamp]`: neither a text nor a serial.
  /** @param {string} name */
  isLattice(name) {
    return LATTICE_KINDS.has(this.field(name)?.kind ?? '');
  }

  /** @param {(field: Field) => boolean} predicate */
  fieldNames(predicate) {
    return Object.entries(this.fields).filter(([, field]) => predicate(field)).map(([name]) => name);
  }

  // The fields a whole put writes (engine §7.1 step 4): every lattice field a client writes.
  get clientLatticeFieldNames() {
    return this.fieldNames((field) => LATTICE_KINDS.has(field.kind) && field.writer === 'client');
  }

  get textFieldNames() {
    return this.fieldNames((field) => field.kind === 'text');
  }
}

export class Registry {
  /** @param {RegistryDocument} declared */
  constructor(declared) {
    this.document = declared;
    this.version = declared.version;
    this.types = new Map(declared.types.map((type) => [type.type, new TypeDef(type)]));
    this.commands = new Map(declared.commands.map((command) => [command.name, command]));
    Object.freeze(this);
  }

  /** @param {string} name */
  type(name) {
    return this.types.get(name);
  }

  /** @param {string} name */
  command(name) {
    return this.commands.get(name);
  }

  // The kind of scope a key names (engine D-4), or null for a text that names none: `self/<product>`,
  // `self/overlay/<T>`, `tree/<T>` and `device/<product>`, where `<T>` is not empty and holds neither `/` nor U+0000.
  /** @param {string} scope */
  scopeKindOf(scope) {
    const [root, name, tree, ...rest] = scope.split('/');
    if (rest.length > 0) return null;
    const isTree = (/** @type {string | undefined} */ id) => id !== undefined && id !== '' && !id.includes('\u0000');
    if (root === 'self' && name === 'overlay' && isTree(tree)) return 'overlay';
    if (tree !== undefined || name === undefined) return null;

    if (root === 'tree') return isTree(name) ? 'tree' : null;
    if (!Object.hasOwn(this.document.products, name)) return null;
    if (root === 'self') return `product:${name}`;
    return root === 'device' ? 'device' : null;
  }
}
