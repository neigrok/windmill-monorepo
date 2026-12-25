import SyncReplica
import SyncStore
import Synchronization

// What the views have still to read (design §4.5): the change of each commit, and what changed outside the store.
//
// The store names the change of a commit while its transaction is still open, where no reader finds the commit yet, then
// publishes the change once committed, or withdraws it if the commit failed. So a snapshot of the store holds no commit
// the log does not know. A reader that has pinned its snapshot and then looks ahead learns everything the snapshot may
// hold beyond what the views took, and at most of a commit it does not hold yet, which it reads for nothing.
final class ChangeLog: ChangeNaming {
  struct State {
    var named = StoreChange()
    var untaken = StoreChange()
    // How many publications and nudges the views were woken for.
    var sequence: UInt64 = 0
    // Moves whenever the views may come to show something more, for a room that reads the store itself.
    var lastChange: UInt64 = 0
    var taps: [@Sendable (StoreChange) -> Void] = []
  }

  // One wake stands for everything published since the views last took what was there.
  let wakes: AsyncStream<Void>
  let wake: AsyncStream<Void>.Continuation
  let state = Mutex(State())

  init() {
    (wakes, wake) = AsyncStream.makeStream(bufferingPolicy: .bufferingNewest(1))
  }

  // MARK: Writing

  func name(_ change: StoreChange) {
    state.withLock { $0.named = change }
  }

  func publishNamed() {
    state.withLock { state in
      publish(state.named, in: &state)
      state.named = StoreChange()
    }
  }

  func withdrawNamed() {
    state.withLock { $0.named = StoreChange() }
  }

  // What the store does not hold changed.
  func publish(_ change: StoreChange) {
    state.withLock { publish(change, in: &$0) }
  }

  func publish(_ change: StoreChange, in state: inout State) {
    guard !change.isEmpty else { return }
    state.untaken.merge(change)
    state.sequence += 1
    state.lastChange += 1
    for tap in state.taps { tap(change) }
    wake.yield()
  }

  // Nothing changed, and the views take a turn all the same, in which each reads what it owes: a first load is to be
  // shown, or a retry is due.
  func nudge() {
    state.withLock { $0.sequence += 1 }
    wake.yield()
  }

  // Every change from now on, handed over as it is published. A tap reads no store, which a writer may hold.
  func tap(_ tap: @escaping @Sendable (StoreChange) -> Void) {
    state.withLock { $0.taps.append(tap) }
  }

  func finish() {
    wake.finish()
  }

  // MARK: Reading

  // Everything published so far, as one change, and the sequence it goes through.
  func take() -> (through: UInt64, change: StoreChange) {
    state.withLock { state in
      defer { state.untaken = StoreChange() }
      return (state.sequence, state.untaken)
    }
  }

  // What a snapshot pinned before the call may hold and the views have not taken. A change only named so far moves the last
  // change here too: the views may show it before it is published, and a room they wake then finds it has something to
  // read. It moves again at the publication, for a room that read in between without finding it.
  func lookAhead() -> StoreChange {
    state.withLock { state in
      if !state.named.isEmpty { state.lastChange += 1 }
      var ahead = state.untaken
      ahead.merge(state.named)
      return ahead
    }
  }

  // The sequence of the last publication or nudge.
  var published: UInt64 { state.withLock(\.sequence) }

  var lastChange: UInt64 { state.withLock(\.lastChange) }
}
