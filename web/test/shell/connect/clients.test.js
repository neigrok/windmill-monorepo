import test from 'node:test';
import assert from 'node:assert/strict';
import { loadScreen } from '../../products/gym/harness.mjs';

test('a connected tool is the client its registered name says, the most specific first, and any other is Other', async () => {
  const { clientOfGrant } = await loadScreen('shell/connect/clients.js');
  const names = ['Claude', 'claude.ai', 'Claude Desktop', 'ChatGPT', 'OpenAI', 'Cursor', 'Visual Studio Code', 'VS Code',
    'Claude Code', 'claude-code', 'Codex', 'OpenAI Codex', 'codex-mcp-client', 'Windsurf', '', undefined];
  assert.deepEqual(names.map((name) => clientOfGrant({ name }).id), ['claude', 'claude', 'claude', 'chatgpt', 'chatgpt', 'cursor',
    'vscode', 'vscode', 'claude-code', 'claude-code', 'codex', 'codex', 'codex', 'other', 'other', 'other']);
});

test('every client\'s action and install link carries the public server address and nothing else', async () => {
  const { CLIENTS } = await loadScreen('shell/connect/clients.js');
  assert.deepEqual(CLIENTS.map(({ id, action }) => [id, action.kind, action.text ?? action.href]), [
    ['claude', 'copy', 'https://windmill.works/mcp'],
    ['chatgpt', 'copy', 'https://windmill.works/mcp'],
    ['cursor', 'install', 'cursor://anysphere.cursor-deeplink/mcp/install?name=windmill&config=eyJ1cmwiOiJodHRwczovL3dpbmRtaWxsLndvcmtzL21jcCJ9'],
    ['vscode', 'install', 'vscode:mcp/install?%7B%22name%22%3A%22windmill%22%2C%22type%22%3A%22http%22%2C%22url%22%3A%22https%3A%2F%2Fwindmill.works%2Fmcp%22%7D'],
    ['claude-code', 'copy', 'claude mcp add --transport http windmill https://windmill.works/mcp'],
    ['codex', 'copy', 'codex mcp add windmill --url https://windmill.works/mcp'],
    ['other', 'copy', 'https://windmill.works/mcp'],
  ]);
  const cursor = new URL(CLIENTS[2].action.href);
  assert.deepEqual(JSON.parse(atob(cursor.searchParams.get('config'))), { url: 'https://windmill.works/mcp' });
  assert.deepEqual(JSON.parse(decodeURIComponent(CLIENTS[3].action.href.slice('vscode:mcp/install?'.length))),
    { name: 'windmill', type: 'http', url: 'https://windmill.works/mcp' });
});
