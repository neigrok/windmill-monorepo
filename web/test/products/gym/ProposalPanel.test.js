import test from 'node:test';
import assert from 'node:assert/strict';
import { Id } from '../../../src/platform/domain-kit/entities.js';
import { ActionRunner, EngineReplica } from '../../../src/platform/domain-kit/runner.js';
import { FixedZone } from '../../../src/platform/domain-kit/time.js';
import { registry } from '../../../src/products/gym/registry.js';
import { GymRefusals } from '../../../src/products/gym/domain/gymRules.js';
import { REMOVAL_RECEIPTS } from '../../../src/products/gym/domain/proposals.js';
import { Routine, RoutineValue } from '../../../src/products/gym/domain/routines.js';
import { browserWith, confirmed, elementsOf, findByClass, gymAccount, loadScreen, renderHook, roomLog, settle, textOf } from './harness.mjs';

const routine = (id, name) => confirmed('routine', id, { name, position: 0, entries: [
  { exerciseId: 'bench-press', sets: [{ weightKg: 60, reps: 8 }] }, { exerciseId: 'barbell-row', sets: [{ weightKg: 40, reps: 8 }] },
] });

// Coach's pending proposal for Push A: the bench retargeted, the row kept.
function proposal(fields = {}, id = 'proposal0001') {
  return confirmed('proposal', id, { routineId: 'routinePushA', intent: 'revise', proposedName: 'Push A', baseName: 'Push A',
    summary: '', door: 'ask', threadId: 'thread000001', changeCount: 1, state: 'pending',
    changes: [
      { kind: 'retargeted', exerciseId: 'bench-press', before: { sets: [{ weightKg: 60, reps: 8 }] }, after: { sets: [{ weightKg: 62.5, reps: 8 }] } },
      { kind: 'kept', exerciseId: 'barbell-row', after: { sets: [{ weightKg: 40, reps: 8 }] } },
    ], ...fields }, { rc: 1 });
}

function button(tree, label) {
  return elementsOf(tree).find((element) => element.props?.children === label && (element.type === 'button' || element.type?.name === 'Button'));
}

async function panel(t, rows, log = roomLog()) {
  browserWith();
  const gym = await gymAccount(t, rows);
  const { ProposalPanel } = await loadScreen('products/gym/Proposals.jsx');
  const screen = renderHook(t, () => ProposalPanel({ id: 'proposal0001', log }));
  await settle();
  return { gym, screen };
}

test('the pending proposal presents its entire diff inline, folds unchanged rows, and applies into a persistent receipt', async (t) => {
  const { gym, screen } = await panel(t, [routine('routinePushA', 'Push A'), proposal()]);
  assert.equal(elementsOf(screen.tree).some((element) => element.type?.name === 'Dialog'), false);
  assert.equal(textOf(findByClass(screen.tree, 'gym-proposal-kicker')[0]), 'Push A · 1 change');
  assert.deepEqual(findByClass(screen.tree, 'gym-diff-row').map((row) => row.props.className), ['gym-diff-row is-retargeted', 'gym-diff-row is-kept-run']);
  findByClass(screen.tree, 'gym-diff-unfold')[0].props.onClick();
  assert.deepEqual(findByClass(screen.tree, 'gym-diff-row').map((row) => row.props.className), ['gym-diff-row is-retargeted', 'gym-diff-row is-kept']);
  await button(screen.tree, 'Apply').props.onClick();
  await settle();
  assert.deepEqual(await gym.owed(), ['ready gym.applyProposal proposal0001']);
  assert.equal(textOf(findByClass(screen.tree, 'gym-coach-receipt')[0]), 'Applied · Push A · 1 change');
  assert.equal(button(screen.tree, 'Apply'), undefined);
  assert.equal(findByClass(screen.tree, 'gym-diff-row').length, 2);
});

test('turning down is an inline action with a settled receipt and no dialog', async (t) => {
  const { gym, screen } = await panel(t, [routine('routinePushA', 'Push A'), proposal()]);
  await button(screen.tree, 'Turn this down').props.onClick();
  await settle();
  assert.deepEqual(await gym.owed(), ['ready gym.dismissProposal proposal0001']);
  assert.equal(textOf(findByClass(screen.tree, 'gym-coach-receipt')[0]), 'Turned down · nothing changed.');
  assert.equal(button(screen.tree, 'Turn this down'), undefined);
});

