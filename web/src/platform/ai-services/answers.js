// Whether Coach, Talk and Echoes may use an AI service: each feature's answer and when it was given, the device's copy of the
// answers with the writes that wait for the account, and the rules that read them. The merge at every read of the account's
// answers, a write's reply adopted, the ask a use raises and the switches Settings draws are the contract's
// (packages/api-contract/ai-services). Pure: no storage, no network, no clock.

export const FEATURES = Object.freeze(['coach', 'talk', 'echoes']);

const VALUES = new Set(['unasked', 'on', 'off']);

// One feature's answer: `unasked` until a person answers, then `on` or `off` from `answeredAt`, epoch milliseconds.
export class Answer {
  constructor(value, answeredAt) {
    if (!VALUES.has(value)) throw new RangeError(`no answer is ${value}`);
    if (value === 'unasked' ? answeredAt !== null : !Number.isSafeInteger(answeredAt) || answeredAt < 0) {
      throw new RangeError(`an answer ${value} is given at ${answeredAt}`);
    }
    this.value = value;
    this.answeredAt = answeredAt;
    Object.freeze(this);
  }

  static unasked() { return new Answer('unasked', null); }

  static fromJSON(json) {
    if (json === null || typeof json !== 'object' || Object.keys(json).sort().join() !== 'answer,answeredAt') {
      throw new RangeError('an answer is {answer, answeredAt}');
    }
    return new Answer(json.answer, json.answeredAt);
  }

  get isOn() { return this.value === 'on'; }

  get isUnasked() { return this.value === 'unasked'; }

  equals(other) { return this.value === other.value && this.answeredAt === other.answeredAt; }

  // Last writer wins: an answer is newer than another given before it, and than none at all.
  newerThan(other) { return !this.isUnasked && (other.isUnasked || this.answeredAt > other.answeredAt); }

  toJSON() { return { answer: this.value, answeredAt: this.answeredAt }; }
}

// An ask a use raises: the one feature it names, and whether it waits for an answer (`blocking`) or can be put off (`ask`).
export class Ask {
  constructor(feature, kind) {
    this.feature = feature;
    this.kind = kind;
    Object.freeze(this);
  }

  // The answer a choice in the ask gives its feature: `on` for Turn on, `off` for Leave off, and none for Not now or the ask
  // dismissed. A choice the ask does not offer is a defect.
  answerFor(choice) {
    switch (`${this.kind}:${choice}`) {
      case 'ask:turn_on': case 'blocking:turn_on': return 'on';
      case 'blocking:leave_off': return 'off';
      case 'ask:not_now': case 'ask:dismissed': return null;
      default: throw new RangeError(`an ${this.kind} for ${this.feature} offers no ${choice}`);
    }
  }

  toJSON() { return { feature: this.feature, kind: this.kind }; }
}

// The three answers together, as the account's door and the device's copy hold them.
export class AiServiceAnswers {
  constructor(byFeature) {
    this.byFeature = Object.freeze({ ...byFeature });
    Object.freeze(this);
  }

  static unasked() { return new AiServiceAnswers(Object.fromEntries(FEATURES.map((feature) => [feature, Answer.unasked()]))); }

  static fromJSON(json) {
    if (json === null || typeof json !== 'object' || Object.keys(json).sort().join() !== [...FEATURES].sort().join()) {
      throw new RangeError(`the answers are {${FEATURES.join(', ')}}`);
    }
    return new AiServiceAnswers(Object.fromEntries(FEATURES.map((feature) => [feature, Answer.fromJSON(json[feature])])));
  }

  of(feature) {
    if (!FEATURES.includes(feature)) throw new RangeError(`no feature is ${feature}`);
    return this.byFeature[feature];
  }

  with(feature, answer) {
    this.of(feature);
    return new AiServiceAnswers({ ...this.byFeature, [feature]: answer });
  }

  // The ask a use raises, or null where the use goes ahead: Coach's send and Talk's press ask while their feature is not on, and
  // the journal's open asks, blocking, while Echoes is unasked, so Echoes left off never asks again.
  asksAt(use) {
    switch (use) {
      case 'send-to-coach': return this.of('coach').isOn ? null : new Ask('coach', 'ask');
      case 'press-talk': return this.of('talk').isOn ? null : new Ask('talk', 'ask');
      case 'open-journal': return this.of('echoes').isUnasked ? new Ask('echoes', 'blocking') : null;
      default: throw new RangeError(`no use is ${use}`);
    }
  }

