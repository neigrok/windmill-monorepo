#!/usr/bin/env node
// A browser of one account on the drive's stack (drive_stack.py). Each run is a fresh one: it reads the account by sync,
// runs one command, closes as a tab does, letting a held delete go, and waits until roadmap's service has taken every
// write, then prints one JSON line of what the command made or read with the count of writes left unsent.
// Steps are named by their labels, which a fixture keeps unique within a roadmap.
//   plant {title, done?, public?}         *Learn to sail*'s six steps under `title`, the `done` ones completed, made public
//   edit {tree, ops}                      each op one act: {complete}, {rename, to}, {delete} or {add, after}
//   delete-roadmap {tree}
//   make-folder {name, roadmap}           a folder made, then the roadmap filed in it
//   read {}                               every roadmap of the account with its steps, its folders and Coach's conversations
// Run: WM_STACK_ROADMAP=<where roadmap's routes stand> WM_ROADMAP_E2E_SESSION=<a file holding {account, token, email}> \
//   node tools/roadmap-e2e/browser.mjs <command> '<arguments as JSON>'

import { RoadmapBrowser } from '../local-stack/roadmapBrowser.mjs';
import { Id } from '../../web/src/platform/domain-kit/entities.js';
import { CreateRoadmap, DeleteRoadmap, Folder, Roadmap, RoadmapMeta, SetVisibility, readFolders }
  from '../../web/src/products/roadmap/domain/roadmaps.js';
import { CreateFolder, FileRoadmap } from '../../web/src/products/roadmap/domain/folders.js';
import { ChangeStep, CreateStep, DeleteStep, RoadmapStep, readTree } from '../../web/src/products/roadmap/domain/steps.js';
import { FollowGraph } from '../../web/src/products/roadmap/domain/graph.js';
import { Complete, StepMark } from '../../web/src/products/roadmap/domain/progress.js';
import { Subtask } from '../../web/src/products/roadmap/domain/workspace.js';
import { CoachMessage, CoachProposal, CoachThread } from '../../web/src/products/roadmap/domain/conversation.js';
import { RoadmapScopes } from '../../web/src/products/roadmap/domain/roadmapRules.js';

const [command, given = '{}'] = process.argv.slice(2);
const asked = JSON.parse(given);
setTimeout(() => { console.log(JSON.stringify({ error: 'deadline' })); process.exit(1); }, 120_000).unref();

const browser = await RoadmapBrowser.open({ service: process.env.WM_STACK_ROADMAP, session: process.env.WM_ROADMAP_E2E_SESSION });

// An act run as the browser runs it and its tab then closed: a held delete goes as the closing tab lets it go, at once.
const run = async (act) => {
  const outcome = await browser.runner.runAct(act);
  if (outcome.kind === 'committed') await browser.engine.leave();
  return outcome;
};

const roadmapsOf = () => browser.read((reader) => reader.inScope(RoadmapScopes.account,
  (scope) => scope.repository(Roadmap).all('drawn').map((roadmap) => String(roadmap.id.record))));

// One roadmap as the account holds it: its title and visibility, and each step by its label, whether it is done, the
// labels of the steps it follows as the web draws them, past a deleted step to the ones behind it, and of its subtasks.
const roadmap = async (tree) => {
  const { meta, drawn } = await browser.read((reader) => reader.inScope(RoadmapScopes.tree(tree), (scope) => ({
    meta: scope.repository(RoadmapMeta).find(new Id('meta', RoadmapMeta), 'drawn'),
    drawn: readTree(tree, scope),
  })));
  const { marks, subtasks } = await browser.read((reader) => reader.inScope(RoadmapScopes.overlay(tree), (scope) => ({
    marks: scope.repository(StepMark).all('drawn'),
    subtasks: scope.repository(Subtask).all('drawn'),
  })));
  const graph = new FollowGraph(drawn);
  const steps = drawn.nodes.filter((step) => step.present);
  const label = new Map(steps.map((step) => [step.id, step.label]));
  const done = new Set(marks.filter((mark) => mark.status === 'complete').map((mark) => String(mark.id.record)));
  return { tree, title: meta?.title ?? '', visibility: meta?.visibility ?? 'private', steps: steps.map((step) => ({
    label: step.label, done: done.has(step.id), follows: graph.followed(step.id).map((followed) => label.get(followed.id)),
    subtasks: subtasks.filter((subtask) => subtask.step === step.id).map((subtask) => subtask.label),
  })) };
};

