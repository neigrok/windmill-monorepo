#pragma once

#include "products/gym/domain/Routine.h"

#include <cstddef>
#include <cstdint>
#include <optional>
#include <string>
#include <vector>

namespace wm::gym {

struct ProposalTag;
using ProposalId = Id<ProposalTag>;

// What class of object a write touches.
enum class Subject { log, catalog, program };

// Whether the write lands on something that already stands, or brings a new thing into being.
enum class Standing { fresh, existing };

enum class Mutation { record, intent };

// A `record` executes immediately at every door. An `intent` mints a proposal that does nothing
// until the lifter applies it.
constexpr Mutation classify(Subject subject, Standing standing) {
  if (subject == Subject::log) return Mutation::record;
  if (standing == Standing::fresh) return Mutation::record;
  return Mutation::intent;
}

// `revise` carries a document the routine takes on; `remove` says this day leaves the program.
enum class ProposalIntent { revise, remove };

// Pending until the lifter settles it; every other state is terminal. A pending proposal becomes
// `superseded` when the routine moves underneath it — nothing is merged over the top.
enum class ProposalState { pending, applied, dismissed, superseded };

// Which door it came through: the lifter's own agent over MCP, or gym's own Ask.
enum class ProposalDoor { mcp, ask };

// The conversation a proposal was minted in.
struct AskThreadTag;
using ThreadId = Id<AskThreadTag>;

// From the MCP door, `connection` is the caller's credential id (an MCP key's id or an OAuth client
// id), opaque and never shown, and `agent` the name that credential carries, empty when it has none;
// both are empty from Ask. `thread` is absent from the MCP door, and absent once the lifter deletes
// the thread an Ask proposal came from — both mean there is nothing here to open.
struct ProposalSource {
  ProposalDoor door;
  std::string connection;
  std::string agent;
  std::optional<ThreadId> thread;

  bool operator==(const ProposalSource&) const = default;
};

std::string toString(ProposalIntent intent);
std::string toString(ProposalState state);
std::string toString(ProposalDoor door);
ProposalIntent proposalIntentFromStored(std::string_view text);
ProposalState proposalStateFromStored(std::string_view text);
ProposalDoor proposalDoorFromStored(std::string_view text);

// A routine entry with its identity and its place taken off: the scheme and the rest. An empty
// scheme is an open line, and no rest falls back to the global target. Only `kind` says which side
// of a diff is missing, never an empty scheme.
struct EntryTargets {
  std::vector<SetTarget> sets;
  std::optional<int> restSeconds;

  bool operator==(const EntryTargets&) const = default;
};

EntryTargets targetsOf(const RoutineEntry& entry);

// `kept` is a line the proposal leaves alone, stored because the rows are the document as well as
// the diff.
enum class ChangeKind { kept, added, removed, retargeted };

// `loggedSets` is filled on READ and stored nowhere, for a `removed` row alone.
struct RoutineChange {
  int position;
  ChangeKind kind;
  ExerciseId exercise;
  std::optional<EntryTargets> before;   // absent for `added`
  std::optional<EntryTargets> after;    // absent for `removed`
  int loggedSets = 0;

  // A line that sets new targets: an added line, or a retargeted line whose scheme moves. A scheme the write keeps keeps
  // what it held, and the load rules leave it alone.
  bool setsNewTargets() const { return kind == ChangeKind::added || (kind == ChangeKind::retargeted && before->sets != after->sets); }

  bool operator==(const RoutineChange&) const = default;
};

// The one line a lifter reads before opening the diff.
constexpr std::size_t kMaxSummaryLength = 400;

// The diff rows are not here.
struct ProposalHead {
  ProposalId id;
  RoutineId routine;
  UserId user;
  ProposalIntent intent;
  ProposalState state;
  ProposalSource source;
  std::string summary;
  int changes;             // what `Apply all N` counts: the rows that move, plus a renamed name
  std::uint64_t createdAtMs;
  std::optional<std::uint64_t> settledAtMs;

  bool operator==(const ProposalHead&) const = default;
};

// The rows are the document as well as the diff: rows `1..k` are the run the routine takes on, in
// order — `kept`, `added` and `retargeted` alike — and rows `k+1..n` are the lines it takes away.
// `baseRevision` and `baseName` are frozen at mint; an apply lands only while the routine still
// stands at that revision.
struct RoutineProposal {
  ProposalHead head;
  int baseRevision;
  std::string baseName;
  std::string proposedName;
  std::vector<RoutineChange> changes;

