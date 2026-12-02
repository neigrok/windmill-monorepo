// The host of Roadmap Coach's proposal parts for their browser tests: the real Graph scene, the real Board, the card, the
// review bar and the review sheet over the boards' fixture, Learn to sail with three done, and the proposals the domain
// reviews of it. The host wires what the room does: Review turns the preview on, Exit and a decision turn it off, and every
// callback a part fires is logged in `window.calls`.
//   ?stage=graph|board  the room's side at the docked width, the card in the panel beside it (boards 07.1, 07.2)
//   ?stage=page         the card full width, its review a bottom sheet (boards 08.1, 08.2)
//   ?stage=cards        decided cards in the panel (boards 10.2, 10.3)
//   &proposal=three|four|tidy|stale  &theme=dark|light  &reviewing  &outcome=…  &refused=…

import { fileURLToPath } from 'node:url';
import { dirname, resolve } from 'node:path';
import { chromium } from 'playwright';
import { createServer, transformWithEsbuild } from 'vite';
import { beacon, learnToSailNodes } from '../../browserFixture.js';
import { DONE, TREE, proposals } from './fixtures.js';
import { catalogImports } from '../../../../../scripts/catalogs.js';

const root = fileURLToPath(new URL('../../../../../', import.meta.url));

const entry = `
import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { SkillTree } from '/src/products/roadmap/model/SkillTree.js';
import { domainReading } from '/src/products/roadmap/model/domainReads.js';
import { layoutTree, loadLayoutEngine } from '/src/products/roadmap/layout/index.js';
import { SkillTreeScene } from '/src/products/roadmap/scene/SkillTreeScene.js';
import BoardView from '/src/products/roadmap/board/BoardView.jsx';
import { ProposalPreview } from '/src/products/roadmap/coach/proposal/ProposalPreview.js';
import { ProposalCard } from '/src/products/roadmap/coach/proposal/ProposalCard.jsx';
import { ReviewBar, ReviewSheet } from '/src/products/roadmap/coach/proposal/Review.jsx';
import '/src/styles/global.css';
import '/src/products/roadmap/skilltree.css';

const params = new URLSearchParams(location.search);
document.documentElement.dataset.theme = params.get('theme') ?? 'dark';
document.documentElement.dataset.brand = 'roadmap';
const stage = params.get('stage') ?? 'graph';
const proposals = ${JSON.stringify(proposals)};
const proposal = proposals[params.get('proposal') ?? 'three'];
const tree = new SkillTree({ id: ${JSON.stringify(TREE)}, title: 'Learn to sail', nodes: ${JSON.stringify(learnToSailNodes)} });
const completed = new Set(${JSON.stringify(DONE)});
const completedAt = Object.fromEntries(${JSON.stringify(DONE)}.map((id, at) => [id, 100 + at]));
const engine = await loadLayoutEngine('bubble');
const preview = new ProposalPreview({ review: proposal.review, tree, completed, engine });
const said = { title: tree.title, rows: proposal.rows, after: proposal.review?.after ?? null };
Object.assign(window, { calls: [], events: [], preview, tree });

function Graph({ reviewing }) {
  const canvas = useRef(null);
  useLayoutEffect(() => {
    const states = domainReading(tree, { completed }).states;
    const scene = new SkillTreeScene(canvas.current, {
      onNodeActivate: (id) => window.calls.push(['activate', id]),
      onNodePick: (id) => window.calls.push(['pick', id]),
      onEdgePick: (edge) => window.calls.push(['edge', edge && [edge.from, edge.to]]),
      onCreateChild: (id) => window.calls.push(['create', id]),
    });
    scene.setViewportInsets({ top: 24, right: 24, bottom: 72, left: 24 });
    scene.suppressArrival();
    window.resting = tree.toRenderModel(layoutTree(engine, tree).positions, states);
    scene.setModel(window.resting);
    scene.applyStates(states);
    scene.start();
    window.scene = scene;
    return () => scene.dispose();
  }, []);
  useEffect(() => {
    if (reviewing) window.scene.showPreview(preview.scene);
    else window.scene.clearPreview();
  }, [reviewing]);
  return <div className="st-root" style={{ position: 'absolute' }}><canvas ref={canvas} className="st-canvas" /></div>;
}

function Board({ reviewing }) {
  const drawn = reviewing ? preview.board : { tree, completed, marks: null };
  return (
    <div className="st-root" style={{ position: 'absolute' }}>
      <div className="st-view-layer st-view-layer--board is-active">
        <BoardView tree={drawn.tree} completed={drawn.completed} completedAt={completedAt} preview={drawn.marks} active editable
          breakpoint={params.get('band') ?? 'desktop'} selectedId={null} selectionOpen={params.get('band') === 'phone'} legend={[]}
          onSelect={(id) => window.calls.push(['open', id])} onComplete={(id) => { window.calls.push(['complete', id]); return true; }}
          onDelete={(ids) => window.calls.push(['delete', ids])} onRecolor={() => {}} onQuery={() => {}} topInset={24} />
      </div>
    </div>
  );
}

function Host() {
  const [reviewing, setReviewing] = useState(params.has('reviewing'));
  const [outcome, setOutcome] = useState(params.get('outcome'));
  const call = (name, then) => () => { window.calls.push([name]); then?.(); };
  const decided = (to) => () => { setReviewing(false); setOutcome(to); };
  const facts = { ...said, outcome, refused: params.get('refused'), deleted: params.has('deleted') ? [{ id: 'gone', label: 'Reef the sail', added: false }] : [] };
  const card = (
    <ProposalCard title={said.title} rows={said.rows} after={said.after} preview={preview} outcome={outcome} reviewing={reviewing} docked={stage !== 'page'}
      onReject={call('reject', decided('rejected'))} onReview={call('review', () => setReviewing(true))} onExit={call('exit', () => setReviewing(false))} />
  );
  if (stage === 'page') return (
    <main style={{ boxSizing: 'border-box', minHeight: '100vh', padding: 16, display: 'flex', flexDirection: 'column', justifyContent: 'flex-end', background: 'var(--surface-canvas)' }}>
      {card}
      {reviewing && <ReviewSheet {...facts} preview={preview} onReject={call('reject', decided('rejected'))} onApply={call('apply', decided('applied'))} onClose={call('close', () => setReviewing(false))} />}
    </main>
  );
  if (stage === 'cards') return (
    <aside style={{ boxSizing: 'border-box', width: 416, minHeight: '100vh', padding: 20, display: 'flex', flexDirection: 'column', gap: 8, justifyContent: 'flex-end', background: 'var(--surface-canvas)' }}>
      {(params.get('outcomes') ?? 'applied,undone,rejected,stale,replaced').split(',').map((each) => (
        <ProposalCard key={each} title={said.title} rows={said.rows} after={said.after} preview={preview} outcome={each} docked />
      ))}
    </aside>
  );
  return (
    <div style={{ position: 'fixed', inset: 0, background: 'var(--surface-canvas)' }}>
      <div style={{ position: 'absolute', inset: '0 416px 0 0' }}>
        {stage === 'board' ? <Board reviewing={reviewing} /> : <Graph reviewing={reviewing} />}
        {reviewing && (
          <div style={{ position: 'absolute', left: 0, right: 0, bottom: 8, display: 'flex', justifyContent: 'center', zIndex: 30 }}>
            <ReviewBar {...facts} onReject={call('reject', decided('rejected'))} onApply={call('apply', decided('applied'))} onExit={call('exit', () => setReviewing(false))} />
          </div>
        )}
      </div>
      <aside style={{ boxSizing: 'border-box', position: 'absolute', top: 0, right: 0, bottom: 0, width: 416, padding: 20, display: 'flex', flexDirection: 'column', justifyContent: 'flex-end', borderLeft: '1px solid var(--border-subtle)', background: 'var(--surface-canvas)' }}>
        {card}
      </aside>
    </div>
  );
}
createRoot(document.getElementById('root')).render(<Host />);
window.mounted = true;
`;

