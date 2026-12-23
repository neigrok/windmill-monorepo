// `node fuzz.mjs <first seed> <histories> <steps>`: a history a seed, each write of it as the JS reference admits it.
// Its writes compete over a few ids and a few instants, so they retry, collide, revive the dead and outlive a parent.

import { readFileSync } from 'node:fs';

const contract = new URL('../../../../../../packages/api-contract/', import.meta.url);
const { CONSTANTS } = await import(new URL('sync/reference/core/constants.js', contract));
const { sameJson } = await import(new URL('sync/reference/core/jcs.js', contract));
const { isAlive } = await import(new URL('sync/reference/core/rows.js', contract));
const { admit } = await import(new URL('sync/reference/server/admit.js', contract));
const { ServerState } = await import(new URL('sync/reference/server/state.js', contract));
const { Rng } = await import(new URL('sync/reference/vectors/fixtures.js', contract));
const { gymRailsProduct, gymRailsRegistry } = await import(new URL('sync/reference/vectors/gym.js', contract));

const corpus = JSON.parse(readFileSync(new URL('gym/sync/corpus/admit.json', contract), 'utf8')).map(({ input }) => input);
const KEY = 'acct:A/gym';
const HOUR = 3_600_000;
const PHONE = { kind: 'replica', account: 'A', replica: 'rp_0000000000000000000000000000000a' };
const SERVER = { kind: 'server', account: 'A' };

const IDS = {
  session: ['session0001', 'session0002', 'session0003', 'session0004', 'session0005', 'session0006'],
  set: ['set00000001', 'set00000002', 'set00000003', 'set00000004', 'set00000005', 'set00000006', 'set00000007', 'set00000008'],
  routine: ['routine0001', 'routine0002', 'routine0003'],
  proposal: ['proposal001', 'proposal002', 'proposal003', 'proposal004'],
  workoutProposal: ['wproposal01', 'wproposal02', 'wproposal03', 'wproposal04'],
  thread: ['thread000001', 'thread000002'],
  message: ['lifter000001', 'lifter000002', 'turn00000001', 'turn00000002'],
  note: ['note0000001', 'note0000002', 'note0000003'],
};
const MOVEMENTS = ['back-squat', 'bench-press', 'dip', 'goblet-squat', 'dumbbell-bench-press', 'sledpush01', 'chinup0001', 'nowhere001'];
const NAMES = ['Legs', 'Upper', 'Squat', 'Back Squat', 'Prowler', 'Déjà vu', ' '];
const LOADS = [0, 20, 82.5, 80, 60.25, 100, 42.5, 0.07, 2000];
const ODD_LOADS = [-10, -2000, 2000.01, -2000.01];

// The value a register of a row holds.
const held = (row, field) => row?.f?.[field]?.[0];

// One history: its state, its time, the instants its writes have named and the intents it may send again.
class History {
  constructor(seed) {
    this.rng = new Rng(seed);
    this.state = new ServerState(this.rng.pick(corpus).state);
    this.now = 1_760_036_000_000;
    this.instants = [this.now - 5 * HOUR, this.now - HOUR, this.now - 60_000];
    this.sent = [];
    this.made = 0;
    this.numbers = new Map();
  }

  // Alive rows of a type, as they stand.
  rows(type) {
    return this.state.rowsOf(KEY).filter((row) => row.t === type && isAlive(row));
  }

  // One that stands, mostly; else any id of the pool, spent or never made.
  id(type) {
    const rows = this.rows(type);
    return rows.length && this.rng.chance(0.75) ? this.rng.pick(rows).id : this.rng.pick(IDS[type]);
  }

  // An id to make a record under: a new one, or one of the pool, which another may hold or have spent.
  fresh(type) {
    if (this.rng.chance(0.4)) return this.rng.pick(IDS[type]);
    this.made += 1;
    return `${IDS[type][0].slice(0, 5)}${String(this.made).padStart(6, 'x')}`;
  }

  // The workout a plan is written for: the open one, mostly.
  planned() {
    const open = this.rows('session').filter((row) => held(row, 'finishedAt') === undefined && held(row, 'plan'));
    return open.length && this.rng.chance(0.8) ? this.rng.pick(open).id : this.id('session');
  }

