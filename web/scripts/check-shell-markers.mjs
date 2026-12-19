// The shells the roadmap service (services/roadmap) fills as it serves /t/:id and /gallery out of the deployed dist,
// each with the pair of comments it splices between. The service refuses to start on a shell that lacks them, and one
// deployed under it goes out bare, with a fault reported on every ask: so the release that ships them checks them first.
import { readFileSync } from 'node:fs';
import { join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

export const SHELL_MARKERS = {
  'index.html': ['<!-- meta:unfurl:start -->', '<!-- meta:unfurl:end -->'],
  'gallery.html': ['<!-- wall:cards:start -->', '<!-- wall:cards:end -->'],
};

// Reads each shell out of `dir` and throws, naming the path it read and the marker, unless the shell holds each of its
// markers once and the start before the end. Answers the line that names every path it read.
export function checkShellMarkers(dir) {
  const paths = [];
  for (const [file, [start, end]] of Object.entries(SHELL_MARKERS)) {
    const path = join(dir, file);
    const html = readFileSync(path, 'utf8');
    for (const marker of [start, end]) {
      const held = html.split(marker).length - 1;
      if (held !== 1) {
        throw new Error(`${path} holds ${marker} ${held} times, not once — the roadmap service splices that page between ${start} and ${end}`);
      }
    }
    if (html.indexOf(end) < html.indexOf(start)) {
      throw new Error(`${path} holds ${end} before ${start} — the roadmap service splices that page between them, in that order`);
    }
    paths.push(path);
  }
  return `check-shell-markers: ${paths.join(' and ')} each hold their markers once, start before end`;
}

// The folder the release ships, beside these scripts, named from `cwd`: what the CLI checks and its line names.
export function shippedDir(cwd) {
  return relative(cwd, fileURLToPath(new URL('../dist', import.meta.url)));
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  console.log(checkShellMarkers(shippedDir(process.cwd())));
}