// The account's folders in the order the web lists them, each by its name with the titles of the roadmaps in it, by title.
const listedFolders = (roadmaps) => browser.read((reader) => reader.inScope(RoadmapScopes.account, (scope) => {
  const title = new Map(roadmaps.map((roadmap) => [roadmap.tree, roadmap.title]));
  const folders = readFolders(scope.views.visible('drawn', Folder.type));
  const filed = scope.repository(Roadmap).all('drawn');
  return folders.listed().map((folder) => ({ name: folder.name,
    roadmaps: filed.filter((roadmap) => folders.readAs(roadmap.folder) === folder).map((roadmap) => title.get(String(roadmap.id.record))).sort() }));
}));

const stepsOf = async (tree) => new Map((await browser.read((reader) => reader.inScope(RoadmapScopes.tree(tree),
  (scope) => scope.repository(RoadmapStep).all('drawn')))).map((step) => [step.label, String(step.id.record)]));

const sail = [['Choose a sailing course', []], ['Name the boat parts', ['Choose a sailing course']], ['Rig the boat', ['Name the boat parts']],
  ['Read the wind', ['Name the boat parts']], ['Tie a bowline', ['Name the boat parts']], ['Leave the dock', ['Rig the boat', 'Read the wind']]];

const commands = {
  async plant({ title, done = [], public: open = false }) {
    const planted = await run(new CreateRoadmap(title, { steps: sail.map(([label]) => ({ key: label, label })),
      links: sail.flatMap(([label, follows]) => follows.map((from) => [from, label])) }));
    if (planted.kind !== 'committed') return { refused: planted.kind };
    const tree = String(planted.result.tree);
    for (const label of done) await run(Complete(tree, planted.result.steps[label]));
    if (open) await run(new SetVisibility(tree, 'public'));
    return { tree, steps: Object.fromEntries(Object.entries(planted.result.steps).map(([label, id]) => [label, String(id)])) };
  },

  async edit({ tree, ops }) {
    const refused = [];
    for (const op of ops) {
      const steps = await stepsOf(tree);
      const act = 'complete' in op ? Complete(tree, steps.get(op.complete))
        : 'rename' in op ? new ChangeStep(tree, steps.get(op.rename), { label: op.to })
          : 'delete' in op ? new DeleteStep(tree, steps.get(op.delete))
            : new CreateStep(tree, { label: op.add }, [steps.get(op.after)]);
      const outcome = await run(act);
      if (outcome.kind !== 'committed') refused.push(outcome.kind);
    }
    return { refused };
  },

  async 'delete-roadmap'({ tree }) {
    const outcome = await run(new DeleteRoadmap(tree));
    return { refused: outcome.kind === 'committed' ? [] : [outcome.kind] };
  },

  async 'make-folder'({ name, roadmap: tree }) {
    const made = await run(new CreateFolder(name));
    if (made.kind !== 'committed') return { refused: [made.kind] };

    const { folder } = made.result;
    const filed = await run(new FileRoadmap(tree, folder));
    return { folder, refused: filed.kind === 'committed' ? [] : [filed.kind] };
  },

  async read() {
    const roadmaps = [];
    for (const tree of await roadmapsOf()) roadmaps.push(await roadmap(tree));
    const { threads, messages, proposals } = await browser.read((reader) => reader.inScope(RoadmapScopes.account, (scope) => ({
      threads: scope.repository(CoachThread).all('drawn'),
      messages: scope.repository(CoachMessage).all('drawn'),
      proposals: scope.repository(CoachProposal).all('drawn'),
    })));
    return { roadmaps, folders: await listedFolders(roadmaps), threads: threads.map((thread) => ({ title: thread.title,
      messages: messages.filter((message) => String(message.threadId.record) === String(thread.id.record)).length })),
    proposals: proposals.map((proposal) => proposal.state) };
  },
};

if (!(command in commands)) {
  console.log(JSON.stringify({ error: 'unknown command' }));
  process.exit(2);
}
await browser.settle();
const answer = await commands[command](asked);
await browser.settle();
console.log(JSON.stringify({ ...answer, unsent: browser.unsent }));
process.exit(browser.unsent === 0 ? 0 : 1);
