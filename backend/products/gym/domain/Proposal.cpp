#include "products/gym/domain/Proposal.h"

#include "platform/domain/Nfc.h"
#include "platform/domain/sync/TextMerge.h"

#include <algorithm>
#include <cstddef>
#include <utility>

namespace wm::gym {

std::string toString(ProposalIntent intent) {
  if (intent == ProposalIntent::remove) return "remove";
  return "revise";
}

std::string toString(ProposalState state) {
  if (state == ProposalState::applied) return "applied";
  if (state == ProposalState::dismissed) return "dismissed";
  if (state == ProposalState::superseded) return "superseded";
  return "pending";
}

std::string toString(ProposalDoor door) {
  if (door == ProposalDoor::ask) return "ask";
  return "mcp";
}

// Clamped on read so a word written by a newer deploy cannot crash an older reader, and clamped to
// the safe reading: an unknown intent is a revision, an unknown state is settled, so nothing a
// reader cannot name is offered as a live tap.
ProposalIntent proposalIntentFromStored(std::string_view text) {
  if (text == "remove") return ProposalIntent::remove;
  return ProposalIntent::revise;
}

ProposalState proposalStateFromStored(std::string_view text) {
  if (text == "pending") return ProposalState::pending;
  if (text == "applied") return ProposalState::applied;
  if (text == "dismissed") return ProposalState::dismissed;
  return ProposalState::superseded;
}

ProposalDoor proposalDoorFromStored(std::string_view text) {
  if (text == "ask") return ProposalDoor::ask;
  return ProposalDoor::mcp;
}

EntryTargets targetsOf(const RoutineEntry& entry) {
  return EntryTargets{entry.sets, entry.restSeconds};
}

RoutineProposal::RoutineProposal(ProposalHead head, int baseRevision, std::string baseName,
                                 std::string proposedName, std::vector<RoutineChange> changes)
    : RoutineProposal(Stored{}, std::move(head), baseRevision, std::move(baseName),
                      std::move(proposedName), std::move(changes)) {
  if (this->head.intent == ProposalIntent::revise && sync::isBlank(this->proposedName))
    throw InvalidTraining("a revision proposal needs a name");
}

RoutineProposal::RoutineProposal(Stored, ProposalHead head, int baseRevision, std::string baseName,
                                 std::string proposedName, std::vector<RoutineChange> changes)
    : head(std::move(head)), baseRevision(baseRevision), baseName(canonicalName(baseName)),
      proposedName(canonicalName(proposedName)), changes(std::move(changes)) {
  if (!wellFormedId(this->head.id.str())) throw InvalidTraining("bad proposal id");
  if (this->head.routine.empty()) throw InvalidTraining("a proposal names a routine");
  if (this->head.user.empty()) throw InvalidTraining("a proposal belongs to an account");
  this->head.summary = nfc(this->head.summary);
  if (this->head.summary.size() > kMaxSummaryLength)
    throw InvalidTraining("proposal summary too long");
  if (!storableText(this->head.summary))
    throw InvalidTraining("a proposal summary must be storable text");
  if (this->head.createdAtMs == 0 || this->head.createdAtMs > kMaxInstantMs)
    throw InvalidTraining("a proposal was minted at an instant");
  if (this->head.settledAtMs &&
      (*this->head.settledAtMs == 0 || *this->head.settledAtMs > kMaxInstantMs))
    throw InvalidTraining("a proposal was settled at an instant");
  if (baseRevision < 1) throw InvalidTraining("a proposal stands on a revision from 1");
  if (this->baseName.size() > kMaxNameLength || this->proposedName.size() > kMaxNameLength)
    throw InvalidTraining("routine name too long");
  if (!storableText(this->proposedName))
    throw InvalidTraining("a routine name must be storable text");
  if (this->changes.empty()) throw InvalidTraining("a proposal changes something");
  if (this->changes.size() > static_cast<std::size_t>(kMaxRoutineEntries) * 2)
    throw InvalidTraining("a proposal holds too many lines");
  // Dense and 1-based against arrival order, and the run comes first with the lines it takes away
  // last, so rows 1..k are the document.
  bool taking = false;
  int standing = 0;
  for (std::size_t at = 0; at < this->changes.size(); ++at) {
    const RoutineChange& change = this->changes[at];
    if (change.position != static_cast<int>(at) + 1)
      throw InvalidTraining("proposal positions run 1..n in order");
    if (change.exercise.empty()) throw InvalidTraining("a proposal line names an exercise");
    if (change.kind == ChangeKind::removed) {
      taking = true;
      if (!change.before || change.after)
        throw InvalidTraining("a removed line carries what it was and nothing it becomes");
      continue;
    }
    if (taking) throw InvalidTraining("a proposal's removed lines come last");
    ++standing;
    if (!change.after) throw InvalidTraining("a standing line carries what it becomes");
    if (change.kind == ChangeKind::added && change.before)
      throw InvalidTraining("an added line was nothing before");
    if (change.kind != ChangeKind::added && !change.before)
      throw InvalidTraining("a line that stood carries what it was");
  }
  // A revision leaves a plan behind; a removal leaves none.
  if (this->head.intent == ProposalIntent::revise && standing == 0)
    throw InvalidTraining("a revision leaves a routine with at least one movement");
  if (this->head.intent == ProposalIntent::remove && standing != 0)
    throw InvalidTraining("a removal leaves no movement standing");
}

// Proposed lines are matched to base lines by movement, first unmatched first, so two lines naming
// one movement stay two lines. The base lines nothing matched are what the proposal takes away, and
// they come last so the rows read as the document they describe (RoutineProposal).
std::vector<RoutineChange> changesBetween(const std::vector<RoutineEntry>& base,
                                          const std::vector<RoutineEntry>& proposed) {
  std::vector<bool> matched(base.size(), false);
  std::vector<RoutineChange> changes;
  for (const RoutineEntry& line : proposed) {
    const int position = static_cast<int>(changes.size()) + 1;
    std::optional<EntryTargets> before;
    for (std::size_t at = 0; at < base.size(); ++at) {
      if (matched[at] || !(base[at].exercise == line.exercise)) continue;
      matched[at] = true;
      before = targetsOf(base[at]);
      break;
    }
    const EntryTargets after = targetsOf(line);
    if (!before) {
      changes.push_back(RoutineChange{position, ChangeKind::added, line.exercise, std::nullopt,
                                      after, 0});
      continue;
    }
    const ChangeKind kind = *before == after ? ChangeKind::kept : ChangeKind::retargeted;
    changes.push_back(RoutineChange{position, kind, line.exercise, before, after, 0});
  }
  for (std::size_t at = 0; at < base.size(); ++at) {
    if (matched[at]) continue;
    changes.push_back(RoutineChange{static_cast<int>(changes.size()) + 1, ChangeKind::removed,
                                    base[at].exercise, targetsOf(base[at]), std::nullopt, 0});
  }
  return changes;
}

std::optional<BelowFloor> firstBelowFloor(const std::vector<RoutineChange>& changes, const std::vector<Exercise>& catalog) {
  for (std::size_t at = 0; at < changes.size(); ++at) {
    const RoutineChange& change = changes[at];
    if (!change.setsNewTargets()) continue;
    const auto movement = std::find_if(catalog.begin(), catalog.end(), [&](const Exercise& exercise) { return exercise.id == change.exercise; });
    if (movement == catalog.end()) continue;
    const std::vector<SetTarget>& sets = change.after->sets;
    for (std::size_t set = 0; set < sets.size(); ++set)
      if (sets[set].weightKg && !movement->takes(*sets[set].weightKg)) return BelowFloor{*movement, at, set, *sets[set].weightKg};
  }
  return std::nullopt;
}

std::optional<PastBound> firstPastBound(const std::vector<RoutineChange>& changes) {
  for (std::size_t at = 0; at < changes.size(); ++at) {
    if (!changes[at].setsNewTargets()) continue;
    const std::vector<SetTarget>& sets = changes[at].after->sets;
    for (std::size_t set = 0; set < sets.size(); ++set)
      if (sets[set].weightKg && !withinLoadBound(*sets[set].weightKg)) return PastBound{changes[at].exercise, at, set};
  }
  return std::nullopt;
}

int keptLinesMoved(const std::vector<PlacedLine>& retained) {
  std::vector<PlacedLine> placed;
  std::vector<PlacedLine> left;
  for (const PlacedLine& line : retained) (line.from == line.to ? placed : left).push_back(line);
  std::vector<std::size_t> candidates;
  for (std::size_t at = 0; at < left.size(); ++at) {
    const bool inOrder = std::all_of(placed.begin(), placed.end(), [&](const PlacedLine& other) {
      return (left[at].to < other.to) == (left[at].from < other.from);
    });
    if (inOrder) candidates.push_back(at);
  }
  std::vector<int> longest(candidates.size(), 1);
  for (std::size_t i = candidates.size(); i-- > 0;)
    for (std::size_t j = i + 1; j < candidates.size(); ++j)
      if (left[candidates[j]].from > left[candidates[i]].from) longest[i] = std::max(longest[i], longest[j] + 1);
  std::vector<bool> standing(left.size(), false);
  int previous = -1;
  std::size_t start = 0;
  for (int length = longest.empty() ? 0 : *std::max_element(longest.begin(), longest.end()); length > 0; --length) {
    std::size_t next = candidates.size();
    for (std::size_t i = start; i < candidates.size(); ++i)
      if (left[candidates[i]].from > previous && longest[i] == length && (next == candidates.size() || left[candidates[i]].from < left[candidates[next]].from)) next = i;
    standing[candidates[next]] = true;
    previous = left[candidates[next]].from;
    start = next + 1;
  }
  int moved = 0;
  for (std::size_t at = 0; at < left.size(); ++at)
    if (!standing[at] && left[at].kept) ++moved;
  return moved;
}

int countedChanges(const std::vector<RoutineEntry>& base, const std::vector<RoutineChange>& changes,
                   const std::string& baseName, const std::string& proposedName) {
  int counted = baseName == proposedName ? 0 : 1;
  for (const RoutineChange& change : changes)
    if (change.kind != ChangeKind::kept) ++counted;
  std::vector<bool> matched(base.size(), false);
  std::vector<PlacedLine> retained;
  int place = 0;
  for (const RoutineChange& change : changes) {
    if (change.kind == ChangeKind::removed) continue;
    const int to = place++;
    if (change.kind == ChangeKind::added) continue;
    for (std::size_t at = 0; at < base.size(); ++at) {
      if (matched[at] || !(base[at].exercise == change.exercise)) continue;
      matched[at] = true;
      retained.push_back({change.kind == ChangeKind::kept, static_cast<int>(at), to});
      break;
    }
  }
  return counted + keptLinesMoved(retained);
}

bool isReplayOf(const RoutineProposal& stored, const RoutineProposal& incoming) {
  if (!(stored.head.id == incoming.head.id)) return false;
  if (!(stored.head.routine == incoming.head.routine)) return false;
  if (stored.head.intent != incoming.head.intent) return false;
  // The door, the connection and the model, but NOT the thread: deleting a conversation clears it,
  // and a replay arriving after that delete is still the same proposal.
  if (stored.head.source.door != incoming.head.source.door) return false;
  if (stored.head.source.connection != incoming.head.source.connection) return false;
  if (stored.head.source.agent != incoming.head.source.agent) return false;
  if (stored.head.summary != incoming.head.summary) return false;
  if (stored.baseRevision != incoming.baseRevision) return false;
  if (stored.baseName != incoming.baseName) return false;
  if (stored.proposedName != incoming.proposedName) return false;
  if (stored.changes.size() != incoming.changes.size()) return false;
  for (std::size_t at = 0; at < stored.changes.size(); ++at) {
    const RoutineChange& held = stored.changes[at];
    const RoutineChange& sent = incoming.changes[at];
    // Every field except `loggedSets`, which is counted at read time and no caller ever sent.
    if (held.position != sent.position || held.kind != sent.kind) return false;
    if (!(held.exercise == sent.exercise)) return false;
    if (held.before != sent.before || held.after != sent.after) return false;
  }
  return true;
}

WorkoutProposal::WorkoutProposal(ProposalId id, SessionId session, ProposalSource source, std::string summary,
                                 const PlanSnapshot& plan, int baseRevision, const std::vector<RoutineEntry>& entries)
    : WorkoutProposal(Stored{}, std::move(id), std::move(session), ProposalState::pending, std::move(source),
                      std::move(summary), baseRevision, 0, {}, std::nullopt) {
  if (entries.size() > static_cast<std::size_t>(kMaxRoutineEntries)) throw InvalidTraining("a workout plans at most 50 movements");
  std::vector<RoutineEntry> base;
  for (const PlanEntry& entry : plan.entries)
    base.emplace_back(static_cast<int>(base.size()) + 1, entry.exercise, entry.sets, entry.restSeconds);
  changes = changesBetween(base, entries);
  changeCount = countedChanges(base, changes, plan.routineName, plan.routineName);
}

WorkoutProposal::WorkoutProposal(Stored, ProposalId id, SessionId session, ProposalState state, ProposalSource source,
                                 std::string summary, int baseRevision, int changeCount, std::vector<RoutineChange> changes,
                                 std::optional<std::uint64_t> settledAtMs)
    : id(std::move(id)), session(std::move(session)), state(state), source(std::move(source)), summary(nfc(summary)),
      baseRevision(baseRevision), changeCount(changeCount), changes(std::move(changes)), settledAtMs(settledAtMs) {
  if (!wellFormedId(this->id.str())) throw InvalidTraining("bad proposal id");
  if (this->session.empty()) throw InvalidTraining("a workout proposal names a workout");
  if (this->summary.size() > kMaxSummaryLength) throw InvalidTraining("proposal summary too long");
  if (!storableText(this->summary)) throw InvalidTraining("a proposal summary must be storable text");
  if (baseRevision < 1) throw InvalidTraining("a proposal stands on a revision from 1");
}

bool WorkoutProposal::replays(const WorkoutProposal& incoming) const {
  auto document = [](const std::vector<RoutineChange>& lines) {
    std::vector<std::pair<ExerciseId, EntryTargets>> plan;
    for (const RoutineChange& line : lines)
      if (line.kind != ChangeKind::removed && line.after) plan.emplace_back(line.exercise, *line.after);
    return plan;
  };
  return id == incoming.id && session == incoming.session && source.door == incoming.source.door &&
         source.connection == incoming.source.connection && source.agent == incoming.source.agent &&
         summary == incoming.summary && document(changes) == document(incoming.changes);
}

}