// A Vite server for the host's page and one headless Chromium; `stop()` ends both.
export async function startProposalHost(name) {
  const server = await createServer({ configFile: false, root, cacheDir: `${root}/node_modules/.vite-${name}`,
    plugins: [catalogImports(), { name: 'proposal-host', enforce: 'pre',
      resolveId(id, importer) {
        if (id === '/proposal-host-entry.jsx') return '\0proposal-host-entry.jsx';
        const file = id.startsWith('.') && importer ? resolve(dirname(importer), id) : id;
        if (file.endsWith('/telemetry/beacon.js')) return '\0proposal-host-events';
      },
      async load(id) {
        if (id === '\0proposal-host-entry.jsx') return (await transformWithEsbuild(entry, 'proposal-host-entry.jsx', { jsx: 'transform' })).code;
        if (id === '\0proposal-host-events') return beacon;
      },
      configureServer(served) {
        served.middlewares.use('/proposal-host', (_request, response) => {
          response.setHeader('Content-Type', 'text/html');
          response.end('<!doctype html><meta name="viewport" content="width=device-width, initial-scale=1"><div id="root"></div><script type="module" src="/proposal-host-entry.jsx"></script>');
        });
      },
    }], server: { host: '127.0.0.1', port: 0 } });
  await server.listen(0);
  // SwiftShader draws the Graph's WebGL scene where headless Chromium has no GPU.
  const browser = await chromium.launch({ headless: true, args: ['--use-angle=swiftshader', '--enable-unsafe-swiftshader', '--ignore-gpu-blocklist'] });
  return {
    origin: `http://127.0.0.1:${server.httpServer.address().port}`,
    browser,
    // A page of the host at a board's size, once its parts stand and, on the Graph, once its picture has settled with
    // its captions. Motion is reduced, so a preview stands at once however slowly the machine paints.
    async open(query, { width = 1440, height = 960 } = {}) {
      const page = await browser.newPage({ viewport: { width, height }, reducedMotion: 'reduce' });
      await page.goto(`${this.origin}/proposal-host?${query}`);
      await page.waitForFunction(() => window.mounted === true, null, { polling: 20, timeout: 30000 });
      if (new URLSearchParams(query).get('stage') === 'graph' || !query.includes('stage=')) await this.settled(page);
      return page;
    },
    settled(page) {
      return page.waitForFunction(() => {
        const captions = [...document.querySelectorAll('.st-label--shown')];
        return window.scene && !window.scene.settle && captions.length > 0 && captions.every((caption) => getComputedStyle(caption).opacity === '1');
      }, null, { polling: 50, timeout: 30000 });
    },
    async stop() { await browser.close(); await server.close(); },
  };
}
