// Talk's standing in this browser (journal-talk.md D-7): the account the last check of §4 was read for, and whether that read found
// Windmill One with Talk funded and the allowance not used, so that account's next press opens quick. One account's at a time, and
// nothing else: no plan, no allowance, no date. It is the one part of Talk that keeps anything in the browser's storage, and the
// journal forgets it with the account, at every sign-out, account change and account closure (routes.js `forgetDevice`).

export class TalkStanding {
  static key = 'journalTalkStanding';

  constructor({ storage = () => globalThis.localStorage } = {}) {
    this.storage = storage;
  }

  // Whether `account`'s next press opens quick by what this browser last read for it; another account's standing says nothing.
  opensQuick(account) {
    try {
      const kept = JSON.parse(this.storage()?.getItem(TalkStanding.key) ?? 'null');
      return kept?.account === account && kept.quick === true;
    } catch { return false; }
  }

  keep(account, quick) {
    try { this.storage()?.setItem(TalkStanding.key, JSON.stringify({ account, quick })); }
    catch { /* A browser that keeps nothing opens every press slow. */ }
  }

  forget() {
    try { this.storage()?.removeItem(TalkStanding.key); }
    catch { /* Nothing kept is nothing to forget. */ }
  }
}
