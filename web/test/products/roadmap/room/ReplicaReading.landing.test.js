import test from 'node:test';
import assert from 'node:assert/strict';
import { CONSTANTS } from '../../../../../packages/api-contract/sync/reference/core/constants.js';
import { RoadmapProduct } from '../../../../../packages/api-contract/sync/reference/roadmap/product.js';
import { Harness } from '../../../platform/domain-kit/harness.js';
import { roadmapRegistry } from '../domain/vectors.js';
import { CreateRoadmap } from '../../../../src/products/roadmap/domain/roadmaps.js';
import { ChangePrerequisites, DeleteStep } from '../../../../src/products/roadmap/domain/steps.js';
import { RoadmapRefusals, RoadmapScopes } from '../../../../src/products/roadmap/domain/roadmapRules.js';
import { ReplicaReading } from '../../../../src/products/roadmap/room/ReplicaReading.js';
import { landingLine } from '../../../../src/products/roadmap/copy.js';

// D-5, INV-1 and §6 of roadmap-on-the-engine.md: a link to a step deleted elsewhere is read through to that step's prerequisites.
for (const { first, telling } of [
  { first: 'delete', telling: 'the device that linked is told how' },
  { first: 'link', telling: 'nothing is told, the delete having met nothing of the person\'s' },
]) {
  test(`a link made offline to a step another device deleted offline converges on that step's prerequisites on every device and the server; the ${first} reaching the server first, ${telling}`, async () => {
    const committed = (outcome) => {
      assert.equal(outcome.kind, 'committed', JSON.stringify(outcome));
      return outcome.result;
    };
    const deleting = await Harness.open({ registry: roadmapRegistry, product: new RoadmapProduct(), scope: RoadmapScopes.account });
    try {
      const { tree, steps } = committed(await deleting.runner.runAct(new CreateRoadmap('Learn to sail', { steps: [
        { key: 'dock', label: 'Leave the dock' }, { key: 'wind', label: 'Read the wind' },
        { key: 'rig', label: 'Rig the boat' }, { key: 'sail', label: 'Sail with an instructor' },
      ], links: [['dock', 'wind'], ['rig', 'sail']] })));
      for (const scope of [RoadmapScopes.tree(tree), RoadmapScopes.overlay(tree)]) deleting.observe(scope);
      await deleting.sync();
      const linking = await deleting.device();
      await deleting.sync();

      // Offline: neither device syncs while the person deletes on one and links on the other.
      committed(await deleting.runner.runAct(new DeleteStep(tree, steps.wind)));
      await deleting.advance(CONSTANTS.HOLD_MS);
      committed(await linking.runner.runAct(new ChangePrerequisites(tree, steps.sail, { add: [steps.wind] })));
      // Both reconnect: the one named first sends alone, then every device syncs.
      await (first === 'delete' ? deleting : linking).senderStep();
      await deleting.sync();
      const later = await deleting.device();
      await deleting.sync();

      const keyOf = new Map(Object.entries(steps).map(([key, id]) => [id, key]));
      const room = async (phone) => {
        const reading = new ReplicaReading({ treeId: tree, timers: phone.env.timers,
          session: { getSnapshot: () => ({ engine: phone.engine, ready: true, online: true, error: false }), subscribe: () => () => {} },
          repository: { loadProgress: async () => assert.fail('an owner reads their own marks'), loadActivity: async () => [] } });
        const { seed } = await reading.read({ signal: new AbortController().signal });
        const lines = reading.landing();
        reading.close();
        return {
          steps: seed.nodes.map((step) => [keyOf.get(step.id), step.prerequisites.map((id) => keyOf.get(id)).sort()]).sort(),
          lines, said: lines.map(landingLine), refused: phone.notices(RoadmapRefusals, RoadmapScopes.tree(tree)),
        };
      };
      const converged = [['dock', []], ['rig', []], ['sail', ['dock', 'rig']]];
      const quiet = { steps: converged, lines: [], said: [], refused: [] };
      const toldHow = {
        steps: converged,
        lines: [{ key: `follows:${steps.sail}:${steps.wind}`, step: steps.sail, rule: 'follows', removed: ['Read the wind'],
          followed: ['Leave the dock'], told: { nodes: [], edges: [[steps.wind, steps.sail]] } }],
        said: ['Read the wind was removed. This now follows Leave the dock.'], refused: [],
      };
      assert.deepEqual({ deleting: await room(deleting), linking: await room(linking), later: await room(later) },
        { deleting: quiet, linking: first === 'delete' ? toldHow : quiet, later: quiet },
        'each room reads Sail with an instructor behind Leave the dock and Rig the boat, Read the wind gone and nothing refused, and tells what §6 says');
      assert.deepEqual(deleting.server.rowsOf(`tree:${tree}`).filter((row) => row.t === 'node' || row.t === 'edge')
        .map((row) => [row.t, ...(row.t === 'edge' ? row.id : [row.id]).map((id) => keyOf.get(id)), row.life[0]]).sort(), [
        ['edge', 'dock', 'wind', 'alive'], ['edge', 'rig', 'sail', 'alive'], ['edge', 'wind', 'sail', 'alive'],
        ['node', 'dock', 'alive'], ['node', 'rig', 'alive'], ['node', 'sail', 'alive'], ['node', 'wind', 'dead'],
      ], 'the server holds Read the wind dead and every link alive, the new one among them');
    } finally {
      deleting.close();
    }
  });
}