  // An instant written before, or one about now or about the end of a stale workout's four hours.
  instant() {
    if (this.rng.chance(0.4)) return this.rng.pick(this.instants);
    const at = this.now - this.rng.pick([0, 1, 60_000, HOUR, 4 * HOUR - 1, 4 * HOUR, 4 * HOUR + 1, 6 * HOUR]);
    this.instants.push(at);
    if (this.instants.length > 12) this.instants.shift();
    return at;
  }

  // A load any movement carries, or one that is below the floor of some or past the bound of all.
  load() {
    return this.rng.pick(this.rng.chance(0.93) ? LOADS : ODD_LOADS);
  }

  span() {
    const ends = [this.instant(), this.instant()];
    return this.rng.chance(0.9) ? ends.sort((a, b) => a - b) : ends;
  }

  within(startedAt, finishedAt) {
    return this.rng.chance(0.95) ? startedAt + this.rng.int(Math.max(finishedAt - startedAt, 0) + 1) : this.instant();
  }

  // A delta, stamped by its phone, or by the server that takes it: a phone's clock may run behind, and a create may lack a
  // register.
  written(origin, delta) {
    const stamp = origin.kind === 'server' ? null : `${this.now - this.rng.pick([0, 0, 0, 1, 90_000])}:0:r_aaaaaaaaaaaa`;
    const { t, id, life, isNew } = delta;
    const f = isNew && this.rng.chance(0.04) ? this.lacking(delta.f) : delta.f;
    const row = this.state.row(KEY, t, id);
    const out = { t, id };
    if (isNew) out.born = stamp;
    else if (row?.born !== undefined) out.born = row.born;
    if (life) out.life = [life, stamp];
    if (f) out.f = Object.fromEntries(Object.entries(f).map(([name, value]) => [name, [value, stamp]]));
    return out;
  }

  // Registers less one of them.
  lacking(f) {
    const { [this.rng.pick(Object.keys(f))]: _, ...rest } = f;
    return rest;
  }

  targets() {
    const count = 1 + this.rng.int(3);
    return Array.from({ length: count }, () => {
      const entry = { exerciseId: this.rng.pick(MOVEMENTS.slice(0, this.rng.chance(0.95) ? 7 : 8)) };
      if (this.rng.chance(0.7)) entry.sets = Array.from({ length: this.rng.chance(0.95) ? 1 + this.rng.int(2) : 0 }, () => ({ reps: 1 + this.rng.int(12), ...(this.rng.chance(0.7) ? { weightKg: this.load() } : {}) }));
      if (this.rng.chance(0.3)) entry.restSeconds = 60 + 30 * this.rng.int(4);
      return entry;
    });
  }

  // The diff of a proposal against the lines it changes, as an agent sends it, or at times against no line at all.
  changes(base, proposed) {
    const matched = new Set();
    const side = ({ exerciseId, ...targets }) => targets;
    const changes = proposed.map((entry) => {
      const at = base.findIndex((line, i) => !matched.has(i) && line.exerciseId === entry.exerciseId);
      if (at === -1) return { kind: 'added', exerciseId: entry.exerciseId, after: side(entry) };
      matched.add(at);
      const [before, after] = [side(base[at]), side(entry)];
      return { kind: sameJson(before, after) ? 'kept' : 'retargeted', exerciseId: entry.exerciseId, before, after };
    });
    base.forEach((entry, i) => {
      if (!matched.has(i)) changes.push({ kind: 'removed', exerciseId: entry.exerciseId, before: side(entry) });
    });
    return changes;
  }

  revised(base) {
    const lines = base.filter(() => this.rng.chance(0.8)).map((line) => (this.rng.chance(0.3) ? { ...line, sets: [{ reps: 8, weightKg: this.load() }] } : line));
    if (this.rng.chance(0.4)) lines.push(...this.targets().slice(0, 1));
    return this.rng.chance(0.2) ? lines.reverse() : lines;
  }

  aSet(id) {
    return { id, exerciseId: this.rng.pick(MOVEMENTS.slice(0, this.rng.chance(0.95) ? 7 : 8)), weightKg: this.load(), reps: 1 + this.rng.int(12) };
  }

