// Whether Coach, Talk and Echoes may use an AI service, and the rules the shared vectors pin (packages/api-contract/ai-services).

export const FEATURES = Object.freeze(['coach', 'talk', 'echoes']);

const VALUES = new Set(['unasked', 'on', 'off']);

const inFeatureOrder = (features) => Object.freeze(FEATURES.filter((feature) => features.includes(feature)));

// One feature's answer: `unasked` until a person answers, then `on` or `off` from `answeredAt`, epoch milliseconds.
export class Answer {
  constructor(value, answeredAt) {
    if (!VALUES.has(value)) throw new RangeError(`no answer is ${value}`);
    if (value === 'unasked' && answeredAt !== null) throw new RangeError(`an unasked answer is given at no time, not ${answeredAt}`);
    if (value !== 'unasked' && (!Number.isSafeInteger(answeredAt) || answeredAt < 0)) {
      throw new RangeError(`an answer ${value} is given at ${answeredAt}`);
    }

    this.value = value;
    this.answeredAt = answeredAt;
    Object.freeze(this);
  }

  static unasked() { return new Answer('unasked', null); }

  get isOn() { return this.value === 'on'; }

  get isUnasked() { return this.value === 'unasked'; }

  equals(other) { return this.value === other.value && this.answeredAt === other.answeredAt; }

  // Last writer wins: an answer is newer than another given before it, and than none at all.
  newerThan(other) { return !this.isUnasked && (other.isUnasked || this.answeredAt > other.answeredAt); }
}

const ASK_CHOICES = Object.freeze({ turn_on: 'on', not_now: null, dismissed: null });
const BLOCKING_CHOICES = Object.freeze({ turn_on: 'on', leave_off: 'off' });
const CHOICES_BY_KIND = Object.freeze({ ask: ASK_CHOICES, blocking: BLOCKING_CHOICES });

// An ask a use raises: the one feature it names, and whether it can be put off (`ask`) or waits for an answer (`blocking`).
export class Ask {
  constructor(feature, kind) {
    if (!FEATURES.includes(feature)) throw new RangeError(`no feature is ${feature}`);
    if (!Object.hasOwn(CHOICES_BY_KIND, kind)) throw new RangeError(`no ask is ${kind}`);

    this.feature = feature;
    this.kind = kind;
    Object.freeze(this);
  }

  offers(choice) { return Object.hasOwn(CHOICES_BY_KIND[this.kind], choice); }

  // The answer a choice gives the feature: `on`, `off`, or null where the choice records nothing.
  answerFor(choice) {
    if (!this.offers(choice)) throw new RangeError(`an ${this.kind} for ${this.feature} offers no ${choice}`);
    return CHOICES_BY_KIND[this.kind][choice];
  }
}

// The three answers together, as the account's door and the device's copy hold them.
export class AiServiceAnswers {
  constructor(byFeature) {
    for (const feature of FEATURES) {
      if (!(byFeature[feature] instanceof Answer)) throw new RangeError(`the answers hold no answer for ${feature}`);
    }

    this.byFeature = Object.freeze(Object.fromEntries(FEATURES.map((feature) => [feature, byFeature[feature]])));
    Object.freeze(this);
  }

  static unasked() { return new AiServiceAnswers(Object.fromEntries(FEATURES.map((feature) => [feature, Answer.unasked()]))); }

  answer(feature) {
    if (!FEATURES.includes(feature)) throw new RangeError(`no feature is ${feature}`);
    return this.byFeature[feature];
  }

  with(feature, answer) {
    this.answer(feature);
    return new AiServiceAnswers({ ...this.byFeature, [feature]: answer });
  }

  // The ask a use raises, or null where it goes ahead: the journal asks, blocking, only while Echoes is unasked.
  asksAt(use) {
    switch (use) {
      case 'send-to-coach': return this.answer('coach').isOn ? null : new Ask('coach', 'ask');
      case 'press-talk': return this.answer('talk').isOn ? null : new Ask('talk', 'ask');
      case 'open-journal': return this.answer('echoes').isUnasked ? new Ask('echoes', 'blocking') : null;
      default: throw new RangeError(`no use is ${use}`);
    }
  }

  // What Settings draws: a switch per feature, on only where the feature is on.
  switches() {
    return FEATURES.map((feature) => ({ feature, on: this.answer(feature).isOn }));
  }
}

