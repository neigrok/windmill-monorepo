// What the server alone holds of a tree, read over HTTP, per treeId: the marks of someone else's roadmap and the
// subtrees' counts (`/progress`), and the activity feed.

import { Opening } from '../model/Opening.js';
import { ProgressLattice } from '../model/ProgressMarks.js';
import { ROADMAP_API_BASE } from '../../../shell/apiBase.js';
import { BoundaryFailure, reportInvalidProgressMark, pageWatching, reportRoadmapFailure } from '../reportFailure.js';

export class HttpTreeRepository {
  // An owner naming `operation` reports every read under it; else each read reports under its own.
  constructor({ baseUrl = ROADMAP_API_BASE, treeId, operation = null, reportFailure = reportRoadmapFailure } = {}) {
    if (!treeId) throw new Error('HttpTreeRepository requires a treeId — there is no default roadmap');
    this.baseUrl = baseUrl;
    this.treeId = treeId;
    this.operation = operation;
    this.reportFailure = reportFailure;
  }

  // One read's parsed answer, null when a 2xx is not JSON; anything else throws, reporting `operation` for a server failure or a loss someone was waiting on.
  async answer(reading, path, { operation, signal }) {
    let response;
    try {
      response = await fetch(`${this.baseUrl}/v1/trees/${this.treeId}${path}`, { credentials: 'include', signal });
    } catch (error) {
      const wanted = error?.name !== 'AbortError' && !signal?.aborted;
      if (wanted && pageWatching()) this.reportFailure(operation);
      throw error;
    }
    // A tree whose pointers the server could not follow says so, and reports as that unless this repository's owner names its own operation.
    if (response.status >= 500) {
      const code = (await response.json().catch(() => null))?.code;
      this.reportFailure(this.operation ?? (code === 'opens-unavailable' ? 'roadmap-opens-load' : operation));
    }
    if (!response.ok) throw new Error(`${reading} ${this.treeId}: HTTP ${response.status}`);
    return response.json().catch(() => null);
  }

  // The owner's marks on a share, else the document's seeds, and what the server says each subtree the steps own has come
  // to (`subtrees`, by step; none where it says nothing). Marks that can't be read throw rather than open on a false count.
  async loadProgress(treeData, { signal } = {}) {
    const operation = this.operation ?? 'roadmap-progress-load';
    const body = await this.answer('loadProgress', '/progress', { operation, signal }).catch((error) => {
      throw new BoundaryFailure(`loadProgress ${this.treeId}`, { cause: error });
    });
    if (body === null) {
      this.reportFailure(operation);
      throw new BoundaryFailure(`loadProgress ${this.treeId}: the answer is not JSON`);
    }
    const subtrees = new Map((Array.isArray(body?.subtrees) ? body.subtrees : []).flatMap((row) => {
      if (typeof row?.node !== 'string' || typeof row.tree !== 'string') return [];
      const state = row.total > 0 && row.done === row.total ? 'complete' : 'open';
      return [[row.node, Opening.owned({ id: row.tree, done: row.done, total: row.total, state })]];
    }));
    if (body?.marks?.length) {
      const lattice = new ProgressLattice();
      lattice.join(body, () => reportInvalidProgressMark(this.reportFailure));
      return { ...lattice.overlay(), server: true, subtrees };
    }
    return {
      completed: new Set(treeData.nodes.filter((node) => node.status === 'complete').map((node) => node.id)),
      completedAt: {},  // an authored seed status carries no instant
      server: false,
      subtrees,
    };
  }

  // `since` is a seq cursor; 0 is the whole tail, capped at `limit`. A failed read costs the feed, never the room.
  async loadActivity({ since = 0, limit = 200, signal } = {}) {
    const operation = this.operation ?? 'roadmap-activity-load';
    const body = await this.answer('loadActivity', `/activity?since=${since}&limit=${limit}`, { operation, signal }).catch(() => ({}));
    if (body === null) this.reportFailure(operation);
    return body?.events ?? [];
  }
}
