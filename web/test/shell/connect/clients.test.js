import test from 'node:test';
import assert from 'node:assert/strict';
import { loadScreen } from '../../products/gym/harness.mjs';

test('every client\'s action and install link carries the chosen server\'s name and public address and nothing else', async () => {
  const { clientsFor } = await loadScreen('shell/connect/clients.js');
  const { MCP_SERVERS } = await loadScreen('shell/connect/mcpServers.js');
  const actions = (server) => clientsFor(server).map(({ id, action }) => [id, action.kind, action.text ?? action.href]);
  assert.deepEqual(MCP_SERVERS.map((server) => [server.product, actions(server)]), [
    ['roadmap', [
      ['claude', 'copy', 'https://windmill.works/roadmap/mcp'],
      ['chatgpt', 'copy', 'https://windmill.works/roadmap/mcp'],
      ['cursor', 'install', 'cursor://anysphere.cursor-deeplink/mcp/install?name=windmill-roadmap&config=eyJ1cmwiOiJodHRwczovL3dpbmRtaWxsLndvcmtzL3JvYWRtYXAvbWNwIn0%3D'],
      ['vscode', 'install', 'vscode:mcp/install?%7B%22name%22%3A%22windmill-roadmap%22%2C%22type%22%3A%22http%22%2C%22url%22%3A%22https%3A%2F%2Fwindmill.works%2Froadmap%2Fmcp%22%7D'],
      ['claude-code', 'copy', 'claude mcp add --transport http windmill-roadmap https://windmill.works/roadmap/mcp'],
      ['codex', 'copy', 'codex mcp add windmill-roadmap --url https://windmill.works/roadmap/mcp'],
      ['other', 'copy', 'https://windmill.works/roadmap/mcp'],
    ]],
    ['gym', [
      ['claude', 'copy', 'https://windmill.works/gym/mcp'],
      ['chatgpt', 'copy', 'https://windmill.works/gym/mcp'],
      ['cursor', 'install', 'cursor://anysphere.cursor-deeplink/mcp/install?name=windmill-gym&config=eyJ1cmwiOiJodHRwczovL3dpbmRtaWxsLndvcmtzL2d5bS9tY3AifQ%3D%3D'],
      ['vscode', 'install', 'vscode:mcp/install?%7B%22name%22%3A%22windmill-gym%22%2C%22type%22%3A%22http%22%2C%22url%22%3A%22https%3A%2F%2Fwindmill.works%2Fgym%2Fmcp%22%7D'],
      ['claude-code', 'copy', 'claude mcp add --transport http windmill-gym https://windmill.works/gym/mcp'],
      ['codex', 'copy', 'codex mcp add windmill-gym --url https://windmill.works/gym/mcp'],
      ['other', 'copy', 'https://windmill.works/gym/mcp'],
    ]],
  ]);
  const [, , cursor, vscode] = clientsFor(MCP_SERVERS[1]);
  assert.deepEqual(JSON.parse(atob(new URL(cursor.action.href).searchParams.get('config'))), { url: 'https://windmill.works/gym/mcp' });
  assert.deepEqual(JSON.parse(decodeURIComponent(vscode.action.href.slice('vscode:mcp/install?'.length))),
    { name: 'windmill-gym', type: 'http', url: 'https://windmill.works/gym/mcp' });
});
