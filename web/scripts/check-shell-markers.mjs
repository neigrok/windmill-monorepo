// The shells the roadmap service (services/roadmap) fills as it serves /t/:id and /gallery out of the deployed dist,
// each with the pair of comments it splices between. The service refuses to start on a shell that lacks them, and one
// deployed under it goes out bare, with a fault reported on every ask: so the release that ships them checks them first.
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

export const SHELL_MARKERS = {
  'index.html': ['<!-- meta:unfurl:start -->', '<!-- meta:unfurl:end -->'],
  'gallery.html': ['<!-- wall:cards:start -->', '<!-- wall:cards:end -->'],
};

// Throws, naming the file and the marker, unless the shell holds each of its markers once and the start before the end.
export function checkShellMarkers(file, html) {
  const [start, end] = SHELL_MARKERS[file];
  for (const marker of [start, end]) {
    const held = html.split(marker).length - 1;
    if (held !== 1) {
      throw new Error(`dist/${file} holds ${marker} ${held} times, not once — the roadmap service splices that page between ${start} and ${end}`);
    }
  }
  if (html.indexOf(end) < html.indexOf(start)) {
    throw new Error(`dist/${file} holds ${end} before ${start} — the roadmap service splices that page between them, in that order`);
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const files = Object.keys(SHELL_MARKERS);
  for (const file of files) checkShellMarkers(file, readFileSync(new URL(`../dist/${file}`, import.meta.url), 'utf8'));
  console.log(`check-shell-markers: ${files.map((file) => `dist/${file}`).join(' and ')} each hold their markers once, start before end`);
}