test('a reopened message reads the server settled state and never offers a second apply', async (t) => {
  const { screen } = await panel(t, [routine('routinePushA', 'Push A'), proposal({ state: 'applied', settledAt: 2 })]);
  assert.equal(button(screen.tree, 'Apply'), undefined);
  assert.equal(textOf(findByClass(screen.tree, 'gym-coach-receipt')[0]), 'Applied · Push A · 1 change');
});

test('a refused apply retains the complete inline proposal and says why in place', async (t) => {
  const { gym, screen } = await panel(t, [routine('routinePushA', 'Push A'), proposal()]);
  gym.refuseWrites();
  await button(screen.tree, 'Apply').props.onClick();
  await settle();
  assert.equal(textOf(findByClass(screen.tree, 'gym-proposal-refusal')[0]), 'That wasn’t applied — this device couldn’t store it.');
  assert.equal(findByClass(screen.tree, 'gym-diff-row').length, 2);
  assert.equal(button(screen.tree, 'Apply').props.disabled, false);
  assert.deepEqual(await gym.owed(), []);
});

test('an apply over a proposal settled elsewhere is refused in the store’s own words, and the panel reads the store again', async (t) => {
  const { gym, screen } = await panel(t, [routine('routinePushA', 'Push A'), proposal()]);
  // Turned down on the phone while this panel stood open on the pending read.
  await gym.land({ ...proposal({ state: 'dismissed', settledAt: 2 }), seq: 3 });
  assert.notEqual(button(screen.tree, 'Apply'), undefined);
  await button(screen.tree, 'Apply').props.onClick();
  await settle();
  assert.equal(textOf(findByClass(screen.tree, 'gym-proposal-refusal')[0]), 'That proposal has already been settled.');
  assert.equal(textOf(findByClass(screen.tree, 'gym-coach-receipt')[0]), 'Turned down · nothing changed.');
  assert.equal(button(screen.tree, 'Apply'), undefined);
  assert.deepEqual(await gym.owed(), []);
});

test('the in-flight decision disables both mutations, and live workout context remains explicit', async (t) => {
  const { gym, screen } = await panel(t, [routine('routinePushA', 'Push A'), proposal()], roomLog({ session: { id: 'live' } }));
  assert.equal(textOf(findByClass(screen.tree, 'gym-proposal-caveat')[0]), 'You are mid-workout. Applying changes next time, not this session.');
  const result = button(screen.tree, 'Apply').props.onClick();
  assert.equal(button(screen.tree, 'Saving…').props.disabled, true);
  assert.equal(button(screen.tree, 'Turn this down').props.disabled, true);
  await result;
  await settle();
  assert.deepEqual(await gym.owed(), ['ready gym.applyProposal proposal0001']);
  assert.equal(findByClass(screen.tree, 'gym-proposal-caveat').length, 0);
});

test('a pending review belongs to its routine card and remains open after applying a removal refreshes the list', async (t) => {
  browserWith();
  const gym = await gymAccount(t, [routine('routinePushA', 'Push A'),
    confirmed('proposal', 'proposal0001', { routineId: 'routinePushA', intent: 'remove', proposedName: 'Push A', summary: '',
      door: 'mcp', agent: 'Trainer', changes: [], state: 'pending' }, { rc: 1 })]);
  const { RoutinesList } = await loadScreen('products/gym/Routines.jsx');
  const screen = renderHook(t, () => RoutinesList({ log: roomLog({ session: { id: 'live' } }) }));
  await settle();
  const cards = findByClass(screen.tree, 'gym-routine');
  assert.equal(cards.length, 1);
  const preview = elementsOf(cards[0]).find((element) => element.type?.name === 'ProposalPreview');
  assert.equal(preview.props.routine.id, 'routinePushA');
  assert.equal(findByClass(screen.tree, 'gym-proposals').length, 0);
  preview.props.onExpand('proposal0001');
  let panel = elementsOf(screen.tree).find((element) => element.type?.name === 'ProposalPanel');
  assert.equal(panel.props.id, 'proposal0001');
  assert.equal(elementsOf(screen.tree).filter((element) => element.type?.name === 'ProposalPreview').length, 0);

  // The panel the card handed its props to, applied the way the lifter applies it, while a workout is open.
  const review = renderHook(t, () => panel.type(panel.props));
  await settle();
  const drawn = () => ({ caveats: findByClass(review.tree, 'gym-proposal-caveat').map(textOf),
    buttons: elementsOf(findByClass(review.tree, 'gym-proposal-band')[0]).filter((element) => element.type?.name === 'Button')
      .map(({ props }) => ({ label: props.children, variant: props.variant, disabled: props.disabled })) });
  assert.deepEqual(drawn(), { caveats: [], buttons: [{ label: 'Remove routine', variant: 'danger', disabled: false }] });
  const removed = button(review.tree, 'Remove routine').props.onClick();
  assert.deepEqual(drawn(), { caveats: [], buttons: [{ label: 'Removing…', variant: 'danger', disabled: true }] });
  await removed;
  await settle();
  assert.deepEqual(await gym.owed(), ['ready gym.applyProposal proposal0001']);
  panel = elementsOf(screen.tree).find((element) => element.type?.name === 'ProposalPanel');
  assert.equal(panel.props.id, 'proposal0001');
  assert.equal(findByClass(screen.tree, 'gym-routine').length, 0);
  assert.equal(textOf(findByClass(review.tree, 'gym-coach-receipt')[0]), 'Removal waiting to sync.');
  assert.equal(button(review.tree, 'Remove routine'), undefined);
});

