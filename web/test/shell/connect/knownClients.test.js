import test from 'node:test';
import assert from 'node:assert/strict';
import { loadScreen } from '../../products/gym/harness.mjs';

test('a grant is a known client only under a whole name that client registers with, in any case; any other name is none', async () => {
  const { knownClientOf } = await loadScreen('shell/connect/knownClients.js');
  const names = ['Claude', 'claude', 'Claude Desktop', 'claude.ai', 'ChatGPT', 'chatgpt', 'Cursor', 'Visual Studio Code',
    'Visual Studio Code - Insiders', 'VS Code', 'VSCode', 'Claude Code', 'claude-code', 'Claude Code (windmill-gym)', 'Claude Code (my tools)',
    'Codex', 'Codex CLI', 'OpenAI Codex', 'codex-mcp-client', ' Cursor '];
  assert.deepEqual(names.map((name) => knownClientOf({ name })?.id), ['claude', 'claude', 'claude', 'claude', 'chatgpt', 'chatgpt',
    'cursor', 'vscode', 'vscode', 'vscode', 'vscode', 'claude-code', 'claude-code', 'claude-code', 'claude-code', 'codex', 'codex',
    'codex', 'codex', 'cursor']);
  const spoofs = ['Evil Claude Exfil', 'Not Claude', 'claudette', 'My cursor helper', 'Precursor', 'Encursory', 'Claude Code via Cursor',
    'Claude_Code', 'ClaudeCode', 'OpenAI', 'VSCodium', 'Code - OSS', 'GitHub Copilot', 'Windsurf', 'MCP Inspector', 'Claude Code ()',
    'Claude Code (a) (b)', '', null, undefined];
  assert.deepEqual(spoofs.map((name) => knownClientOf({ name })), spoofs.map(() => null));
  assert.equal(knownClientOf(null), null);
});
