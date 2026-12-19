import { AuthError } from '../../../shell/auth/AuthClient.js';
import { ROADMAP_API_BASE } from '../../../shell/apiBase.js';

// Forks a shared roadmap → { treeId }. The server mints the id; progress starts cleared. `requestId` names the fork:
// sent again with it — after a lost answer, or a copy the server cut short — the call answers the same copy.
export async function forkTree(sourceId, requestId = crypto.randomUUID()) {
  let response;
  try {
    response = await fetch(`${ROADMAP_API_BASE}/v1/trees/${sourceId}/fork`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ requestId }),
      credentials: 'include',
    });
  } catch {
    throw new AuthError('Network request failed', { code: 'unreachable', status: 0 });
  }
  if (response.ok) {
    const body = await response.json();
    return { treeId: body.data.id };
  }
  if (response.status === 401) throw new AuthError('Sign in to fork', { code: 'unauthenticated', status: 401 });
  const body = await response.json().catch(() => ({}));
  throw new AuthError('Could not fork the roadmap', { code: body.code, said: typeof body.error === 'string' ? body.error : undefined, status: response.status });
}
