// `node fuzz.mjs <first seed> <histories> <steps>`: a history a seed, each write of it as the JS reference admits it.
// Three devices type on one page, mostly, over the page as each last saw it: so edits cross, meet a delete, and name a
// version that the budget or a blank page has dropped.

const contract = new URL('../../../../../../packages/api-contract/sync/reference/', import.meta.url);
const { CONSTANTS } = await import(new URL('core/constants.js', contract));
const { admit } = await import(new URL('server/admit.js', contract));
const { ServerState } = await import(new URL('server/state.js', contract));
const { Rng } = await import(new URL('vectors/fixtures.js', contract));
const { journalProduct, journalRegistry, journalState } = await import(new URL('vectors/journal.js', contract));

const DAYS = ['2026-10-01', '2026-10-01', '2026-10-01', '2026-10-01', '2026-10-02', '2026-02-29'];
const WORDS = ['tea', 'walked', 'read', 'slept', 'чай', 'ঘুম', '🌙', 'home', 'late', 'e\u0301'];
const BLANKS = ['', '', '', ' \n', '\ufeff'];
const DAY_MS = 86_400_000;

// One device: what it saw of each day's page, as the text and the version it types over.
class Phone {
  constructor(name) {
    this.origin = { kind: 'replica', account: 'A', replica: `rp_${name.repeat(32)}` };
    this.actor = `r_${name.repeat(12)}`;
    this.n = 0;
    this.pages = new Map();
  }

  page(day) {
    return this.pages.get(day) ?? { text: '', base: { text: '' } };
  }
}

class History {
  constructor(seed) {
    this.rng = new Rng(seed);
    this.state = new ServerState(journalState());
    this.now = 1_790_000_000_000;
    this.phones = ['a', 'b', 'c'].map((name) => new Phone(name));
  }

  typed(text) {
    const words = text.split(/(?<=\s)/u);
    const at = this.rng.int(words.length + 1);
    const over = this.rng.chance(0.4) ? this.rng.int(4) : 0;
    const put = this.rng.chance(0.8) ? Array.from({ length: 1 + this.rng.int(3) }, () => this.rng.pick(WORDS) + this.rng.pick([' ', ' ', '\n', '. '])) : [];
    return [...words.slice(0, at), ...put, ...words.slice(at + over)].join('');
  }

  // Mostly the device's own clock, a little off; at times one that is hours behind or too far ahead.
  registers(phone, values) {
    const off = this.rng.pick([0, 0, 0, -400, 700, -2 * 3_600_000, 3_600_000]);
    const stamp = `${this.now + off}:${this.rng.int(3)}:${phone.actor}`;
    return Object.fromEntries(Object.entries(values).map(([name, value]) => [name, [value, stamp]]));
  }

  ratings() {
    const rating = () => this.rng.pick([null, 0, 4, 7, 10, 10, 11]);
    return this.rng.pick([{ mood: rating() }, { energy: rating() }, { mood: rating(), energy: rating() }, { source: this.rng.pick(['typed', 'spoken']) }]);
  }

  base(page) {
    if (this.rng.chance(0.85)) return page.base;
    return this.rng.pick([{ text: page.text }, { text: 'tea ' }, { rev: 1 + this.rng.int(this.state.scope('acct:A/journal').seq + 1) }]);
  }

  pageDelta(phone, day) {
    const page = phone.page(day);
    const roll = this.rng.int(20);
    if (roll < 4) return { t: 'page', id: day, f: this.registers(phone, this.ratings()) };
    if (roll < 6) {
      const blank = { body: { text: this.rng.pick(BLANKS), base: this.base(page) } };
      return { t: 'page', id: day, f: this.registers(phone, { mood: null, energy: null, source: 'typed' }), x: blank };
    }

    const rated = roll < 9 ? { f: this.registers(phone, this.ratings()) } : {};
    return { t: 'page', id: day, ...rated, x: { body: { text: this.typed(page.text), base: this.base(page) } } };
  }

  deltas(phone) {
    const pages = [...new Set([this.rng.pick(DAYS), ...(this.rng.chance(0.1) ? [this.rng.pick(DAYS)] : [])])];
    const written = pages.map((day) => this.pageDelta(phone, day));
    if (!this.rng.chance(0.08)) return written;
    const invitation = { [this.rng.pick(['placeholder', 'privacyLine', 'firstPage', 'scales'])]: this.rng.pick(['pending', 'retired']) };
    return [...written, { t: 'journalState', id: 'journalState', f: this.registers(phone, invitation) }];
  }

  // The page as the server has it, or as this device typed it where the answer has not reached it.
  see(phone, day, typed) {
    const head = this.state.row('acct:A/journal', 'page', day)?.x?.body;
    if (typed !== undefined && this.rng.chance(0.4)) phone.pages.set(day, { text: typed, base: { text: typed } });
    else if (head) phone.pages.set(day, { text: head.text, base: { rev: head.rev } });
  }

  step() {
    this.now += this.rng.chance(0.03) ? this.rng.int(40) * DAY_MS : 1 + this.rng.int(120_000);
    const phone = this.rng.pick(this.phones);
    if (this.rng.chance(0.2)) this.see(phone, this.rng.pick(DAYS));

    const intent = { scope: 'self/journal', d: this.deltas(phone) };
    const origin = { ...phone.origin, n: (phone.n += 1) };
    const admitted = admit({ state: this.state, registry: journalRegistry, product: journalProduct, origin, intent, serverNow: this.now, limits: CONSTANTS });
    this.state = admitted.state;
    if (admitted.result.s === 'ok') for (const { t, id, x } of intent.d) if (t === 'page') this.see(phone, id, x?.body.text);
    return { origin, intent, serverNow: this.now, result: admitted.result };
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
