import prompt from '../../../../../packages/api-contract/gym/coach/prompt.md?raw';
import firstContent from '../../../../../packages/api-contract/gym/coach/first-content.json' with { type: 'json' };
import refusals from '../../../../../packages/api-contract/gym/coach/refusals.json' with { type: 'json' };
import catalogFile from '../../../../../packages/api-contract/gym/catalog-3.json' with { type: 'json' };
import { Catalog } from '../../../platform/domain-kit/abilities.js';
import { AbilityRefusals } from '../domain/coach/conversation.js';
import { COACH_USE } from './use.js';

// The words Coach's model reads in a turn: the contract's own files (packages/api-contract/gym/coach/README.md), which
// every app ships as they are.
export const COACH_WORDS = Object.freeze({ prompt, firstContent, refusals });

const GROUPS = Object.freeze([
  { name: 'routine-proposal', tools: ['propose_routine_change', 'propose_routine_removal'], maxSuccesses: 1, code: 'one-proposal' },
  { name: 'workout-proposal', tools: ['propose_workout_change'], maxSuccesses: 1, code: 'one-proposal' },
  { name: 'note', tools: ['save_note'], maxSuccesses: 1, code: 'one-note' },
]);

// Gym's profile for the Coach engine, for each seat (gym Coach on the AI service §3): catalog/3's tools the seat is
// offered, each strict as the catalog states it, the words every app ships, the limits of phone-hosted Coach abilities
// Appendix A and the groups the gate allows once. The engine builds the first content around what the host gives it,
// so the words of the history and the setting are put together here.
export class GymProfile {
  static name = COACH_USE.name;
  static version = COACH_USE.version;

  constructor(catalog = new Catalog(catalogFile), words = COACH_WORDS) {
    this.catalog = catalog;
    this.words = words;
  }

  /** @param {'bound' | 'anon'} seat */
  of(seat) {
    const tools = this.catalog.offered(seat);
    const offered = new Set(tools.map((ability) => ability.name));
    return {
      name: GymProfile.name,
      version: GymProfile.version,
      system: [this.words.prompt],
      firstContent: { historyPrefix: '', contextPrefix: '', questionPrefix: '', emptyQuestion: this.words.firstContent.pictureOnlyQuestion },
      refusals: this.sentences(),
      tools: tools.map((ability) => ({ name: ability.name, description: ability.description, input: ability.input,
        countsAsWrite: ability.kind === 'add', strict: ability.strict })),
      groups: GROUPS.filter((group) => group.tools.every((name) => offered.has(name))).map((group) => ({ ...group, tools: [...group.tools] })),
      model: 'large',
      effort: seat === 'bound' ? 'medium' : 'low',
      output: { maxTokens: 8_000, minTokens: 1_024 },
      label: 'coach',
      limits: { modelCalls: 8, abilityCalls: 12, writes: 6 },
    };
  }

  // The earlier conversation as one block, oldest first, each line under its speaker's name, an answer that broke off
  // saying so; nothing when there is none.
  /** @param {readonly import('../domain/coach/conversation.js').CoachMessageValue[]} messages */
  history(messages) {
    if (messages.length === 0) return '';
    const earlier = this.words.firstContent.earlierConversation;
    const told = messages.map((message) => {
      const said = [message.text, message.isUnfinished ? earlier.unfinished : ''].filter((words) => words !== '');
      return `\n\n${earlier[message.role]}: ${said.join('\n')}`;
    });
    return earlier.marker + told.join('');
  }

  // The setting of a question: which workout is open, since the model would not know to look; nothing when none is.
  /** @param {import('../domain/training.js').SessionValue | null} openWorkout */
  setting(openWorkout) {
    return openWorkout === null ? [] : [this.words.firstContent.openWorkout.replace('{sessionId}', openWorkout.id.record)];
  }

  // The sentence beside each code the model may read. `one-proposal` names no target, since one code answers both groups;
  // `invalid-input` and the executor's own codes have no sentence in the words, so the model reads the code.
  sentences() {
    const said = { ...this.words.refusals, 'one-proposal': this.words.refusals['one-proposal'].replace('{target}', 'routine or workout') };
    for (const code of [...Object.values(AbilityRefusals), 'one-note']) if (!Object.hasOwn(said, code)) said[code] = '';
    return said;
  }
}