  // What a phone from before sets lost their RPE still sends with one, now and then.
  rated() {
    return this.rng.chance(0.04) ? { rpe: 8 } : {};
  }

  setDelta(origin) {
    const id = this.id('set');
    const kind = this.rng.int(10);
    if (kind === 0) return this.written(origin, { t: 'set', id, life: 'dead' });
    if (kind <= 2) return this.written(origin, { t: 'set', id, f: this.rng.pick([{ weightKg: this.load() }, { reps: 3 }, { note: 'Slow' }, { completedAt: this.instant() }]) });
    return this.newSet(origin, this.fresh('set'), this.id('session'));
  }

  newSet(origin, id, sessionId) {
    const { id: _, ...f } = this.aSet(id);
    return this.written(origin, { t: 'set', id, isNew: true, life: 'alive', f: { ...f, sessionId, note: this.rng.pick(['', 'Heavy day']), completedAt: this.instant() } });
  }

  routineDelta(origin) {
    const id = this.id('routine');
    const kind = this.rng.int(6);
    if (kind === 0) return this.written(origin, { t: 'routine', id, life: 'dead' });
    if (kind <= 2) return this.written(origin, { t: 'routine', id, f: this.rng.chance(0.5) ? { name: this.rng.pick(NAMES) } : { entries: this.targets() } });
    return this.written(origin, { t: 'routine', id: this.fresh('routine'), isNew: true, life: 'alive', f: { name: this.rng.pick(NAMES), position: this.rng.int(4), entries: this.targets() } });
  }

  movementDelta(origin) {
    const id = this.rng.pick(MOVEMENTS);
    if (this.rng.chance(0.4)) return this.written(origin, { t: 'exerciseName', id, f: this.rng.pick([{ name: this.rng.pick(NAMES) }, { equipment: 'machine' }, { loadCount: 1 + this.rng.int(2) }]) });
    if (this.rng.chance(0.5)) return this.written(origin, { t: 'exercise', id, f: { name: this.rng.pick(NAMES) } });
    return this.written(origin, { t: 'exercise', id, isNew: true, life: 'alive', f: { name: this.rng.pick(NAMES), pattern: 'pull', equipment: this.rng.pick(['bodyweight', 'dumbbell']), stepKg: 2.5 } });
  }

  // A proposal over a routine or a workout's plan, under the guards a phone sends: at times, over what stood before.
  proposed(origin, isWorkout = this.rng.chance(0.5)) {
    const [t, target, targetType] = isWorkout ? ['workoutProposal', 'sessionId', 'session'] : ['proposal', 'routineId', 'routine'];
    const targetId = isWorkout ? this.planned() : this.id(targetType);
    const row = this.state.row(KEY, targetType, targetId);
    const base = (isWorkout ? held(row, 'plan')?.entries : held(row, 'entries')) ?? [];
    const isRemoval = !isWorkout && this.rng.chance(0.2);
    const door = origin.kind === 'server' ? this.rng.pick([{ door: 'mcp', connection: 'conn-1', agent: 'Claude' }, { door: 'ask' }]) : { door: 'ask' };
    const f = {
      [target]: targetId, summary: 'Lighter', ...door,
      changes: this.changes(this.rng.chance(0.95) ? base : [], isRemoval ? [] : this.revised(base)),
      ...(isWorkout ? {} : { intent: isRemoval ? 'remove' : 'revise', proposedName: this.rng.chance(0.7) ? held(row, 'name') ?? 'Legs' : this.rng.pick(NAMES) }),
      ...(origin.kind === 'server' && this.rng.chance(0.5) ? { threadId: this.rng.pick([...IDS.thread, 'thread000404', null]) } : {}),
    };
    const guard = (isWorkout ? ['plan'] : ['entries', 'name']).map((field) => ({ t: targetType, id: targetId, field, stamp: row?.f?.[field]?.[1] ?? null }));
    const d = [this.written(origin, { t, id: this.fresh(t), isNew: true, life: 'alive', f })];
    return origin.kind === 'server' || this.rng.chance(0.05) ? { d } : { d, guard };
  }

