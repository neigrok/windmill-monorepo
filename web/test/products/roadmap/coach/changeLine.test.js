import test from 'node:test';
import assert from 'node:assert/strict';
import { Contract } from '../../../platform/domain-kit/vectors.js';
import { appliedChanges, changeWords, changesCount, moreChanges, outcomeLine } from '../../../../src/products/roadmap/coach/changeLine.js';

// §7: each case of packages/api-contract/roadmap/coach/changes.json reads its words: a review's row, a decided card's
// outcome, and the counts the card, the review and the band say.
for (const vector of Contract.vectors('roadmap/coach/changes.json')) {
  test(`changes.json: ${vector.name}`, () => {
    const { row, after, outcome, count, more, applied } = vector.input;
    if (row !== undefined) return assert.deepEqual(changeWords(row, after), vector.expect);
    if (outcome !== undefined) return assert.deepEqual({ line: outcomeLine(outcome) }, vector.expect);
    if (count !== undefined) return assert.deepEqual({ line: changesCount(count) }, vector.expect);
    if (more !== undefined) return assert.deepEqual({ line: moreChanges(more) }, vector.expect);
    return assert.deepEqual({ line: appliedChanges(applied) }, vector.expect);
  });
}
