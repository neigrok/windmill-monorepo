import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { checkShellMarkers } from '../../scripts/check-shell-markers.mjs';

// The sources Vite copies into dist/ as they are: what passes here is what the release's check reads.
const index = readFileSync(new URL('../../index.html', import.meta.url), 'utf8');
const gallery = readFileSync(new URL('../../public/gallery.html', import.meta.url), 'utf8');

test('the shells the roadmap service fills hold each of their markers once, the start before the end', () => {
  assert.doesNotThrow(() => checkShellMarkers('index.html', index));
  assert.doesNotThrow(() => checkShellMarkers('gallery.html', gallery));
});

test('a shell that lost a marker, holds one twice or holds them out of order is refused naming the file and the marker', () => {
  assert.throws(() => checkShellMarkers('index.html', index.replace('<!-- meta:unfurl:end -->', '')), {
    message: 'dist/index.html holds <!-- meta:unfurl:end --> 0 times, not once — the roadmap service splices that page between <!-- meta:unfurl:start --> and <!-- meta:unfurl:end -->',
  });
  assert.throws(() => checkShellMarkers('gallery.html', gallery.replace('<!-- wall:cards:start -->', '<!-- wall:cards:start --><!-- wall:cards:start -->')), {
    message: 'dist/gallery.html holds <!-- wall:cards:start --> 2 times, not once — the roadmap service splices that page between <!-- wall:cards:start --> and <!-- wall:cards:end -->',
  });
  const reversed = gallery.replace('<!-- wall:cards:start -->', '<!-- swap -->').replace('<!-- wall:cards:end -->', '<!-- wall:cards:start -->').replace('<!-- swap -->', '<!-- wall:cards:end -->');
  assert.throws(() => checkShellMarkers('gallery.html', reversed), {
    message: 'dist/gallery.html holds <!-- wall:cards:end --> before <!-- wall:cards:start --> — the roadmap service splices that page between them, in that order',
  });
});