  // A plan written whole over the one that stands, under its guard.
  plan(origin) {
    const id = this.planned();
    const row = this.state.row(KEY, 'session', id);
    const plan = held(row, 'plan');
    const d = [this.written(origin, { t: 'session', id, f: { plan: { routine: plan?.routine ?? 'Legs', entries: this.revised(plan?.entries ?? []) } } })];
    return { d, guard: [{ t: 'session', id, field: 'plan', stamp: row?.f?.plan?.[1] ?? null }] };
  }

  conversation(origin) {
    const id = this.id('thread');
    if (this.rng.chance(0.3)) return { d: [this.written(origin, { t: 'thread', id, life: 'dead' })] };
    const message = this.rng.pick(IDS.message);
    const isCoach = message.startsWith('turn');
    const f = { threadId: id, role: isCoach ? 'coach' : 'lifter', text: 'How heavy today?', at: this.instant(), ...(isCoach ? { replica: PHONE.replica, state: this.rng.pick(['running', 'completed']) } : {}) };
    const said = this.written(origin, { t: 'message', id: message, isNew: true, life: 'alive', f });
    if (this.rng.chance(0.3)) return { d: [said] };
    return { d: [this.written(origin, { t: 'thread', id, isNew: true, life: 'alive', f: { title: 'How heavy today?' } }), said] };
  }

  aside(origin) {
    switch (this.rng.int(3)) {
      case 0: return this.written(origin, { t: 'prefs', id: 'prefs', f: { units: this.rng.pick(['kg', 'lb']) } });
      case 1: return this.written(origin, { t: 'weighin', id: this.rng.pick(['2025-10-09', '2025-10-10', '2025-10-12']), life: 'alive', f: { kg: 82.4, recordedAt: this.instant() } });
      default: return this.written(origin, { t: 'note', id: this.fresh('note'), isNew: true, life: 'alive', f: { title: this.rng.pick(NAMES), body: 'Keep it slow', ord: 'a0' } });
    }
  }

  command(origin) {
    const cmd = (name, args) => ({ cmd: { name: `gym.${name}`, args } });
    switch (this.rng.int(10)) {
      case 0: case 1: {
        const routine = this.rng.chance(0.6) ? { routineId: this.id('routine') } : {};
        return cmd('start', { id: this.fresh('session'), startedAt: this.instant(), ...routine, ...(this.rng.chance(0.97) ? { joinOpenSession: this.rng.chance(0.8) } : {}) });
      }
      case 2: return cmd('finish', { sessionId: this.id('session'), finishedAt: this.instant() });
      case 3: case 4: {
        const [startedAt, finishedAt] = this.span();
        const ids = Array.from({ length: this.rng.int(4) }, () => this.fresh('set'));
        const sets = ids.map((id) => ({ ...this.aSet(id), completedAt: this.within(startedAt, finishedAt), ...(this.rng.chance(0.3) ? { note: 'Slow' } : {}), ...this.rated() }));
        const routine = this.rng.chance(0.4) ? { routineId: this.id('routine') } : {};
        return cmd('importSession', { id: this.fresh('session'), startedAt, finishedAt, sets, ...routine });
      }
      case 5: case 6: {
        const sessionId = this.id('session');
        const [startedAt, finishedAt] = this.span();
        const standing = this.rows('set').filter((set) => held(set, 'sessionId') === sessionId);
        const sets = standing.filter(() => this.rng.chance(0.7)).map((set) => ({ ...this.aSet(set.id), exerciseId: held(set, 'exerciseId') }));
        if (this.rng.chance(0.5)) sets.push(this.aSet(this.fresh('set')));
        const numbered = sets.map((set, at) => ({ ...set, setNumber: this.rng.chance(0.95) ? at + 1 : 1, completedAt: this.within(startedAt, finishedAt), ...this.rated() }));
        const keep = this.rng.chance(0.3) ? { preserveOtherSets: this.rng.chance(0.8) } : {};
        return cmd('correctSession', { sessionId, requestId: this.rng.pick(['fix-000001', 'fix-000002', 'fix-000003', 'fix-000004']), startedAt, finishedAt, routineName: this.rng.pick([null, 'Legs', '']), sets: numbered, ...keep });
      }
      case 7: return cmd(this.rng.pick(['applyProposal', 'applyProposal', 'dismissProposal']), { proposalId: this.id('proposal') });
      case 8:
        if (!this.rows('workoutProposal').length) return this.proposed(origin, true);
        return cmd(this.rng.pick(['applyWorkoutProposal', 'applyWorkoutProposal', 'dismissWorkoutProposal']), { proposalId: this.id('workoutProposal') });
      default: return cmd('closeStale', {});
    }
  }