  // What Settings draws: a switch per feature, in order, on only where the feature is on; an unasked feature draws off.
  switches() {
    return FEATURES.map((feature) => ({ feature, on: this.of(feature).isOn }));
  }

  toJSON() { return Object.fromEntries(FEATURES.map((feature) => [feature, this.of(feature).toJSON()])); }
}

// The device's copy of the answers, which outlives every sign-in and sign-out, and `pending`: the features whose answer here was
// given while `account` was signed in and has not landed on that account, `{ account, features }`, or null.
export class DeviceCopy {
  constructor(answers, pending) {
    if (pending !== null && (typeof pending.account !== 'string' || pending.features.length === 0
      || pending.features.some((feature) => !FEATURES.includes(feature)))) {
      throw new RangeError('pending answers name an account and the features that wait for it');
    }
    this.answers = answers;
    this.pending = pending === null ? null : Object.freeze({ account: pending.account, features: Object.freeze(FEATURES.filter((feature) => pending.features.includes(feature))) });
    Object.freeze(this);
  }

  static empty() { return new DeviceCopy(AiServiceAnswers.unasked(), null); }

  static fromJSON(json) {
    if (json === null || typeof json !== 'object' || Object.keys(json).sort().join() !== 'answers,pending') {
      throw new RangeError('a device copy is {answers, pending}');
    }
    const pending = json.pending;
    if (pending !== null && (typeof pending !== 'object' || Object.keys(pending).sort().join() !== 'account,features' || !Array.isArray(pending.features))) {
      throw new RangeError('pending answers are {account, features}');
    }
    return new DeviceCopy(AiServiceAnswers.fromJSON(json.answers), pending);
  }

  // A person's answer, at `at` or just after the answer it replaces, whatever the clock says, so the newer answer is always the
  // later one. Signed in, it waits for the account and is the write to send; signed out (`account` null), it is the device's.
  answered(feature, value, at, account) {
    if (value !== 'on' && value !== 'off') throw new RangeError(`a person answers on or off, never ${value}`);
    const replaced = this.answers.of(feature);
    const answer = new Answer(value, replaced.isUnasked ? at : Math.max(at, replaced.answeredAt + 1));
    const answers = this.answers.with(feature, answer);

    const others = (this.pending?.features ?? []).filter((each) => each !== feature);
    if (account === null) {
      const pending = others.length === 0 ? null : { account: this.pending.account, features: others };
      return { copy: new DeviceCopy(answers, pending), write: null };
    }

    const waiting = this.pending?.account === account ? others : [];
    return { copy: new DeviceCopy(answers, { account, features: [...waiting, feature] }), write: { feature, answer } };
  }

  // The account's answers read while `account` is signed in, at sign-in and at every read after, feature by feature: where the
  // account is unasked the device's answer becomes the account's; an answer given here that has not landed stands where it is
  // newer; otherwise the account's stands and the device follows. The writes teach the account what it took from the device, and
  // wait until they land.
  merged(account, held) {
    const waiting = this.pending?.account === account ? this.pending.features : [];
    const kept = DeviceCopy.resolved(this.answers, held, waiting);
    const writes = FEATURES.filter((feature) => !kept.of(feature).equals(held.of(feature)))
      .map((feature) => ({ feature, answer: kept.of(feature) }));
    const pending = writes.length === 0 ? null : { account, features: writes.map((write) => write.feature) };
    return { copy: new DeviceCopy(kept, pending), writes };
  }

  // The account's answers a write's reply carries, `reply`, after `written` was sent for `account`: the written feature waits no
  // more unless it was answered again since, and every feature then resolves as a read's merge does. A reply for an account that
  // is no longer the one waiting changes nothing.
  adopted(account, written, reply) {
    if (this.pending !== null && this.pending.account !== account) return this;
    const landed = this.answers.of(written.feature).equals(written.answer);
    const waiting = (this.pending?.features ?? []).filter((feature) => !(landed && feature === written.feature));
    const pending = waiting.length === 0 ? null : { account, features: waiting };
    return new DeviceCopy(DeviceCopy.resolved(this.answers, reply, waiting), pending);
  }

  static resolved(device, held, waiting) {
    return new AiServiceAnswers(Object.fromEntries(FEATURES.map((feature) => {
      const here = device.of(feature);
      const there = held.of(feature);
      if (there.isUnasked) return [feature, here];
      if (waiting.includes(feature) && here.newerThan(there)) return [feature, here];
      return [feature, there];
    })));
  }

  toJSON() {
    return { answers: this.answers.toJSON(), pending: this.pending === null ? null : { account: this.pending.account, features: [...this.pending.features] } };
  }
}
