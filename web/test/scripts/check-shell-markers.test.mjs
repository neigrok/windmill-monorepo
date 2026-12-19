import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import test from 'node:test';
import { checkShellMarkers, shippedDir } from '../../scripts/check-shell-markers.mjs';

// The sources Vite copies into dist/ as they are: what passes here is what the release's check reads.
const index = readFileSync(new URL('../../index.html', import.meta.url), 'utf8');
const gallery = readFileSync(new URL('../../public/gallery.html', import.meta.url), 'utf8');

// What the check says of a dist of its own holding the two shells given: its line, or the refusal it throws.
function check(indexShell, galleryShell) {
  const dir = mkdtempSync(join(tmpdir(), 'check-shell-markers-'));
  writeFileSync(join(dir, 'index.html'), indexShell);
  writeFileSync(join(dir, 'gallery.html'), galleryShell);
  try {
    return { dir, said: checkShellMarkers(dir) };
  } catch (refusal) {
    return { dir, said: refusal.message };
  } finally {
    rmSync(dir, { recursive: true });
  }
}

test('the shells the roadmap service fills hold each of their markers once, the start before the end, in every path the check names', () => {
  const { dir, said } = check(index, gallery);

  assert.equal(said, `check-shell-markers: ${dir}/index.html and ${dir}/gallery.html each hold their markers once, start before end`);
});

test('a shell that lost a marker, holds one twice or holds them out of order is refused naming the path it was read from and the marker', () => {
  const lost = check(index.replace('<!-- meta:unfurl:end -->', ''), gallery);
  const doubled = check(index, gallery.replace('<!-- wall:cards:start -->', '<!-- wall:cards:start --><!-- wall:cards:start -->'));
  const reversed = check(
    index,
    gallery.replace('<!-- wall:cards:start -->', '<!-- swap -->').replace('<!-- wall:cards:end -->', '<!-- wall:cards:start -->').replace('<!-- swap -->', '<!-- wall:cards:end -->'),
  );

  assert.deepEqual(
    [lost.said, doubled.said, reversed.said],
    [
      `${lost.dir}/index.html holds <!-- meta:unfurl:end --> 0 times, not once — the roadmap service splices that page between <!-- meta:unfurl:start --> and <!-- meta:unfurl:end -->`,
      `${doubled.dir}/gallery.html holds <!-- wall:cards:start --> 2 times, not once — the roadmap service splices that page between <!-- wall:cards:start --> and <!-- wall:cards:end -->`,
      `${reversed.dir}/gallery.html holds <!-- wall:cards:end --> before <!-- wall:cards:start --> — the roadmap service splices that page between them, in that order`,
    ],
  );
});

test('the CLI checks the dist/ the release ships, beside the scripts, named from where it runs', () => {
  const web = dirname(fileURLToPath(new URL('../../package.json', import.meta.url)));

  assert.deepEqual([shippedDir(web), shippedDir(join(web, '..')), shippedDir(join(web, 'dist'))], ['dist', 'web/dist', '']);
});