test('a removal outcome survives its deleted proposal until the receipt intersects a visible page', async (t) => {
  const browser = browserWith();
  const gym = await gymAccount(t);
  await gym.engine.commit('self/gym', [], { local: { [REMOVAL_RECEIPTS]: { proposal0001: {
    status: 'applied', snapshot: { routineId: 'routinePushA', intent: 'remove', proposedName: '', baseName: 'Push A',
      summary: '', changes: [], door: 'mcp', agent: 'Trainer', state: 'pending' },
  } } } });
  let intersect;
  const previous = globalThis.IntersectionObserver;
  globalThis.IntersectionObserver = class {
    constructor(callback) { intersect = (isIntersecting) => callback([{ isIntersecting }]); }
    observe() {}
    disconnect() {}
  };
  t.after(() => { if (previous) globalThis.IntersectionObserver = previous; else delete globalThis.IntersectionObserver; });
  const { RoutinesList } = await loadScreen('products/gym/Routines.jsx');
  const list = renderHook(t, () => RoutinesList({ log: roomLog() }), { live: true });
  await settle();
  button(list.tree, 'View receipt').props.onClick();
  await settle();
  const props = elementsOf(list.tree).find((element) => element.type?.name === 'ProposalPanel').props;
  assert.equal(props.id, 'proposal0001');
  const { ProposalPanel } = await loadScreen('products/gym/Proposals.jsx');
  const screen = renderHook(t, () => ProposalPanel(props), { live: true });
  await settle();
  const receipt = () => findByClass(screen.tree, 'gym-coach-receipt')[0];
  assert.equal(textOf(receipt()), 'Applied · Push A · routine removed');
  receipt().ref({});
  intersect(false);
  await settle();
  const retained = () => gym.engine.readDeviceRows('gym')[REMOVAL_RECEIPTS];
  assert.ok(retained().proposal0001);
  browser.hide();
  intersect(true);
  await settle();
  assert.ok(retained().proposal0001);
  browser.show();
  await settle();
  assert.equal(retained(), undefined);
  assert.equal(textOf(receipt()), 'Applied · Push A · routine removed');
  assert.equal(elementsOf(list.tree).filter((element) => element.type?.name === 'ProposalPanel').length, 1);
  list.unmount();
  const reopened = renderHook(t, () => RoutinesList({ log: roomLog() }));
  await settle();
  assert.equal(button(reopened.tree, 'View receipt'), undefined);
});

test('a direct proposal can switch to another routine review and follows the next proposal route', async (t) => {
  browserWith();
  await gymAccount(t, [routine('routinePushA', 'Push A'), routine('routinePullA', 'Pull A'),
    proposal(), proposal({ routineId: 'routinePullA', proposedName: 'Pull A', baseName: 'Pull A' }, 'proposal0002')]);
  const { RoutinesList } = await loadScreen('products/gym/Routines.jsx');
  let reviewing = 'proposal0001';
  const screen = renderHook(t, () => RoutinesList({ log: roomLog(), reviewing }));
  await settle();
  const panelId = () => elementsOf(screen.tree).find((element) => element.type?.name === 'ProposalPanel')?.props.id;
  assert.equal(panelId(), 'proposal0001');
  elementsOf(screen.tree).find((element) => element.type?.name === 'ProposalPreview').props.onExpand('proposal0002');
  assert.equal(panelId(), 'proposal0002');
  reviewing = null;
  screen.redraw();
  await settle();
  assert.equal(panelId(), undefined);
  reviewing = 'proposal0001';
  screen.redraw();
  await settle();
  assert.equal(panelId(), 'proposal0001');
});