  RoutineProposal(ProposalHead head, int baseRevision, std::string baseName,
                  std::string proposedName, std::vector<RoutineChange> changes);
  RoutineProposal(Stored, ProposalHead head, int baseRevision, std::string baseName,
                  std::string proposedName, std::vector<RoutineChange> changes);

  bool operator==(const RoutineProposal&) const = default;
};

// Proposed lines are matched to base lines by movement, first unmatched first, so a movement
// appearing twice keeps both of its lines.
std::vector<RoutineChange> changesBetween(const std::vector<RoutineEntry>& base,
                                          const std::vector<RoutineEntry>& proposed);

// A target a write sets under its movement's load floor: the movement as the catalog resolves it, the change line
// and the set within its scheme (both counted from 0), and what the set asks for.
struct BelowFloor {
  Exercise movement;
  std::size_t change;
  std::size_t set;
  double weightKg;

  bool operator==(const BelowFloor&) const = default;
};

// The first target, in change order and then set order, below its movement's floor, on a line that sets new targets;
// a movement the catalog lacks has no floor here.
std::optional<BelowFloor> firstBelowFloor(const std::vector<RoutineChange>& changes, const std::vector<Exercise>& catalog);

// A target a write sets past the load bound: the line's movement, the change line and the set within its scheme (both
// counted from 0).
struct PastBound {
  ExerciseId exercise;
  std::size_t change;
  std::size_t set;

  bool operator==(const PastBound&) const = default;
};

// The first target, in change order and then set order, past the load bound, on a line that sets new targets.
std::optional<PastBound> firstPastBound(const std::vector<RoutineChange>& changes);

// One line a proposal keeps or retargets, by its place in the base and in the proposal.
struct PlacedLine {
  bool kept;
  int from;
  int to;
};

// How many kept lines a proposal moved, given its surviving lines in proposed order. A line at the same place in both never
// moved. Of the rest, a line that crosses one of those moved; of what is left, the longest run that keeps the base's order
// stands, the one whose places come first of equal runs, and every other line moved.
int keptLinesMoved(const std::vector<PlacedLine>& retained);

// What a card, a sheet and a receipt say: every line not kept, every kept line that moved, and one for a renamed routine.
int countedChanges(const std::vector<RoutineEntry>& base, const std::vector<RoutineChange>& changes,
                   const std::string& baseName, const std::string& proposedName);

// Whether a mint under an already-spent id is the replay of what stands under it. Everything the
// caller sent is compared and nothing the store decided — state, mint instant and read-time
// `loggedSets` are not the caller's to match. A replay answers with the stored proposal; anything
// else must be refused.
bool isReplayOf(const RoutineProposal& stored, const RoutineProposal& incoming);

// A change an agent proposes to the open workout's plan (gym Coach §5 G-4): the plan the workout would take on, as a
// diff against the plan at `baseRevision`, its rows read as a routine proposal's. Nothing moves until the lifter
// applies it on a phone, and any change to the plan underneath supersedes it.
struct WorkoutProposal {
  ProposalId id;
  SessionId session;
  ProposalState state;
  ProposalSource source;
  std::string summary;
  int baseRevision;
  int changeCount;
  std::vector<RoutineChange> changes;
  std::optional<std::uint64_t> settledAtMs;

  // A pending proposal of `entries` against `plan` as it stands at `baseRevision`, counted as a routine proposal's
  // lines are counted, with no name to rename.
  WorkoutProposal(ProposalId id, SessionId session, ProposalSource source, std::string summary,
                  const PlanSnapshot& plan, int baseRevision, const std::vector<RoutineEntry>& entries);
  WorkoutProposal(Stored, ProposalId id, SessionId session, ProposalState state, ProposalSource source,
                  std::string summary, int baseRevision, int changeCount, std::vector<RoutineChange> changes,
                  std::optional<std::uint64_t> settledAtMs);

  // Whether `incoming` asks for the plan this one asks for, from the same workout, door and summary: a replay
  // answers with this proposal whatever happened to the plan since.
  bool replays(const WorkoutProposal& incoming) const;

  bool operator==(const WorkoutProposal&) const = default;
};

}
