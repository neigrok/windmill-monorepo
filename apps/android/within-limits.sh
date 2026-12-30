#!/usr/bin/env bash
# Runs a build, and lets no JVM of its tests run for longer than ten minutes: such a one has its threads written down
# twice, which names the test it stands in, and is ended. Gradle fails its task then. For GitHub's machines alone, since
# the pgrep of macOS knows no ages.
set -euo pipefail

LONGEST_SECONDS=600

end_what_stands() {
  while sleep 10; do
    for jvm in $(pgrep --older "$LONGEST_SECONDS" -f 'Gradle Test Executor'); do
      echo "within-limits.sh: the test JVM $jvm has run for more than $LONGEST_SECONDS s. Its threads, twice, and it is ended:"
      timeout 30 jstack -l "$jvm" || true
      sleep 5
      timeout 30 jstack -l "$jvm" || true
      kill -KILL "$jvm" || true
    done
  done
}

end_what_stands &
watch=$!
trap 'kill "$watch"' EXIT

"$@"