test('a pending proposal over an edit the log has not confirmed is out of date: the domain closes Apply and Turn this down and says why', async (t) => {
  browserWith();
  const gym = await gymAccount(t, [routine('routinePushA', 'Push A'), proposal()]);
  // The lifter renames the routine on this device; the log has not confirmed it, so the proposal's base is gone from under it.
  const runner = new ActionRunner(new EngineReplica(gym.engine), registry, new FixedZone(0));
  const draft = runner.open(Routine, new Id('routinePushA', Routine));
  const saved = await runner.save(draft.edit((held) => new RoutineValue(held.id, 'Push B', held.position, held.entries)), GymRefusals);
  assert.equal(saved.result.kind, 'saved');
  assert.deepEqual(await gym.owed(), ['ready update routine routinePushA name']);
  const { ProposalPanel } = await loadScreen('products/gym/Proposals.jsx');
  const screen = renderHook(t, () => ProposalPanel({ id: 'proposal0001', log: roomLog() }));
  await settle();
  assert.equal(button(screen.tree, 'Apply'), undefined);
  assert.equal(button(screen.tree, 'Turn this down'), undefined);
  assert.equal(findByClass(screen.tree, 'gym-proposal-band').length, 0);
  assert.equal(textOf(findByClass(screen.tree, 'gym-coach-receipt')[0]), 'The routine changed after this was written. Nothing was applied.');
  assert.equal(findByClass(screen.tree, 'gym-diff-row').length, 2);
  assert.equal(findByClass(screen.tree, 'gym-proposal-refusal').length, 0);
});

test('a pending proposal whose load the copy’s floor refuses is out of date: the domain closes Apply and Turn this down and says why, as the Coach card does', async (t) => {
  browserWith();
  // Coach assists Pull A's pull-ups by 20 kg, which a bodyweight movement allows.
  const gym = await gymAccount(t, [
    confirmed('routine', 'routinePullA', { name: 'Pull A', position: 0, entries: [{ exerciseId: 'pull-up', sets: [{ weightKg: 0, reps: 8 }] }] }),
    proposal({ routineId: 'routinePullA', proposedName: 'Pull A', baseName: 'Pull A', changes: [
      { kind: 'retargeted', exerciseId: 'pull-up', before: { sets: [{ weightKg: 0, reps: 8 }] }, after: { sets: [{ weightKg: -20, reps: 8 }] } },
    ] })]);
  const { ProposalPanel } = await loadScreen('products/gym/Proposals.jsx');
  const screen = renderHook(t, () => ProposalPanel({ id: 'proposal0001', log: roomLog({ session: { id: 'live' } }) }), { live: true });
  await settle();
  const drawn = (tree) => ({ apply: button(tree, 'Apply') !== undefined, turnDown: button(tree, 'Turn this down') !== undefined,
    bands: findByClass(tree, 'gym-proposal-band').length, caveats: findByClass(tree, 'gym-proposal-caveat').length,
    receipts: findByClass(tree, 'gym-coach-receipt').map(textOf), rows: findByClass(tree, 'gym-diff-row').length,
    refusals: findByClass(tree, 'gym-proposal-refusal').length });
  assert.deepEqual(drawn(screen.tree), { apply: true, turnDown: true, bands: 1, caveats: 1, receipts: [], rows: 1, refusals: 0 });
  // The phone makes Pull Up a barbell movement, which carries 0 kg or more, and this copy hears of it.
  await gym.land(confirmed('exerciseName', 'pull-up', { equipment: 'barbell' }, { rc: 2 }));
  await settle();
  const outOfDate = { apply: false, turnDown: false, bands: 0, caveats: 0,
    receipts: ['This change sets a load below what one of its movements allows. Nothing was applied.'], rows: 1, refusals: 0 };
  assert.deepEqual(drawn(screen.tree), outOfDate);
  // Opened again, the review reads it so from the copy before anyone applies it.
  screen.unmount();
  const reopened = renderHook(t, () => ProposalPanel({ id: 'proposal0001', log: roomLog({ session: { id: 'live' } }) }));
  await settle();
  assert.deepEqual(drawn(reopened.tree), outOfDate);
  assert.deepEqual(await gym.owed(), []);
});