// The device's answers through every sign-in and sign-out, which of them were given signed out, and what waits for an account.
export class DeviceCopy {
  constructor(answers, givenSignedOut, pending) {
    if (givenSignedOut.some((feature) => !FEATURES.includes(feature) || answers.answer(feature).isUnasked)) {
      throw new RangeError('an answer given signed out names an answered feature');
    }
    if (pending !== null && (typeof pending.account !== 'string' || pending.features.length === 0
      || pending.features.some((feature) => !FEATURES.includes(feature) || givenSignedOut.includes(feature)))) {
      throw new RangeError('pending answers name an account and features none of which was given signed out');
    }

    this.answers = answers;
    this.givenSignedOut = inFeatureOrder(givenSignedOut);
    this.pending = pending === null ? null : Object.freeze({ account: pending.account, features: inFeatureOrder(pending.features) });
    Object.freeze(this);
  }

  static empty() { return new DeviceCopy(AiServiceAnswers.unasked(), [], null); }

  // A person's answer at `at`, or a millisecond after the one it replaces; signed in, the write to send and what it drops.
  answered(feature, value, at, account) {
    if (value !== 'on' && value !== 'off') throw new RangeError(`a person answers on or off, never ${value}`);
    const replaced = this.answers.answer(feature);
    const answer = new Answer(value, replaced.isUnasked ? at : Math.max(at, replaced.answeredAt + 1));
    const answers = this.answers.with(feature, answer);
    const others = (this.pending?.features ?? []).filter((each) => each !== feature);

    if (account === null) {
      const pending = others.length === 0 ? null : { account: this.pending.account, features: others };
      const copy = new DeviceCopy(answers, [...this.givenSignedOut, feature], pending);
      return { copy, write: null, dropped: [] };
    }

    const givenSignedOut = this.givenSignedOut.filter((each) => each !== feature);
    if (this.pending !== null && this.pending.account !== account) {
      const copy = new DeviceCopy(answers, givenSignedOut, { account, features: [feature] });
      return { copy, write: { feature, answer }, dropped: this.pending.features };
    }

    const copy = new DeviceCopy(answers, givenSignedOut, { account, features: [...others, feature] });
    return { copy, write: { feature, answer }, dropped: [] };
  }

  // The account's answers, `held`, read while `account` is signed in, or null before a read lands, merged by the vectors' rules.
  merged(account, held) {
    const waiting = this.pending?.account === account ? this.pending.features : [];
    const dropped = this.pending === null || this.pending.account === account ? [] : this.pending.features;
    const kept = this.#resolved(held ?? AiServiceAnswers.unasked(), waiting);

    if (held === null) {
      const pending = waiting.length === 0 ? null : { account, features: waiting };
      return { copy: new DeviceCopy(kept.answers, kept.givenSignedOut, pending), writes: [], dropped };
    }

    const writes = FEATURES.filter((feature) => !kept.answers.answer(feature).equals(held.answer(feature)))
      .map((feature) => ({ feature, answer: kept.answers.answer(feature) }));
    const pending = writes.length === 0 ? null : { account, features: writes.map((write) => write.feature) };
    return { copy: new DeviceCopy(kept.answers, [], pending), writes, dropped };
  }

  // The account's answers a write's reply carries, `reply`, after `written` was sent for `account`; nothing is written.
  adopted(account, written, reply) {
    if (this.pending !== null && this.pending.account !== account) return this;

    const landed = this.answers.answer(written.feature).equals(written.answer);
    const waiting = (this.pending?.features ?? []).filter((feature) => !(landed && feature === written.feature));
    const kept = this.#resolved(reply, waiting);
    const pending = waiting.length === 0 ? null : { account, features: waiting };
    return new DeviceCopy(kept.answers, kept.givenSignedOut, pending);
  }

  // Per feature: a waiting answer newer than the account's stands, one given signed out stands over an unasked account.
  #resolved(held, waiting) {
    const answers = {};
    const givenSignedOut = [];
    for (const feature of FEATURES) {
      const here = this.answers.answer(feature);
      const there = held.answer(feature);

      if (waiting.includes(feature) && here.newerThan(there)) {
        answers[feature] = here;
        continue;
      }
      if (there.isUnasked && this.givenSignedOut.includes(feature)) {
        answers[feature] = here;
        givenSignedOut.push(feature);
        continue;
      }
      answers[feature] = there;
    }
    return { answers: new AiServiceAnswers(answers), givenSignedOut };
  }
}
