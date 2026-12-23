// Gym as its own service admits it, from version 17 (gym-service.md §6.1): a create carries every register gym reads its
// record by (engine.md A.2 "Whole creates"). `GymProduct` alone is version 16, which the C++ server and the model servers keep.

import { isAlive } from '../core/rows.js';
import { Refusal } from '../server/admit.js';
import { GymProduct } from './product.js';

const NEEDED = {
  routine: ['name', 'entries'],
  exercise: ['name', 'pattern', 'equipment', 'stepKg'],
  session: ['startedAt'],
  set: ['sessionId', 'exerciseId', 'weightKg', 'reps', 'completedAt'],
  note: ['title'],
  proposal: ['routineId', 'intent', 'door', 'changes'],
  workoutProposal: ['sessionId', 'door', 'changes'],
  thread: ['title'],
  message: ['threadId', 'role', 'at'],
};

export class GymRailsProduct extends GymProduct {
  check(ctx, records) {
    for (const { original, after } of records) {
      if (!isAlive(after) || (original !== undefined && isAlive(original))) continue;
      const unset = (NEEDED[after.t] ?? []).find((field) => (after.f?.[field]?.[0] ?? null) === null);
      if (unset !== undefined) throw new Refusal(unset === 'exerciseId' ? 'unknown-exercise' : 'invalid');
    }
    return super.check(ctx, records);
  }
}
