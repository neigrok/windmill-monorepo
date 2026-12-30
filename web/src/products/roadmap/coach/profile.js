import prompt from '../../../../../packages/api-contract/roadmap/coach/prompt.md?raw';
import firstContent from '../../../../../packages/api-contract/roadmap/coach/first-content.json' with { type: 'json' };
import refusals from '../../../../../packages/api-contract/roadmap/coach/refusals.json' with { type: 'json' };
import catalogFile from '../../../../../packages/api-contract/roadmap/catalog.json' with { type: 'json' };
import { jcs } from '../../../../../packages/api-contract/sync/reference/core/jcs.js';
import { lengthIn } from '../../../../../packages/api-contract/sync/reference/core/values.js';
import { Catalog } from '../../../platform/domain-kit/abilities.js';
import { CoachTurnBounds } from '../domain/conversation.js';

// The words Coach's model reads in a turn: the contract's own files (packages/api-contract/roadmap/coach/README.md),
// which every app ships as they are.
export const COACH_WORDS = Object.freeze({ prompt, firstContent, refusals });

// Roadmap's profile for the Coach engine (Roadmap Coach §8), as plain data: catalog roadmap/1's abilities the
// conversation is offered, the words every app ships, and §8's model class, effort, output and limits. It names no group:
// the tool host keeps a turn to one proposal a roadmap. The engine builds the first content around what the host gives
// it, so the words of the earlier conversation and of the setting are put together here.
export class RoadmapProfile {
  static name = 'roadmap.coach';
  static version = 1;
  static label = 'roadmap.coach.turn';

  constructor(catalog = new Catalog(catalogFile), words = COACH_WORDS) {
    this.catalog = catalog;
    this.words = words;
  }

  // The abilities a conversation is offered, in the catalog's order: about one roadmap, the reads, and where the person
  // may write it (`writes`: it is their own) the direct writes and the proposal; about all roadmaps (`about` null), the
  // reads, `list_trees` and the proposal, and no direct write.
  /** @param {{ about: string | null, writes: boolean }} conversation */
  offered({ about, writes }) {
    return this.catalog.abilities.filter((ability) => {
      if (ability.agent === 'proposes') return about === null || writes;
      if (ability.agent !== 'runs') return false;
      if (ability.name === 'list_trees') return about === null;
      return ability.kind === 'read' || (about !== null && writes);
    });
  }

  // The profile of a turn under `seat`. Every ability that runs or proposes and is no read counts toward the write cap.
  /** @param {{ seat: 'bound' | 'anon', about: string | null, writes: boolean }} conversation */
  of({ seat, about, writes }) {
    return {
      name: RoadmapProfile.name,
      version: RoadmapProfile.version,
      system: [this.words.prompt],
      firstContent: { historyPrefix: '', contextPrefix: '', questionPrefix: '', emptyQuestion: this.words.firstContent.pictureOnlyQuestion },
      refusals: { ...this.words.refusals },
      tools: this.offered({ about, writes }).map((ability) => ({ name: ability.name, description: ability.description, input: ability.input,
        countsAsWrite: ability.kind !== 'read', strict: ability.strict })),
      groups: [],
      model: 'large',
      effort: seat === 'bound' ? 'medium' : 'low',
      output: { maxTokens: 8_000, minTokens: 1_024 },
      label: RoadmapProfile.label,
      limits: { modelCalls: 12, abilityCalls: 20, writes: 6 },
    };
  }

  // The earlier conversation as one block: its marker, then the messages the domain gives (`Conversation.earlier`, the
  // last 24 turns) in canonical form, oldest first, each under its speaker, so no text it holds reads as a line of its
  // own, an answer that broke off marked `unfinished`; fewer from the oldest where the block passes its bytes; nothing
  // where there is none.
  /** @param {readonly import('../domain/conversation.js').CoachMessageValue[]} messages */
  history(messages) {
    const marker = this.words.firstContent.earlierConversation.marker;
    const kept = messages.map((message) => ({ speaker: message.role, text: message.text, ...(message.isUnfinished ? { unfinished: true } : {}) }));
    const block = () => `${marker}\n${jcs(kept)}`;
    while (kept.length > 0 && lengthIn('bytes', block()) > CoachTurnBounds.historyBytes) kept.shift();
    return kept.length === 0 ? '' : block();
  }

  // The setting as the model reads it, on one line: the roadmap the conversation is about and the step it started from, in
  // canonical form, or that it is about all of the person's.
  /** @param {import('../../../platform/domain-kit/values.js').JsonObject | null} setting */
  setting(setting) {
    const words = this.words.firstContent.setting;
    return setting === null ? words.allRoadmaps : `${words.roadmap} ${jcs(setting)}`;
  }
}