  // A delta in a command's own intent: over what the command reads or makes, or making the very record it makes.
  beside(origin, { args }) {
    const sessionId = args.id ?? args.sessionId ?? this.planned();
    switch (this.rng.int(6)) {
      case 0: return this.written(origin, { t: 'session', id: sessionId, isNew: true, life: 'alive', f: {} });
      case 1: return this.written(origin, { t: 'session', id: sessionId, life: 'dead' });
      case 2: return this.newSet(origin, args.sets?.[0]?.id ?? this.fresh('set'), sessionId);
      case 3: return this.newSet(origin, this.fresh('set'), sessionId);
      case 4: return this.setDelta(origin);
      default: return this.routineDelta(origin);
    }
  }

  // What is sent next: something new, a corpus write, or one sent before, whole or a little changed.
  next() {
    const origin = this.rng.chance(0.5) ? PHONE : SERVER;
    const kind = this.rng.int(25);
    if (kind < 3 && this.sent.length) return structuredClone(this.rng.pick(this.sent));
    if (kind < 5) {
      const { origin: from, intent } = structuredClone(this.rng.pick(corpus));
      // A replica is one account's for good, whoever a case lets send from it.
      if (from.replica) from.replica = `${from.replica.slice(0, -1)}${from.account.toLowerCase()}`;
      return { origin: from, intent };
    }

    const of = (written) => ({ origin, intent: { scope: 'self/gym', ...written } });
    if (kind < 12) {
      const written = this.command(origin);
      const from = written.cmd?.name === 'gym.closeStale' ? SERVER : origin;
      const beside = written.cmd && this.rng.chance(0.25) ? { d: [this.beside(from, written.cmd)] } : {};
      return { origin: from, intent: { scope: 'self/gym', ...written, ...beside } };
    }
    if (kind < 16) return of({ d: [this.setDelta(origin)] });
    if (kind < 17) {
      const id = this.id('session');
      return of({ d: [this.written(origin, { t: 'session', id, life: 'dead' })] });
    }
    if (kind < 19) return of({ d: [this.routineDelta(origin)] });
    if (kind < 20) return of({ d: [this.movementDelta(origin)] });
    if (kind < 21) return of(this.plan(origin));
    if (kind < 23) return of(this.proposed(origin));
    if (kind < 24) return of(this.conversation(origin));
    const several = [this.aside(origin), this.setDelta(origin), this.routineDelta(origin)].filter(() => this.rng.chance(0.6));
    return of({ d: several.length ? several : [this.aside(origin)] });
  }

  // The next number of a replica, which numbers its intents without a gap.
  numbered(origin) {
    if (origin.kind === 'server') return origin;
    const n = (this.numbers.get(origin.replica) ?? 0) + 1;
    this.numbers.set(origin.replica, n);
    return { ...origin, n };
  }

  step() {
    this.now += this.rng.chance(0.06) ? 3 * HOUR + this.rng.int(2 * HOUR) : 1 + this.rng.int(120_000);
    const { origin, intent } = this.next();
    if (this.sent.length < 40) this.sent.push({ origin, intent });
    const from = this.numbered(origin);
    const admitted = admit({ state: this.state, registry: gymRailsRegistry, product: gymRailsProduct, origin: from, intent, serverNow: this.now, limits: CONSTANTS });
    this.state = admitted.state;
    return { origin: from, intent, serverNow: this.now, result: admitted.result };
  }
}

const [first, histories, steps] = process.argv.slice(2).map(Number);
const drawn = [];
for (let seed = first; seed < first + histories; seed += 1) {
  const history = new History(seed);
  const state = history.state.toJSON();
  const sent = Array.from({ length: steps }, () => history.step());
  drawn.push({ name: `seed ${seed}`, input: { state, sent }, expect: { state: history.state.toJSON() } });
}
process.stdout.write(JSON.stringify(drawn));
