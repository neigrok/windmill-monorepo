import test from 'node:test';
import assert from 'node:assert/strict';
import { CarryLedger, rewriteDeviceValue } from '../../../../src/products/roadmap/domain/carryLedger.js';

test('a carry’s entry of the same refusal keeps what the kept list cleared and every stage either names as unapplied, and settles the notice only while none of them is left uncleared', () => {
  const ledger = (refusal) => new CarryLedger({ to: 't_00000000000000aa', created: true, refusal: { notice: 'notice:g1/0', ...refusal } });
  const merged = (held, given) => ledger(held).merging(ledger(given)).refusal;
  assert.deepEqual([
    merged({ settles: true, cleared: { t_00000000000000ee: 't_00000000000000f1' } }, { settles: false }),
    merged({ settles: false, unapplied: ['edits'] }, { settles: false, unapplied: ['coach'] }),
    merged({ settles: true, cleared: { edits: null } }, { settles: true, unapplied: ['edits', 'coach'] }),
    merged({ settles: false }, { settles: true }),
    ledger({ settles: false, unapplied: ['edits'] }).clearing('t_00000000000000ee', 't_00000000000000f1', 0).refusal,
    ledger({ settles: false, unapplied: ['edits'] }).clearing('edits', null, 0).refusal,
  ], [
    { notice: 'notice:g1/0', settles: true, cleared: { t_00000000000000ee: 't_00000000000000f1' } },
    { notice: 'notice:g1/0', settles: false, unapplied: ['edits', 'coach'] },
    { notice: 'notice:g1/0', settles: false, cleared: { edits: null }, unapplied: ['edits', 'coach'] },
    { notice: 'notice:g1/0', settles: true },
    { notice: 'notice:g1/0', settles: false, cleared: { t_00000000000000ee: 't_00000000000000f1' }, unapplied: ['edits'] },
    { notice: 'notice:g1/0', settles: true, cleared: { edits: null }, unapplied: ['edits'] },
  ]);
  assert.deepEqual(ledger({ settles: false }).merging(new CarryLedger({ to: 't_00000000000000aa', created: true, refusal: { notice: 'notice:g2/0', settles: true } })).refusal,
    { notice: 'notice:g2/0', settles: true }, 'another notice’s refusal stands whole');
});

test('a roadmap the server joins to another is renamed where a carry ledger names it, as the roadmap it became and as one a part became; any other row, type or roadmap is left as it was', () => {
  const ledger = new CarryLedger({ to: 't_00000000000000b1', created: true,
    refusal: { notice: 'notice:g1/0', settles: true, cleared: { t_00000000000000ee: 't_00000000000000b1', edits: null } } }).json;
  const other = { run: 't_00000000000000b1' };
  assert.deepEqual([
    rewriteDeviceValue('roadmap', 'carry:t_00000000000000aa', ledger, 'tree', 't_00000000000000b1', 't_00000000000000c2'),
    rewriteDeviceValue('roadmap', 'carry:t_00000000000000aa', ledger, 'tree', 't_00000000000000d3', 't_00000000000000c2'),
    rewriteDeviceValue('roadmap', 'carry:t_00000000000000aa', ledger, 'node', 't_00000000000000b1', 't_00000000000000c2'),
    rewriteDeviceValue('roadmap', 'made:t_00000000000000b1', other, 'tree', 't_00000000000000b1', 't_00000000000000c2'),
    rewriteDeviceValue('journal', 'carry:t_00000000000000aa', ledger, 'tree', 't_00000000000000b1', 't_00000000000000c2'),
  ], [
    { ...ledger, to: 't_00000000000000c2', refusal: { notice: 'notice:g1/0', settles: true, cleared: { t_00000000000000ee: 't_00000000000000c2', edits: null } } },
    ledger, ledger, other, ledger,
  ]);
});
