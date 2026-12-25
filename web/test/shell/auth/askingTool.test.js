import test from 'node:test';
import assert from 'node:assert/strict';

import { askingTool, returnRegistered } from '../../../src/shell/auth/askingTool.js';

function names(redirectUris) {
  return redirectUris.map((uri) => askingTool(uri).name);
}

test('Claude and ChatGPT are named only for the addresses they document', () => {
  assert.deepEqual(names([
    'https://claude.ai/api/mcp/auth_callback',
    'https://chatgpt.com/connector_platform_oauth_redirect',
    'https://chatgpt.com/connector/oauth/abc_123-XYZ',
  ]), ['Claude', 'ChatGPT', 'ChatGPT']);
});

test('any other address is named by its host, however close it looks', () => {
  assert.deepEqual(names([
    'https://tools.example.com/callback',
    'https://claude.ai.example.com/api/mcp/auth_callback',
    'https://claude.ai@example.com/api/mcp/auth_callback',
    'https://claude.ai:8443/api/mcp/auth_callback',
    'https://claude.ai/api/mcp/auth_callback?next=https://example.com',
    'https://chatgpt.com/connector/oauth/abc/../../../share',
    'https://xn--clude-vqa.example.com/callback',
  ]), [
    'tools.example.com',
    'claude.ai.example.com',
    'example.com',
    'claude.ai:8443',
    'claude.ai',
    'chatgpt.com',
    'xn--clude-vqa.example.com',
  ]);
});

test('only a loopback address over http is a tool on this computer', () => {
  const local = [
    'http://localhost:3118/callback',
    'http://127.0.0.1:33418/',
    'http://[::1]:4000/callback',
    'http://localhost.example.com/callback',
    'https://localhost/callback',
  ].map((uri) => askingTool(uri).onThisComputer);

  assert.deepEqual(local, [true, true, true, false, false]);
});

test('a sign-in returns to an address its tool registered, on any port for a tool on this computer and on its own for any other', () => {
  const registered = ['http://localhost:3118/callback', 'https://tools.example.com/callback'];
  const returns = [
    'http://localhost:3118/callback',
    'http://localhost:51000/callback',
    'https://tools.example.com/callback',
    'http://localhost:51000/other',
    'http://127.0.0.1:3118/callback',
    'https://localhost:3118/callback',
    'https://tools.example.com:8443/callback',
    'https://tools.example.com/callback/more',
    'https://tools.example.com@evil.example/callback',
    'not an address',
  ].map((uri) => returnRegistered(registered, uri));

  assert.deepEqual(returns, [true, true, true, false, false, false, false, false, false, false]);
});

test('an address that cannot be read names nobody', () => {
  assert.equal(askingTool('not an address'), null);
  assert.equal(askingTool(''), null);
});
