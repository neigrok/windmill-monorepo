import test from 'node:test';
import assert from 'node:assert/strict';
import { Contract } from '../../../platform/domain-kit/vectors.js';
import { appliedChanges, changeWords, changesCount, deletedLine, moreChanges, outcomeLine, refusedLine } from '../../../../src/products/roadmap/coach/changeLine.js';

// §7: each case of packages/api-contract/roadmap/coach/changes.json reads its words: a review's row, a decided card's
// outcome, an Apply refused, the steps deleted after a suggestion, and the counts the card, the review and the band say.
for (const vector of Contract.vectors('roadmap/coach/changes.json')) {
  test(`changes.json: ${vector.name}`, () => {
    const { row, after, outcome, count, more, applied, refused, deleted } = vector.input;
    if (row !== undefined) return assert.deepEqual(changeWords(row, after), vector.expect);
    // W-17: where the shared sentence says "this phone", the web says "this browser".
    if (refused !== undefined) return assert.deepEqual({ line: refusedLine(refused) }, { line: vector.expect.line.replace('this phone', 'this browser') });
    if (deleted !== undefined) return assert.deepEqual({ line: deletedLine(deleted) }, vector.expect);
    if (outcome !== undefined) return assert.deepEqual({ line: outcomeLine(outcome) }, vector.expect);
    if (count !== undefined) return assert.deepEqual({ line: changesCount(count) }, vector.expect);
    if (more !== undefined) return assert.deepEqual({ line: moreChanges(more) }, vector.expect);
    return assert.deepEqual({ line: appliedChanges(applied) }, vector.expect);
  });
}
