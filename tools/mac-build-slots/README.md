# Mac build slots

Every agent session shares one Mac, and each build tool takes every core it finds. The Mac has two build slots, and a build
gets four workers in its slot, so three of its eleven cores stay free for the person using it.

`install.sh` puts a wrapper named `cargo`, `cmake`, `swift`, `xcodebuild` and `xcrun` before the real tools on `PATH`. Run it
again after a change here: it installs a copy, so a branch switch in the checkout cannot break anybody's build.

| Command | What happens |
|---|---|
| `cargo test`, `cmake --build`, `swift build`, `xcodebuild archive` and the like | waits for a slot, first come, first served, then runs with at most four workers |
| `cargo fmt`, `xcodebuild -version`, `xcrun simctl` | runs at once |
| `cargo run` | runs at once with at most four workers: it may start a server that stays up for days |
| `xcodebuild test-without-building` | runs at once: it compiles nothing, and simulators have queues of their own |
| `build-slot npm test` | runs any other heavy command in a slot |
| `build-slot --waits` | shows how long each kind of build waited over the last seven days |

- A build started inside a slot, such as a script's own `cargo test`, uses that slot.
- `perl -e 'alarm shift; exec @ARGV' 300 cargo test` limits the work to 300 seconds. The limit stands still during the wait.
- A slot is a kernel lock on a file in `~/.local/state/build-slots`. It frees itself when the wrapper ends, however it ends.
- If the lock cannot be taken at all, the build runs without a slot and says so.

Remove it with `rm ~/.local/bin/{build-slot,cargo,cmake,swift,xcodebuild,xcrun}`.
