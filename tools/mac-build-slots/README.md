# Mac build slots

Every agent session shares one Mac, and each build tool takes every core it finds. The Mac has three build slots, and a build
gets three workers in its slot, so two of its eleven cores stay free for the person using it. Memory is what runs out first: go
back to two slots when the Mac swaps.

`install.sh` puts a wrapper named `cargo`, `cmake`, `swift`, `xcodebuild` and `xcrun` before the real tools on `PATH`. Run it
again after a change here: it installs a copy, so a branch switch in the checkout cannot break anybody's build.

| Command | What happens |
|---|---|
| `cargo test`, `cmake --build`, `swift build`, `xcodebuild archive` and the like | waits for a slot, first come, first served, then runs with at most three workers |
| `cargo fmt`, `xcodebuild -version`, `xcrun simctl` | runs at once |
| `cargo run` | runs at once with at most three workers: it may start a server that stays up for days |
| `xcodebuild test-without-building` | runs at once: it compiles nothing, and simulators have queues of their own |
| `build-slot ./gradlew …` | waits for any other Gradle build to end, since two fill the memory, then for a slot |
| `build-slot npm test` | runs any other heavy command in a slot |
| `build-slot --waits` | shows how long each kind of build waited over the last seven days |

- A build started inside a slot, such as a script's own `cargo test`, uses that slot.
- `perl -e 'alarm shift; exec @ARGV' 300 cargo test` limits the work to 300 seconds. The limit stands still during the wait.
- A slot is a kernel lock on a file in `~/.local/state/build-slots`. It frees itself when the wrapper ends, however it ends.
- If the lock cannot be taken at all, the build runs without a slot and says so.

## The build Mac

iOS builds and simulators run on a second Mac, because one simulator's start slows every session on the first. `build-mac` sends
the worktree there as it is, uncommitted files included, and leaves the branch and the index alone. Jobs run there one at a time,
first come, first served. Somebody uses that Mac now and then, so a build takes every core at a low priority.

| Command | What happens there |
|---|---|
| `build-mac build` | builds the app's tests, then checks its warnings |
| `build-mac unit [WindmillTests/Suite …]` | builds, then runs the unit tests, all or the named suites |
| `build-mac ui WindmillUITests/Class[/method] …` | builds, then runs the named UI tests |
| `build-mac smoke` | builds, then runs the pull request's UI tests |
| `build-mac run <command …>` | runs a command in this folder's copy; it finds `DERIVED_DATA`, `SOURCE_PACKAGES` and `BUILD_MAC_OUT` |
| `build-mac --waits` | shows how long jobs waited over the last seven days |

- A test lane builds first, so it never tests old code. Files that have not changed since the last build are not built again.
- Logs and `.xcresult` bundles come back to `build-mac-out/<lane>/` at the root of the worktree, which Git ignores.
- A job ends when the command that asked for it ends, and after two hours at most. An `alarm` counts the work, not the wait.
- A Mac that cannot be reached, asleep or away from home, is refused at once with exit code 75. Run the job on the first Mac then.

Each worktree keeps its own checkout and build over there, in `~/windmill`, until it goes unused for two weeks. The packages and
one prepared simulator are shared. The simulator stays up between jobs, because its first start costs about twelve minutes.

A new build Mac needs:

- an SSH host named `build-mac` in `~/.ssh/config` here, for a standard user that stays logged in there
- Xcode with an iOS simulator runtime, Python 3.13 from python.org, and `xcodegen` in that user's `~/.local`, its `share` folder included
- `mkdir -p windmill && git init --bare windmill/repo.git` in that user's home

Remove everything with `rm ~/.local/bin/{build-mac,build-slot,cargo,cmake,swift,xcodebuild,xcrun}`.
