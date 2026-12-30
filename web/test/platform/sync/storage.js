// What a test holds back, the `next` of them, all where it names no number: `waiting` of them stand in it until `release`,
// which lets them go and holds no more.
export class Hold {
  #released = new Promise((resolve) => { this.release = () => { this.next = 0; resolve(); }; });

  constructor(next = Infinity) {
    this.next = next;
    this.waiting = 0;
  }

  async wait() {
    if (this.next === 0) return;
    this.next -= 1;
    this.waiting += 1;
    await this.#released;
    this.waiting -= 1;
  }
}

// One tab's IndexedDB: the browser's own databases, each `kind` of whose work a test may watch, refuse or hold back. `open`
// is a store being opened, `readonly` and `readwrite` a transaction as it begins, and `commit` one that has placed all it
// writes and stands open still. `connections` are the stores the tab holds open. It imports nothing, so a page can load it too.
export class FakeStorage {
  #indexedDB;
  #steps = new Map();
  #holds = new Map();

  constructor(indexedDB) {
    this.#indexedDB = indexedDB;
    this.transactions = [];
    this.connections = new Set();
    this.busy = 0;
  }

  databases() { return this.#indexedDB.databases(); }
  deleteDatabase(name) { return this.#indexedDB.deleteDatabase(name); }

  // `step` runs at each `kind`, which fails with what it throws, and is given the database's name; at a `commit`, the transaction.
  on(kind, step) {
    if (step === null) this.#steps.delete(kind);
    else this.#steps.set(kind, step);
  }

  // The word that `kind` is done reaches the tab only once the hold is released.
  hold(kind, next) {
    const hold = new Hold(next);
    this.#holds.set(kind, hold);
    return hold;
  }

  open(name, version) {
    this.#steps.get('open')?.(name);
    const request = this.#indexedDB.open(name, version);
    request.addEventListener('success', () => this.#watch(request.result));
    this.#deliver(request, 'open', { success: 'onsuccess', error: 'onerror', blocked: 'onblocked' });
    return request;
  }

  #watch(database) {
    const begin = database.transaction.bind(database), close = database.close.bind(database);
    this.connections.add(database);
    database.close = () => {
      this.connections.delete(database);
      close();
    };
    database.transaction = (stores, mode = 'readonly', options = undefined) => {
      this.#steps.get(mode)?.(database.name);
      const transaction = begin(stores, mode, options);
      this.transactions.push(mode);
      this.#deliver(transaction, mode, { complete: 'oncomplete', abort: 'onabort' });
      if (mode === 'readwrite') this.#watchWrites(transaction);
      return transaction;
    };
  }

  // The `commit` step comes last of all. From the transaction's first write on, this storage asks a question of its own behind
  // what the tab asked, and asks again until nothing of the tab's was answered meanwhile: nothing more is placed then.
  #watchWrites(transaction) {
    const step = this.#steps.get('commit');
    if (!step) return;

    const objectStore = transaction.objectStore.bind(transaction);
    let writes = false, answered = 0;
    for (const answer of ['success', 'error']) transaction.addEventListener(answer, () => { answered += 1; }, true);
    const askLast = (store) => {
      const before = answered;
      store.count().onsuccess = () => {
        if (answered > before + 1) { askLast(store); return; }
        try { step(transaction); } catch (error) {
          Object.defineProperty(transaction, 'error', { value: error });
          transaction.abort();
        }
      };
    };
    transaction.objectStore = (name) => {
      const store = objectStore(name);
      for (const write of ['put', 'add', 'delete', 'clear']) {
        const place = store[write].bind(store);
        store[write] = (...asked) => {
          const request = place(...asked);
          if (!writes) askLast(store);
          writes = true;
          return request;
        };
      }
      return store;
    };
  }

  // The tab hears of `target`'s end through this storage: at once, or when the hold on its kind lets it go.
  #deliver(target, kind, ends) {
    let working = true;
    this.busy += 1;
    for (const [end, handler] of Object.entries(ends)) {
      let heard = null;
      Object.defineProperty(target, handler, { configurable: true, get: () => null, set: (listener) => { heard = listener; } });
      target.addEventListener(end, async (event) => {
        if (working) this.busy -= 1;
        working = false;
        const hold = ['success', 'complete'].includes(end) ? this.#holds.get(kind) : undefined;
        if (hold?.next > 0) await hold.wait();
        heard?.call(target, event);
      });
    }
  }
}
