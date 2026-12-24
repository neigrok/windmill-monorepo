import test from 'node:test';
import assert from 'node:assert/strict';
import { productsServed } from '../../../src/shell/connect/mcpServers.js';

// The backend's cases (OAuthTest.cpp), and the addresses a sign-in might name beside them.
test('a sign-in opens the product whose server it names, both by their bare origin, and none by any other address', () => {
  const opened = (backend, resources) => resources.map((resource) => [resource, productsServed(resource, backend).join(' and ')]);
  assert.deepEqual(opened('https://windmill.works', [
    'https://windmill.works/roadmap/mcp', 'https://windmill.works/gym/mcp', 'HTTPS://Windmill.WORKS/gym/mcp/', 'https://windmill.works/gym/mcp#part',
    'https://windmill.works', 'https://windmill.works/', 'https://windmill.works/mcp', 'https://windmill.works/gym', 'https://windmill.works/GYM/mcp',
    'https://windmill.works:443/gym/mcp', 'https://windmill.works/gym/mcp?a=1', 'https://windmill.works/journal/mcp', 'http://windmill.works/gym/mcp',
    'https://windmill.works.example/gym/mcp', 'https://example.com/https://windmill.works/gym/mcp', 'http://localhost:8088/gym/mcp', '/gym/mcp', '',
  ]), [
    ['https://windmill.works/roadmap/mcp', 'roadmap'], ['https://windmill.works/gym/mcp', 'gym'], ['HTTPS://Windmill.WORKS/gym/mcp/', 'gym'],
    ['https://windmill.works/gym/mcp#part', 'gym'], ['https://windmill.works', 'roadmap and gym'], ['https://windmill.works/', 'roadmap and gym'],
    ['https://windmill.works/mcp', ''], ['https://windmill.works/gym', ''], ['https://windmill.works/GYM/mcp', ''],
    ['https://windmill.works:443/gym/mcp', ''], ['https://windmill.works/gym/mcp?a=1', ''], ['https://windmill.works/journal/mcp', ''],
    ['http://windmill.works/gym/mcp', ''], ['https://windmill.works.example/gym/mcp', ''], ['https://example.com/https://windmill.works/gym/mcp', ''],
    ['http://localhost:8088/gym/mcp', ''], ['/gym/mcp', ''], ['', ''],
  ]);
  assert.deepEqual(opened('http://localhost:8088', ['http://localhost:8088/gym/mcp', 'http://localhost:8088', 'https://windmill.works/gym/mcp', 'http://localhost:9000/gym/mcp']),
    [['http://localhost:8088/gym/mcp', 'gym'], ['http://localhost:8088', 'roadmap and gym'], ['https://windmill.works/gym/mcp', ''], ['http://localhost:9000/gym/mcp', '']],
    'a local backend calls its servers by its own origin');
});
