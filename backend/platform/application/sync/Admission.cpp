#include "platform/application/sync/Admission.h"

#include "platform/application/WorkerPool.h"
#include "platform/application/WriteObservation.h"
#include "platform/application/sync/KnownRows.h"
#include "platform/application/sync/KnownScopes.h"

#include "platform/domain/sync/Admit.h"
#include "platform/domain/sync/Jcs.h"
#include "platform/domain/sync/Restore.h"
#include "platform/domain/sync/Shape.h"

#include <algorithm>
#include <chrono>
#include <exception>
#include <functional>
#include <iterator>
#include <map>
#include <memory>
#include <set>
#include <string>
#include <type_traits>
#include <utility>
#include <vector>

namespace wm::sync {

namespace {

std::string partId(const CallPart& call) {
  return call.requestId + "#" + std::to_string(call.k);
}

// A record's id as an advisory lock names it (§6.1 step 3.6).
std::pair<std::string, std::string> globalIdOf(const std::string& type, const RecordId& id) {
  return {type, id.column()};
}

// A product the deployment withholds admits nothing: its product scope reads empty and takes no write, and its trees
// and overlays read as absent (SyncCatalog::withhold).
const std::string& withheldRefusal(const ScopeKey& scope) {
  return scope.kind() == ScopeKind::product ? code::forbidden : code::notFound;
}

// An attempt whose command read a scope beside its head that moved by the command's end. A command runs once in its
// transaction, so the attempt is made again whole (§6.1 step 8).
struct CommandMoved {};

}

std::uint64_t PhysicalClock::nowMs() {
  const std::uint64_t wall = wall_.nowMs();
  std::uint64_t highest = highest_.load();
  while (wall > highest && !highest_.compare_exchange_weak(highest, wall)) {
  }
  return std::max(wall, highest);
}

HlcClock ServerClock::copy() const {
  std::lock_guard lock(mutex_);
  return HlcClock("srv", state_);
}

void ServerClock::fold(const HlcClock::State& state) {
  std::lock_guard lock(mutex_);
  if (std::pair(state.ms, state.counter) > std::pair(state_.ms, state_.counter)) state_ = state;
}

HlcClock::State ServerClock::state() const {
  std::lock_guard lock(mutex_);
  return state_;
}

// One admission of one intent: the §6.1 steps in order over the collaborators of its Admission, and the
// SyncReader a product's check and command read through.
class Admission::Attempt final : public SyncReader {
public:
  // A server builder of either shape: which one says whether it may be run again.
  using Builder = std::variant<const ReadingBuilder*, const LockedBuilder*>;

  Attempt(Admission& admission, const Origin& origin, const Json::Value& wire, Ms now, int made,
          std::optional<Builder> builder = std::nullopt)
      : a_(admission),
        registry_(admission.catalog_.registry()),
        origin_(origin),
        wire_(wire),
        now_(now),
        caller_{std::visit([](const auto& o) { return o.account; }, origin), std::holds_alternative<ServerOrigin>(origin)},
        known_(caller_.account),
        made_(made),
        builder_(builder),
        observation_("sync.admit", a_.catalog_.observationProduct(wire, caller_.account), caller_.server ? "server-origin" : "sync", "", &a_.failures_),
        context_(observation_) {
    if (!builder_) observeCommand(wire);
  }

  AdmitOutcome run() {
    try {
      requireBlockingThread();
      AdmitOutcome outcome = runAttempt();
      finishPending();
      complete(outcome);
      return outcome;
    } catch (const ServerBuildAborted& aborted) {
      finishPending();
      if (commandObservation_) commandObservation_->finish(aborted.outcome);
      observation_.finish(aborted.outcome);
      std::rethrow_exception(aborted.error);
    } catch (const CommandMoved&) {
      finishPending();
      if (commandObservation_) commandObservation_->skip();
      observation_.skip();
      throw;
    } catch (const std::exception& error) {
      finishPending();
      if (commandObservation_) commandObservation_->fail(error);
      observation_.fail(error);
      throw;
    } catch (...) {
      finishPending();
      if (commandObservation_) commandObservation_->failUnknown();
      observation_.failUnknown();
      throw;
    }
  }

private:
  void finishPending() {
    if (digestObservation_) digestObservation_->finish(code::requestConflict);
    if (publicationObservation_) publicationObservation_->finish();
  }

  AdmitOutcome runAttempt() {
    std::unique_lock<std::timed_mutex> owner;
    try {
      owner = a_.takeOwner(caller_.account);
    } catch (const std::exception& error) {
      return answerFault(error);
    }
    if (std::optional<AdmitOutcome> answered = answeredCall()) return *answered;
    try {
      shaped_.emplace(shapeIntent(registry_, wire_, caller_, now_, a_.limits_.maxSkewMs));
    } catch (const Refusal& refusal) {
      return answerRefusal(refusal.refused);
    } catch (const std::exception& error) {
      return answerFault(error);
    }
    if (!a_.catalog_.serves(scope().registryScope())) return answerRefusal(Refused{withheldRefusal(scope()), {}});
    std::unique_lock<std::timed_mutex> stripe;
    AdmitOutcome outcome = [this, &stripe]() -> AdmitOutcome {
      try {
        return admitInOrder(stripe);
      } catch (const ServerBuildAborted&) {
        txn_.reset();
        throw;
      } catch (const CommandMoved&) {
        txn_.reset();
        throw;
      } catch (const Refusal& refusal) {
        txn_.reset();
        return answerRefusal(refusal.refused);
      } catch (const std::exception& error) {
        txn_.reset();
        return answerFault(error);
      }
    }();
    txn_.reset();  // an answer that committed nothing rolls back before the scope's mutex is released
    return outcome;
  }

public:
  const Locked& lock(const std::string& type, const RecordId& id) override {
    lockRecords(scope(), {{type, id}});
    return records_.at(RecordRef{scope(), type, id});
  }

  const Locked& lockIn(const ScopeKey& key, const std::string& type, const RecordId& id) override {
    if (!effectScopes_.contains(key)) throw std::logic_error("undeclared effect read");
    lockRecords(key, {{type, id}});
    return records_.at(RecordRef{key, type, id});
  }

  std::vector<Row> scan(const std::string& type, const FeedQuery& query) override {
    return a_.catalog_.store(type).feed(*txn_, scope(), query);
  }

  std::optional<ScopeRow> scope(const ScopeKey& key) override {
    // A command reads a scope the admission only sees beside its head. Elsewhere what no lock holds still is read again
    // each time, and an absent tree stays absent.
    if (commandRows_ && known_.sees(key)) return commandRows_->head(key);
    if (!known_.held(key) && (!known_.knows(key) || known_.find(key))) seeScopes({key});
    const ScopeRow* row = known_.find(key);
    return row ? std::optional(*row) : std::nullopt;
  }

  std::vector<Row> scanScope(const ScopeKey& key, const std::string& type, const FeedQuery& query) override {
    if (commandRows_ && known_.sees(key)) return commandRows_->rows(key, type, query);
    if (known_.knows(key) && !known_.find(key)) return {};
    return a_.catalog_.store(type).feed(*txn_, key, query);
  }

  bool declared(const ScopeKey& key) override { return effectScopes_.contains(key); }

private:
  void observeCommand(const Json::Value& wire) {
    if (!wire.isObject() || !wire["cmd"].isObject() || !wire["cmd"]["name"].isString()) return;
    if (commandObservation_) return;
    const std::string operation = a_.catalog_.commandOperation(wire["cmd"]["name"].asString());
    commandObservation_ = std::make_unique<WriteObservation>(operation, a_.catalog_.observationProduct(wire, caller_.account), "command", "", &a_.failures_);
  }

  void observeDigestMismatch() {
    if (digestObservation_) return;
    digestObservation_ = std::make_unique<WriteObservation>("sync.call.digest", a_.catalog_.observationProduct(wire_, caller_.account), "server-origin");
  }

  void complete(const AdmitOutcome& outcome) {
    const std::string result = std::visit([this](const auto& answer) -> std::string {
      using Answer = std::decay_t<decltype(answer)>;
      if constexpr (std::is_same_v<Answer, Admitted> || std::is_same_v<Answer, CallAnswered> || std::is_same_v<Answer, Replayed>) {
        return a_.catalog_.observationOutcome(answer.result);
      } else if constexpr (std::is_same_v<Answer, OutOfTurn>) {
        if (answer.turn == Turn::foreign) return "replica-foreign";
        if (answer.turn == Turn::gap) return "gap";
        return "ok";
      } else {
        return "unavailable";
      }
    }, outcome);
    if (commandObservation_) commandObservation_->finish(result);
    observation_.finish(result);
  }

  const ScopeKey& scope() const { return shaped_->scope; }
  // The intent's scope as step 3.5 locked it and step 13 wrote it.
  ScopeRow& scopeRow() { return known_.held().at(scope()); }
  const Intent& intent() const { return shaped_->intent; }
  bool scopedEffects() const { return intent().cmd && registry_.command(intent().cmd->name)->scopedEffects; }
  bool inverse() const { return intent().cmd && registry_.command(intent().cmd->name)->inverse; }
  bool restores() const { return intent().cmd && registry_.command(intent().cmd->name)->engine == EngineCommand::restore; }
  SyncStore& store() { return a_.store_; }
  const ReplicaOrigin* replica() const { return std::get_if<ReplicaOrigin>(&origin_); }
  const CallPart* call() const {
    const ServerOrigin* server = std::get_if<ServerOrigin>(&origin_);
    return server && server->call ? &*server->call : nullptr;
  }

  // §6.3 steps 1 and 2 before the intent is shaped or its scope taken: a call the lookup answers whole, or a part a
  // run of the call stored, is answered from a transaction that holds only the call's lock and writes nothing, so a
  // replay runs no admit. Step 4 asks again under the scope's lock, for a run that stored the part meanwhile.
  std::optional<AdmitOutcome> answeredCall() {
    const CallPart* part = call();
    if (!part) return std::nullopt;
    try {
      txn_ = store().begin(TxnMode::write);
      store().lockRequest(*txn_, caller_.account, part->requestId);
      std::optional<AdmitOutcome> answered = storedAnswer(*part);
      txn_.reset();
      return answered;
    } catch (const std::exception& error) {
      txn_.reset();
      return answerFault(error);
    }
  }

  // `stripe` outlives the transaction: it is released after commit and publication.
  AdmitOutcome admitInOrder(std::unique_lock<std::timed_mutex>& stripe) {
    txn_ = store().begin(TxnMode::write);                                 // 3.2
    if (std::optional<OutOfTurn> out = lockOrigin()) return *out;         // 3.3
    seeScopes(namedTrees());                                              // 3.4
    const Writable writes = checkAccess();
    stripe = a_.takeStripe(writes);
    clock_ = a_.clock_.copy();
    lockScopes(writes);                                                   // 3.5
    checkAccess();                                                        // 3.7
    if (std::optional<AdmitOutcome> answered = lookUpCall()) return *answered;  // 4
    if (builder_) {
      const std::optional<Json::Value> built = std::visit([this](const auto* builder) { return build(*builder); }, *builder_);
      if (!built && txn_->reservedSpent().empty()) {
        const Json::Value result = okResult(scopeRow().seq, std::nullopt, {});
        recordResult(result);
        if (beforeCommit_) beforeCommit_(*txn_);
        txn_->commit();
        return Admitted{result};
      }
      if (built) {
        builtWire_ = *built;
        observeCommand(*builtWire_);
        Shaped shaped = shapeIntent(registry_, *builtWire_, Sender{caller_.account, true}, now_, a_.limits_.maxSkewMs);
        if (shaped.scope != scope()) throw Refusal(code::invalid);
        const std::vector<ScopeKey> judged = argumentTrees();
        shaped_ = std::move(shaped);
        for (const ScopeKey& tree : argumentTrees()) {
          if (tree != scope() && std::find(judged.begin(), judged.end(), tree) == judged.end()) throw Refusal(code::invalid);
        }
      } else {
        // Reservation-only builders have no wire delta or command to shape.
        shaped_->intent = Intent{.scope = intent().scope, .gestureId = intent().gestureId};
      }
      checkReservations();
      checkAccess();
    }
    changes_.emplace(registry_, scope(), now_, a_.limits_);
    lockIntentRecords();                                                  // 5, 3.6
    admitDeltas(scope(), intent().d, caller_.server ? Source::server : Source::client);  // 6
    checkGuardsUnlessReplay();                                            // 7
    lockEffectScopes();
    runCommand();                                                         // 8
    join();                                                               // 9
    checkProduct();                                                       // 10
    checkParents();                                                       // 10
    assignSerials();                                                      // 11
    checkCaps();                                                          // 12
    validateMissingScopes();
    applyIntentScope();                                                   // 13
    createScopes();
    applyOtherScopes();                                                   // 14
    killScopes();                                                         // 15
    Json::Value result = okResult(scopeRow().seq, commandWriteMap(), detail_);  // 16
    if (scopedEffects()) {
      Json::Value detail(Json::objectValue);
      detail["windmillKit"] = changes_->effectReceipt(watermarks_);
      if (!detail_.isNull()) detail["command"] = detail_;
      result["detail"] = std::move(detail);
      constexpr Json::UInt64 max = 9'007'199'254'740'991;
      Json::Value envelope(Json::objectValue);
      envelope["serverTime"] = max;
      envelope["epoch"] = store().epoch(*txn_);
      envelope["as"] = caller_.account.str();
      envelope["lastN"] = max;
      envelope["results"].append(result);
      envelope["results"][0]["n"] = max;
      envelope["retry"]["n"] = max;
      envelope["retry"]["retryAfterMs"] = max;
      if (jcs(result["detail"]["windmillKit"]).size() > std::min(a_.limits_.receiptMaxBytes, Limits{}.receiptMaxBytes)
          || jcs(envelope).size() > std::min(a_.limits_.scopedResponseMaxBytes, Limits{}.scopedResponseMaxBytes)) throw Refusal(code::tooLarge);
    }
    recordResult(result);
    commitAndPublish();                                                   // 17
    return Admitted{result};
  }

  // 3.3 in the open transaction: a replica locks its row, inserted again at last_n 0 when a push's 409 deleted it
  // (§6.2 step 3), and re-checks its turn, the account first; a call locks its requestId.
  std::optional<OutOfTurn> lockOrigin() {
    if (const ReplicaOrigin* origin = replica()) {
      const Turn turn = store().bindReplica(*txn_, origin->replica, origin->account, now_).turnOf(origin->account, origin->n);
      if (turn != Turn::next) return OutOfTurn{turn};
    }
    if (const CallPart* part = call()) store().lockRequest(*txn_, caller_.account, part->requestId);
    return std::nullopt;
  }

  void seeScopes(const std::set<ScopeKey>& keys) {
    if (!keys.empty()) known_.see(keys, store().scopes(*txn_, keys));
  }

  // A reading builder, made again while a scope it read beside the locks moved; the step of the run admitted is kept.
  std::optional<Json::Value> build(const ReadingBuilder& builder) {
    return readAsOfOneMoment([&](KnownRows& rows) {
      ReadingBuild run(rows);
      std::optional<Json::Value> wire = builder(run);
      beforeCommit_ = run.stepBeforeCommit();
      return wire;
    });
  }

  // A locked builder records no head, and what the locks hold cannot move before commit: run once, its throw standing.
  std::optional<Json::Value> build(const LockedBuilder& builder) {
    LockedBuild run(*txn_);
    std::optional<Json::Value> wire = builder(run);
    beforeCommit_ = run.stepBeforeCommit();
    return wire;
  }

  // `read` as of one moment: run again while a head it read moved, KnownRows::kReads times; a throw stands where none did.
  template <typename Read>
  std::invoke_result_t<const Read&, KnownRows&> readAsOfOneMoment(const Read& read) {
    std::set<ScopeKey> moved;
    for (int made = 0; made < KnownRows::kReads; ++made) {
      KnownRows rows(a_.catalog_, store(), *txn_, known_);
      try {
        auto told = read(rows);
        moved = rows.moved();
        if (moved.empty()) return told;
      } catch (...) {
        const std::exception_ptr thrown = std::current_exception();
        try {
          moved = rows.moved();
        } catch (...) {
          std::rethrow_exception(thrown);
        }
        if (moved.empty()) std::rethrow_exception(thrown);
      }
    }

    std::string named;
    for (const ScopeKey& key : moved) named += (named.empty() ? "" : ", ") + key.text();
    throw ScopeMoved("the scopes read beside their heads moved under each of " + std::to_string(KnownRows::kReads) +
                     " reads; under the last: " + named);
  }

  void holdScope(const ScopeLock& lock) { known_.hold(lock, store().lockScope(*txn_, lock)); }

  // What access to the intent's scope and its argument trees hangs on. A product scope is its account's by name.
  std::set<ScopeKey> namedTrees() const {
    const std::vector<ScopeKey> trees = argumentTrees();
    std::set<ScopeKey> named{trees.begin(), trees.end()};
    if (scope().kind() == ScopeKind::product) return named;
    named.insert({scope(), scope().governingTree()});
    return named;
  }

  // 3.5, in the one order of every pass (§6.1 step 3): an overlay's tree against its death, then the intent's scope,
  // inserted where it is an absent product or overlay. An argument tree is never locked: step 8 reads it beside its head.
  void lockScopes(const Writable& writes) {
    if (scope().kind() == ScopeKind::overlay) holdScope(ScopeLock::guard(*known_.accessTo(scope()).tree));

    const ScopeLock lock = ScopeLock::write(writes);
    const bool absent = known_.knows(scope()) && !known_.find(scope());
    if (!absent) holdScope(lock);
    if (known_.held(scope()) || scope().kind() == ScopeKind::tree) return;
    const std::optional<std::string> governedBy =
        scope().kind() == ScopeKind::overlay ? std::optional(scope().governingTree().text()) : std::nullopt;
    store().insertScope(*txn_, scope(), caller_.account, governedBy);
    holdScope(lock);
  }

  // Each id a builder spends is one its scope's records could have: minted, and spent by a death.
  void checkReservations() const {
    for (const auto& [name, id] : txn_->reservedSpent()) {
      const TypeDef* type = registry_.type(name);
      if (!caller_.server || !type || type->scope != scope().registryScope() || type->identity != Identity::minted ||
          type->deadRows != DeadRows::spent || !type->origins.server || !id.json().isString() || !type->idPattern ||
          !type->idPattern->matches(id.column()))
        throw Refusal(code::invalid);
    }
  }

  // What 3.4 asks as read and 3.7 again as locked: not-found, scope-dead or forbidden, then the origin rules. A scope
  // that passes is one the intent may wait for.
  Writable checkAccess() const {
    const Access access = known_.accessTo(scope());
    if (!access.write) throw Refusal(access.refusal);
    for (const Delta& delta : intent().d) {
      const Origins& origins = registry_.type(delta.t)->origins;
      if (!(caller_.server ? origins.server : origins.replica)) throw Refusal(code::forbidden);
    }
    if (!intent().cmd) return *access.write;
    const CommandDef& def = *registry_.command(intent().cmd->name);
    if ((def.serverInternal && !caller_.server) || !(caller_.server ? def.origins.server : def.origins.replica)) throw Refusal(code::forbidden);
    return *access.write;
  }

  // 4: the answer the store already holds for this admit, a replayed part included, which writes nothing; otherwise
  // the call's row is running from here, its lease taken, taken over or refreshed in this admit's transaction, so a
  // transient failure of the admit takes it back.
  std::optional<AdmitOutcome> lookUpCall() {
    const CallPart* part = call();
    if (!part) return std::nullopt;
    if (std::optional<AdmitOutcome> answered = storedAnswer(*part)) return answered;
    store().putRequest(*txn_, caller_.account, RequestRow{part->requestId, part->digest, true, std::nullopt, now_});
    return std::nullopt;
  }

  // §6.3 under the call's lock: the call's first admit to run looks the call up (its final result,
  // request-conflict or request-running), and every admit finds its part k when a run of the call stored it.
  std::optional<AdmitOutcome> storedAnswer(const CallPart& part) {
    if (part.looksUp) {
      if (std::optional<Json::Value> answered = callAnswer(part)) return CallAnswered{*answered};
    }
    const std::optional<RequestRow> stored = store().request(*txn_, caller_.account, partId(part));
    if (!stored || !stored->result) return std::nullopt;
    if (stored->digest != part.digest) {
      observeDigestMismatch();
      return CallAnswered{refusedResult(Refused{code::requestConflict, {}})};
    }
    return Replayed{*stored->result};
  }

  // §6.3 step 1's lookup, under the call's lock.
  std::optional<Json::Value> callAnswer(const CallPart& part) {
    const std::optional<RequestRow> row = store().request(*txn_, caller_.account, part.requestId);
    if (!row) return std::nullopt;
    if (row->digest != part.digest) {
      observeDigestMismatch();
      return refusedResult(Refused{code::requestConflict, {}});
    }
    if (!row->running && row->result) return *row->result;
    if (now_ < row->startedAt + a_.limits_.requestLeaseMs) return refusedResult(Refused{code::requestRunning, {}});
    return std::nullopt;
  }

  // 5: every record the deltas, guards, command arguments and restored slots of the intent's scope touch.
  void lockIntentRecords() {
    std::vector<std::pair<std::string, RecordId>> touched;
    for (const Delta& delta : intent().d) touched.emplace_back(delta.t, delta.id);
    for (const Guard& guard : intent().guard) touched.emplace_back(guard.t, guard.id);
    for (const auto& [type, id] : argumentRecords()) {
      if (registry_.type(type)->scope == scope().registryScope()) touched.emplace_back(type, id);
    }
    if (restores()) {
      for (const Json::Value& operation : intent().cmd->args["operations"]) touched.emplace_back(operation["t"].asString(), RecordId(operation["id"]));
    }
    touched.insert(touched.end(), txn_->reservedSpent().begin(), txn_->reservedSpent().end());
    lockRecords(scope(), touched);
  }

  // 5 and 6 for a group of deltas into one scope.
  void admitDeltas(const ScopeKey& into, const std::vector<Delta>& deltas, Source source) {
    std::vector<std::pair<std::string, RecordId>> touched;
    for (const Delta& delta : deltas) touched.emplace_back(delta.t, delta.id);
    lockRecords(into, touched);
    for (const Delta& delta : deltas) {
      changes_->admit(*registry_.type(delta.t), into, delta, source, records_.at(RecordRef{into, delta.t, delta.id}));
    }
  }

  // 7.
  void checkGuardsUnlessReplay() {
    if (intent().cmd && !inverse()) {
      CommandCtx ctx = commandCtx();
      if (a_.catalog_.command(intent().cmd->name).isReplay(ctx)) return;
    }
    std::map<RecordRef, std::optional<Row>> stored;
    for (const Guard& guard : intent().guard) {
      const RecordRef ref{scope(), guard.t, guard.id};
      stored.emplace(ref, records_.at(ref).stored);
    }
    checkGuards(intent(), stored, scope());
  }

  // 8.
  void runCommand() {
    if (!intent().cmd) return;
    CommandCtx ctx = commandCtx();
    if (inverse()) ctx.brokenEvidence = brokenEvidence();
    CommandOutcome outcome = commandAsOfOneMoment([&] { return a_.catalog_.command(intent().cmd->name).run(ctx); });
    if (inverse() && !reportsInverseOutcome(outcome.detail)) throw std::logic_error("an inverse command reports no outcome");
    changes_->setWriteMap(std::move(outcome.write));
    detail_ = std::move(outcome.detail);
    Effects effects{{{scope(), std::move(outcome.deltas)}}};
    for (const IntoScope& into : outcome.into) {
      auto& deltas = effects.byScope[into.scope];
      deltas.insert(deltas.end(), into.deltas.begin(), into.deltas.end());
    }
    admitEffects(effects, Source::command);
  }

  // A command run once, as of one moment: a scope it reads that the admission only sees is read beside its head, and one
  // statement reads those heads again at its end. Where one moved, the attempt is made again whole, KnownRows::kReads
  // times at most, unless a locked builder made its intent; a throw stands where none did.
  template <typename Run>
  std::invoke_result_t<const Run&> commandAsOfOneMoment(const Run& run) {
    KnownRows rows(a_.catalog_, store(), *txn_, known_);
    commandRows_ = &rows;
    std::set<ScopeKey> moved;
    try {
      auto told = run();
      commandRows_ = nullptr;
      moved = rows.moved();
      if (moved.empty()) return told;
    } catch (...) {
      commandRows_ = nullptr;
      const std::exception_ptr thrown = std::current_exception();
      try {
        moved = rows.moved();
      } catch (...) {
        std::rethrow_exception(thrown);
      }
      if (moved.empty()) std::rethrow_exception(thrown);
    }

    const bool remade = !builder_ || std::holds_alternative<const ReadingBuilder*>(*builder_);
    if (remade && made_ < KnownRows::kReads) throw CommandMoved{};
    std::string named;
    for (const ScopeKey& key : moved) named += (named.empty() ? "" : ", ") + key.text();
    throw ScopeMoved("the scopes a command read beside their heads moved by its end in each of " + std::to_string(made_) +
                     " attempts; under the last: " + named);
  }

  // The scopes an inverse command's evidence names (§6.4).
  std::set<ScopeKey> evidenceScopes() const {
    std::set<ScopeKey> named;
    if (!inverse()) return named;
    const Json::Value& evidence = intent().cmd->args["evidence"];
    const auto name = [&](const Json::Value& ref) {
      if (const std::optional<ScopeKey> key = resolve(registry_, ref.asString(), caller_.account)) named.insert(*key);
    };
    for (const Json::Value& owned : evidence["ownedFields"]) name(owned["target"]["scope"]);
    for (const Json::Value& created : evidence["unchangedCreatedRecords"]) name(created["record"]["scope"]);
    for (const Json::Value& created : evidence["unchangedCreatedScopes"]) name(created["scope"]);
    return named;
  }

  // The trees an inverse command's evidence names as created (§6.4), which the call may kill.
  std::set<ScopeKey> createdTrees() const {
    std::set<ScopeKey> trees;
    if (!inverse()) return trees;
    for (const Json::Value& created : intent().cmd->args["evidence"]["unchangedCreatedScopes"]) {
      const std::optional<ScopeKey> key = resolve(registry_, created["scope"].asString(), caller_.account);
      if (key && key->kind() == ScopeKind::tree) trees.insert(*key);
    }
    return trees;
  }

  // The scope a reference of the evidence names, as it stands beside its rows, while it is alive and the caller reads it.
  std::optional<ScopeRow> standing(KnownRows& rows, const std::string& ref) const {
    const std::optional<ScopeKey> key = resolve(registry_, ref, caller_.account);
    const std::optional<ScopeRow> row = key ? rows.head(*key) : std::nullopt;
    if (!row || row->dead) return std::nullopt;
    const std::optional<ScopeRow> tree = key->kind() == ScopeKind::product ? std::nullopt : rows.head(key->governingTree());
    const std::optional<ScopeFacts> facts = tree ? std::optional(tree->facts()) : std::nullopt;
    return accessOf(*key, facts, caller_.account).read ? row : std::nullopt;
  }

  // The first condition an inverse command's evidence breaks against the scopes it names as its caller reads them,
  // all of one moment. A row is read where its scope stands, and with the records of its type the evidence names
  // there; no row lock is asked for, as the lock on a scope its caller owns holds its rows still.
  std::optional<std::string> brokenEvidence() {
    const std::map<std::pair<ScopeKey, std::string>, std::set<RecordId>> named = evidenceIds();
    return readAsOfOneMoment([&](KnownRows& rows) {
      std::map<std::pair<ScopeKey, std::string>, std::map<std::string, Row>> found;
      const EvidenceReader read{
          .row = [&](const std::string& ref, const std::string& type, const RecordId& id) -> std::optional<Row> {
            if (!standing(rows, ref)) return std::nullopt;
            const ScopeKey key = *resolve(registry_, ref, caller_.account);
            const auto [ofType, unread] = found.try_emplace({key, type});
            if (unread) {
              const std::set<RecordId>& ids = named.at({key, type});
              ofType->second = rows.find(key, *registry_.type(type), std::vector<RecordId>(ids.begin(), ids.end()));
            }
            const auto row = ofType->second.find(id.key());
            if (row == ofType->second.end()) return std::nullopt;
            return row->second;
          },
          .seq = [&](const std::string& ref) -> std::optional<Seq> {
            const std::optional<ScopeRow> scope = standing(rows, ref);
            return scope ? std::optional(scope->seq) : std::nullopt;
          },
      };
      return evidenceSkip(read, intent().cmd->args["evidence"], *epoch_);
    });
  }

  // Every record an inverse's evidence names, by its scope and type.
  std::map<std::pair<ScopeKey, std::string>, std::set<RecordId>> evidenceIds() const {
    std::map<std::pair<ScopeKey, std::string>, std::set<RecordId>> ids;
    const auto name = [&](const Json::Value& record) {
      const std::optional<ScopeKey> in = resolve(registry_, record["scope"].asString(), caller_.account);
      if (in) ids[{*in, record["t"].asString()}].insert(RecordId(record["id"]));
    };
    const Json::Value& evidence = intent().cmd->args["evidence"];
    for (const Json::Value& owned : evidence["ownedFields"]) name(owned["target"]);
    for (const Json::Value& created : evidence["unchangedCreatedRecords"]) name(created["record"]);
    return ids;
  }

  // 8's discovery: the rules of every type the intent's deltas write, and of every type a restore writes back, whose
  // checks its deltas trigger; then the command's own.
  std::set<ScopeKey> declaredScopes() {
    std::set<ScopeKey> declared{scope()};
    const CheckCtx ctx{registry_, scopeRow(), caller_, now_, *this, *txn_, intent()};
    std::vector<std::string> written;
    for (const Delta& delta : intent().d) written.push_back(delta.t);
    if (restores()) {
      const std::vector<std::string>& predicts = registry_.command(intent().cmd->name)->predicts;
      written.insert(written.end(), predicts.begin(), predicts.end());
    }
    std::set<TypeRules*> discovered;
    for (const std::string& type : written) {
      TypeRules* rules = a_.catalog_.rules(type);
      if (!rules || !discovered.insert(rules).second) continue;
      declared.merge(rules->discoverEffectScopes(ctx));
    }
    if (intent().cmd) declared.merge(a_.catalog_.command(intent().cmd->name).discoverEffectScopes(commandCtx()));
    return declared;
  }

  // The targets and the scopes an inverse's evidence names, each judged on a read that waits for nothing, locked, and
  // judged again. A target tree no scope has yet is read once more under its governing id: no other create of it is under
  // way from then on, and one that came first is seen.
  void lockEffectScopes() {
    effectScopes_.insert(scope());
    const std::set<ScopeKey> targets = declaredScopes();
    const std::set<ScopeKey> evidence = evidenceScopes();
    std::set<ScopeKey> unknown;
    for (const std::set<ScopeKey>* named : {&targets, &evidence}) {
      for (const ScopeKey& key : *named) {
        if (key.kind() != ScopeKind::product && !known_.knows(key.governingTree())) unknown.insert(key.governingTree());
      }
    }
    seeScopes(unknown);

    std::set<ScopeKey> absent;
    std::vector<std::pair<std::string, RecordId>> governors;
    const TypeDef* governing = registry_.governingType();
    for (const ScopeKey& key : targets) {
      if (key.kind() != ScopeKind::tree || known_.find(key) || known_.hides(key)) continue;
      absent.insert(key);
      if (governing && governing->idSpace == IdSpace::global) governors.emplace_back(governing->name, RecordId(key.treeId()));
    }
    if (!governors.empty()) {
      lockGlobalIds(governors);
      seeScopes(absent);
    }

    const EffectLocks locks = checkEffectAccess(targets, evidence);
    for (const auto& [key, lock] : locks.trees) holdScope(lock);
    for (const auto& [key, lock] : locks.scopes) holdScope(lock);
    checkEffectAccess(targets, evidence);
    effectScopes_ = targets;
    if (!scopedEffects()) return;
    for (const ScopeKey& key : targets) {
      const ScopeRow* row = known_.held(key);
      const std::optional<Seq> seq = row ? std::optional(row->seq) : std::nullopt;
      watermarks_.emplace(key, ScopeWatermark{seq, seq});
    }
  }

  // 8's locks: every tree first, as a death locks a tree before its overlays, then every other scope, each pass
  // ascending. A row is asked for once, in the strongest mode its uses ask.
  struct EffectLocks {
    std::map<ScopeKey, ScopeLock> trees;
    std::map<ScopeKey, ScopeLock> scopes;

    void ask(const ScopeLock& lock) {
      std::map<ScopeKey, ScopeLock>& pass = lock.scope().kind() == ScopeKind::tree ? trees : scopes;
      const auto [asked, first] = pass.emplace(lock.scope(), lock);
      if (!first && asked->second.mode() < lock.mode()) asked->second = lock;
    }
  };

  // A tree an inverse's evidence names as created, which its caller may write, is held as its death would hold it, so
  // no write reaches its owner's overlay of it from then on. A target answers as the caller's intent in it would (§6.4),
  // the first in key order, and an overlay there has its tree guarded; an absent tree waits for step 14, as one hidden
  // from an inverse's caller does. Of the evidence only what the caller may write is held still.
  EffectLocks checkEffectAccess(const std::set<ScopeKey>& targets, const std::set<ScopeKey>& evidence) const {
    EffectLocks locks;
    for (const ScopeKey& key : createdTrees()) {
      if (const Access access = known_.accessTo(key); access.write) locks.ask(ScopeLock::kill(*access.write));
    }
    for (const ScopeKey& key : targets) {
      if (key == scope()) continue;
      if (!resolve(registry_, key.ref(), caller_.account)) throw Refusal(code::invalid);
      if (key.kind() == ScopeKind::tree && !known_.find(key) && (inverse() || !known_.hides(key))) continue;
      const Access access = known_.accessTo(key);
      if (!access.write) throw Refusal(access.refusal);
      locks.ask(ScopeLock::write(*access.write));
      if (key.kind() == ScopeKind::overlay) locks.ask(ScopeLock::guard(*access.tree));
    }
    for (const ScopeKey& key : evidence) {
      if (targets.contains(key)) continue;
      if (const Access access = known_.accessTo(key); access.write) locks.ask(ScopeLock::keep(*access.write));
    }
    return locks;
  }

  void admitEffects(const Effects& effects, Source source) {
    auto admit = [&](const ScopeKey& key, const std::vector<Delta>& deltas) {
      if (!effectScopes_.contains(key)) throw std::logic_error("undeclared effect target");
      for (const Delta& delta : deltas) {
        Json::Value envelope(Json::objectValue);
        envelope["scope"] = key.text();
        envelope["delta"] = effectWire(registry_, key, delta, source == Source::command);
        effectBytes_ += jcs(envelope).size();
        if (effectBytes_ > std::min(a_.limits_.effectMaxBytes, Limits{}.effectMaxBytes)) throw Refusal(code::tooLarge);
      }
      admitDeltas(key, deltas, source);
    };
    if (const auto local = effects.byScope.find(scope()); local != effects.byScope.end()) admit(local->first, local->second);
    for (const auto& [key, deltas] : effects.byScope) {
      if (key != scope()) admit(key, deltas);
    }
  }

  // 9, one pass: its server stamp, then the joins, text merges and the record bound.
  void join() {
    changes_->mint(clock_);
    std::map<RevisionWanted, std::optional<std::string>> revisions;
    for (const RevisionWanted& wanted : changes_->revisionsWanted()) {
      const RecordRef& record = wanted.record;
      revisions.emplace(wanted, a_.catalog_.store(record.t).revisionText(*txn_, record.scope, record.id, wanted.field, wanted.rev));
    }
    std::map<std::string, Seq> seqs;
    for (const auto& [key, row] : known_.held()) seqs.emplace(key.text(), row.seq);
    changes_->join(revisions, seqs);
  }

  // 10: each touched rules object once, in registry order, over all joined scopes.
  void checkProduct() {
    std::set<std::string> touched;
    for (const Change& change : changes_->changes()) touched.insert(change.type->name);
    for (const Delta& delta : intent().d) touched.insert(delta.t);
    Effects appended;
    std::set<TypeRules*> checked;
    for (const TypeDef& type : registry_.types()) {
      TypeRules* rules = touched.contains(type.name) ? a_.catalog_.rules(type.name) : nullptr;
      if (!rules || !checked.insert(rules).second) continue;
      CheckCtx ctx{registry_, scopeRow(), caller_, now_, *this, *txn_, intent()};
      for (const Change& change : changes_->changes()) {
        if (a_.catalog_.rules(change.type->name) == rules) ctx.localScopes.insert(change.scope);
      }
      for (const Delta& delta : intent().d) {
        if (a_.catalog_.rules(delta.t) == rules) ctx.localScopes.insert(scope());
      }
      Effects effects = rules->effects(ctx, changes_->changes());
      for (auto& [key, deltas] : effects.byScope) {
        auto& target = appended.byScope[key];
        target.insert(target.end(), std::make_move_iterator(deltas.begin()), std::make_move_iterator(deltas.end()));
      }
    }
    admitEffects(appended, Source::check);
    join();
  }

  // 10's parent rule.
  void checkParents() {
    std::map<RecordRef, std::optional<Row>> parents;
    for (const RecordRef& parent : changes_->parentsWanted()) {
      lockRecords(parent.scope, {{parent.t, parent.id}});
      parents.emplace(parent, records_.at(parent).stored);
    }
    changes_->checkParents(parents);
  }

  // 11.
  void assignSerials() {
    std::map<std::string, std::optional<std::int64_t>> maxima;
    for (const SerialWanted& wanted : changes_->serialsWanted()) {
      maxima.emplace(wanted.key(), a_.catalog_.store(wanted.type->name).maxSerial(*txn_, wanted.scope, wanted.field, wanted.match));
    }
    changes_->assignSerials(maxima);
  }

  // 12.
  void checkCaps() {
    std::map<std::string, std::map<std::string, std::int64_t>> counters;
    for (const auto& [key, row] : known_.held()) counters.emplace(key.text(), row.counters);
    changes_->checkCaps(counters);
  }

  // A target no scope holds and no governing create here makes is not-found, but for one a scoped command writes nothing
  // into (§6.4).
  void validateMissingScopes() {
    std::set<ScopeKey> created;
    for (const Governed& governed : changes_->lifecycle()) {
      if (governed.created) created.insert(governed.tree);
    }
    for (const ScopeKey& key : effectScopes_) {
      if (known_.held(key) || created.contains(key)) continue;
      const auto changedScopes = changes_->otherScopes();
      if (scopedEffects() && std::find(changedScopes.begin(), changedScopes.end(), key) == changedScopes.end()) continue;
      throw Refusal(code::notFound);
    }
  }

  // 13 for the intent's scope.
  void applyIntentScope() {
    ScopeRow& row = scopeRow();
    std::optional<ScopeWrite> write = changes_->stage(scope(), row.seq, row.counters, row.digest, row.open, a_.catalog_.opening());
    std::set<std::pair<std::string, RecordId>> reservations(txn_->reservedSpent().begin(), txn_->reservedSpent().end());
    if (!reservations.empty() && (!builder_ || !caller_.server)) throw Refusal(code::invalid);
    std::optional<Stamp> stamp;
    for (const auto& [type, id] : reservations) {
      const auto& held = records_.at(RecordRef{scope(), type, id});
      if (held.state.kind == IdState::Kind::foreign || held.typed) throw Refusal(code::idTaken);
      if (held.stored) continue;
      if (write && std::any_of(write->rows.begin(), write->rows.end(), [&](const RowWrite& changed) {
        return changed.type->name == type && changed.id == id;
      })) throw Refusal(code::invalid);
      if (!write) write = ScopeWrite{.scope = scope(), .seq = row.seq + 1, .counters = row.counters, .digest = row.digest, .open = row.open};
      if (!stamp) stamp = clock_.tick(now_);
      const Row spent = spentRow(type, id, stamp, *stamp, write->seq);
      write->spentAdded.push_back(spent);
      write->frameRows.push_back(spent.thin());
    }
    if (write) persist(*write, row);
  }

  // A governing create inserts its tree before that tree's effects are applied.
  void createScopes() {
    for (const Governed& governed : changes_->lifecycle()) {
      if (!governed.created) continue;
      if (scopedEffects() && !watermarks_.contains(governed.tree)) {
        const auto before = store().scope(*txn_, governed.tree);
        watermarks_.emplace(governed.tree, ScopeWatermark{before ? std::optional(before->seq) : std::nullopt, std::nullopt});
      }
      store().insertScope(*txn_, governed.tree, caller_.account, governed.governedBy);
      const auto row = store().scope(*txn_, governed.tree);
      if (!row || row->dead) throw Refusal(code::scopeDead);
      if (row->owner != caller_.account || row->governedBy != governed.governedBy) throw Refusal(code::idTaken);
      known_.create(*row);
      if (scopedEffects()) watermarks_.at(governed.tree).seq = row->seq;
    }
  }

  // 15: the intent's deaths, locked in one order whatever order it names them in: every tree, then every overlay of them.
  void killScopes() {
    std::set<ScopeKey> dying;
    for (const Governed& governed : changes_->lifecycle()) {
      if (!governed.created) dying.insert(governed.tree);
    }
    if (dying.empty()) return;

    if (scopedEffects()) {
      for (const ScopeKey& tree : dying) {
        for (const ScopeKey& key : {tree, ScopeKey::overlay(caller_.account, tree.treeId())}) {
          if (watermarks_.contains(key)) continue;
          const auto row = store().scope(*txn_, key);
          if (row && row->owner == caller_.account && !row->dead) watermarks_.emplace(key, ScopeWatermark{row->seq, row->seq});
        }
      }
    }

    killed_ = store().killTrees(*txn_, dying, now_);
  }

  // 14: the remaining declared scopes, each at its own seq and digest.
  void applyOtherScopes() {
    for (const ScopeKey& key : changes_->otherScopes()) {
      ScopeRow& row = known_.held().at(key);
      if (std::optional<ScopeWrite> write = changes_->stage(key, row.seq, row.counters, row.digest, row.open, a_.catalog_.opening())) {
        persist(*write, row);
      }
    }
  }

  // 13's writes for one scope: its row, its types' rows (remaining rows in ref order, deletions in
  // reverse), its spent ids, and what the live frame carries.
  void persist(const ScopeWrite& write, ScopeRow& row) {
    row.seq = write.seq;
    row.counters = write.counters;
    row.digest = write.digest;
    row.open = write.open;
    store().saveScope(*txn_, row);
    if (scopedEffects()) watermarks_.at(write.scope).seq = write.seq;
    const std::vector<const TypeDef*>& order = a_.catalog_.applyOrder();
    auto applyWhere = [&](const TypeDef* type, bool remaining) {
      std::vector<RowWrite> rows;
      for (const RowWrite& rowWrite : write.rows) {
        if (rowWrite.type == type && rowWrite.after.has_value() == remaining) rows.push_back(rowWrite);
      }
      if (!rows.empty()) a_.catalog_.store(type->name).apply(*txn_, write.scope, rows);
    };
    for (const TypeDef* type : order) applyWhere(type, true);
    for (auto type = order.rbegin(); type != order.rend(); ++type) applyWhere(*type, false);
    for (const Row& spent : write.spentAdded) store().addSpent(*txn_, write.scope, spent);
    for (const auto& [type, id] : write.spentRemoved) store().removeSpent(*txn_, write.scope, *registry_.type(type), id);
    published_.push_back(ScopeChange{write.scope, row.owner, write.open, write.seq, write.digest, write.frameRows});
  }

  std::optional<std::vector<WriteEntry>> commandWriteMap() const {
    if (!intent().cmd) return std::nullopt;
    return changes_->writeMap().value_or(std::vector<WriteEntry>{});
  }

  // 16: a replica's result and last_n, or a call's part; the call writes its own result after its last part (§6.3).
  void recordResult(const Json::Value& result) {
    if (const ReplicaOrigin* origin = replica()) {
      store().putResult(*txn_, origin->replica, StoredResult{origin->n, origin->digest, result, 0});
      store().setLastN(*txn_, origin->replica, origin->n);
    }
    if (const CallPart* part = call()) store().putRequest(*txn_, caller_.account, RequestRow{partId(*part), part->digest, false, result, now_});
  }

  // 17: commit, then publish while the owner gate and origin mutex remain held. The
  // intent is admitted once COMMIT returns: a publish that fails is reported, never answered as a fault.
  void commitAndPublish() {
    if (beforeCommit_) beforeCommit_(*txn_);
    if (published_.empty() && killed_.empty()) {
      txn_->commit();
      a_.clock_.fold(clock_.state());
      return;
    }
    CommittedChange change{store().epoch(*txn_), std::move(published_), std::move(killed_)};
    txn_->commit();
    observation_.wrote();
    a_.clock_.fold(clock_.state());
    publicationObservation_ = std::make_unique<WriteObservation>("sync.publish", a_.catalog_.observationProduct(scope().registryScope()), "background", "", &a_.failures_);
    WriteContext publicationContext(*publicationObservation_);
    try {
      a_.feed_.publish(change);
    } catch (const std::exception& error) {
      publicationObservation_->reportFailure(error);
    } catch (...) {
      publicationObservation_->reportUnknownFailure();
      throw;
    }
  }

  // Step R: the refusal is the answer, stored as step 16 stores a result, in a transaction of its own that re-checks
  // the origin as step 3.3 does and looks a call up as step 4 does. A failure of that transaction is classified as
  // any other (§6.6). A server origin without a requestId stores nothing.
  AdmitOutcome answerRefusal(const Refused& refused) {
    const Json::Value result = refusedResult(refused);
    if (!replica() && !call()) return Admitted{result};
    try {
      txn_ = store().begin(TxnMode::write);
      if (std::optional<OutOfTurn> out = lockOrigin()) return *out;
      if (std::optional<AdmitOutcome> answered = lookUpCall()) return *answered;
      recordResult(result);
      txn_->commit();
      return Admitted{result};
    } catch (const std::exception& error) {
      txn_.reset();
      return answerFault(error);
    }
  }

  // §6.6: a transient failure records nothing; a fault is tallied toward poison for a replica, in a transaction
  // that re-checks the origin as step 3.3 does, and ends a server-origin call refused internal: its part k and its
  // row, done, in one transaction, unless the store already holds this admit's answer.
  AdmitOutcome answerFault(const std::exception& error) {
    const bool transient = dynamic_cast<const ScopeLockTimeout*>(&error) || dynamic_cast<const ScopeMoved*>(&error) ||
                           dynamic_cast<const WorkerPoolStopping*>(&error) || a_.store_.classify(error) == FaultClass::transient;
    if (transient) return Retry{Retry::kTransientMs};
    report(error);
    const Json::Value internal = refusedResult(Refused{code::internal, {}});
    if (!replica() && !call()) return Admitted{internal};
    try {
      txn_ = store().begin(TxnMode::write);
      if (std::optional<OutOfTurn> out = lockOrigin()) return *out;
      if (const ReplicaOrigin* origin = replica()) {
        const std::optional<StoredResult> previous = store().storedResult(*txn_, origin->replica, origin->n);
        const int faults = (previous && previous->digest == origin->digest ? previous->faults : 0) + 1;
        if (faults < a_.limits_.kPoison) {
          store().putResult(*txn_, origin->replica, StoredResult{origin->n, origin->digest, std::nullopt, faults});
          txn_->commit();
          return Retry{0};
        }
        store().putResult(*txn_, origin->replica, StoredResult{origin->n, origin->digest, internal, faults});
        store().setLastN(*txn_, origin->replica, origin->n);
        txn_->commit();
        return Admitted{internal};
      }
      const CallPart& part = *call();
      if (std::optional<AdmitOutcome> answered = storedAnswer(part)) return *answered;
      store().putRequest(*txn_, caller_.account, RequestRow{partId(part), part.digest, false, internal, now_});
      store().putRequest(*txn_, caller_.account, RequestRow{part.requestId, part.digest, false, internal, now_});
      txn_->commit();
      return Admitted{internal};
    } catch (const std::exception& second) {
      txn_.reset();
      if (a_.store_.classify(second) == FaultClass::fault) report(second);
      return Retry{Retry::kTransientMs};
    }
  }

  void report(const std::exception& error) {
    if (commandObservation_) commandObservation_->reportFailure(error);
    observation_.reportFailure(error);
  }

  CommandCtx commandCtx() {
    const Json::Value& wire = builtWire_ ? *builtWire_ : wire_;
    if (!epoch_) epoch_ = store().epoch(*txn_);
    return CommandCtx{registry_, scopeRow(), caller_, now_, intent().cmd->args, *this, *txn_, wire["cmd"]["args"], *epoch_};
  }

  // The records a command's `ref<t>` arguments name.
  std::vector<std::pair<std::string, RecordId>> argumentRecords() const {
    std::vector<std::pair<std::string, RecordId>> records;
    if (!intent().cmd) return records;
    const Json::Value& args = intent().cmd->args;
    for (const auto& [name, arg] : registry_.command(intent().cmd->name)->args) {
      if (arg.type == ArgType::ref && args.isMember(name)) records.emplace_back(*arg.ref, RecordId(args[name]));
    }
    return records;
  }

  // 3.5: the trees a command's arguments name through a governing type.
  std::vector<ScopeKey> argumentTrees() const {
    std::vector<ScopeKey> trees;
    for (const auto& [type, id] : argumentRecords()) {
      if (registry_.type(type)->governsTree) trees.push_back(ScopeKey::tree(id.column()));
    }
    return trees;
  }

  void lockGlobalIds(const std::vector<std::pair<std::string, RecordId>>& records) {
    std::set<std::pair<std::string, std::string>> fresh;
    for (const auto& [type, id] : records) {
      if (!lockedIds_.contains(globalIdOf(type, id))) fresh.insert(globalIdOf(type, id));
    }
    if (fresh.empty()) return;
    store().lockIds(*txn_, {fresh.begin(), fresh.end()});
    lockedIds_.insert(fresh.begin(), fresh.end());
  }

  // The records of one type a pass asks for, as their scope holds them: its typed rows and its spent ids.
  struct Held {
    const TypeDef& type;
    std::vector<RecordId> ids;
    std::map<std::string, Row> typed;
    std::map<std::string, Row> spent;

    std::vector<RecordId> absent() const {
      std::vector<RecordId> absent;
      std::copy_if(ids.begin(), ids.end(), std::back_inserter(absent), [this](const RecordId& id) { return !typed.contains(id.key()) && !spent.contains(id.key()); });
      return absent;
    }
  };

  // Step 5 for a group of records of one scope, whose own lock its caller holds: each type's typed rows FOR UPDATE and
  // its spent ids, types in registry order and ids ascending. A global id none of them holds is locked with every other
  // of the group, and only then looked up elsewhere (§4.2): the scope's lock already keeps every writer off what it
  // holds. A missing scope holds no record.
  void lockRecords(const ScopeKey& in, const std::vector<std::pair<std::string, RecordId>>& touched) {
    std::vector<Held> read;
    std::vector<std::pair<std::string, RecordId>> claimed;
    for (const TypeDef& type : registry_.types()) {
      std::set<RecordId> fresh;
      for (const auto& [name, id] : touched) {
        if (name == type.name && !records_.contains(RecordRef{in, name, id})) fresh.insert(id);
      }
      if (fresh.empty()) continue;
      Held held{type, {fresh.begin(), fresh.end()}, {}, {}};
      if (known_.held(in)) {
        held.typed = a_.catalog_.store(type.name).rows(*txn_, in, held.ids, RowLock::update);
        if (type.deadRows == DeadRows::spent) held.spent = store().spentIn(*txn_, in, type, held.ids);
      }
      if (type.idSpace == IdSpace::global) {
        for (const RecordId& id : held.absent()) claimed.emplace_back(type.name, id);
      }
      read.push_back(std::move(held));
    }
    lockGlobalIds(claimed);
    for (Held& held : read) composeRecords(in, held);
  }

  // Each record's id state (§4.2). An id absent here is asked for live first and spent second: a death moves it from the
  // one table to the other, so read the other way round it could be missed in both.
  void composeRecords(const ScopeKey& in, Held& held) {
    const TypeDef& type = held.type;
    const std::vector<RecordId> absent = held.absent();
    std::set<std::string> elsewhere;
    if (type.idSpace == IdSpace::global && !absent.empty()) {
      elsewhere = a_.catalog_.store(type.name).elsewhere(*txn_, in, absent);
      if (type.deadRows == DeadRows::spent) elsewhere.merge(store().spentElsewhere(*txn_, in, type, absent));
    }
    const auto take = [](std::map<std::string, Row>& rows, const RecordId& id) {
      const auto found = rows.find(id.key());
      return found == rows.end() ? std::optional<Row>() : std::optional<Row>(std::move(found->second));
    };
    for (const RecordId& id : held.ids) {
      std::optional<Row> typed = take(held.typed, id);
      std::optional<Row> spent = take(held.spent, id);
      std::optional<std::optional<std::string>> governed;
      if (type.governsTree && !typed && !spent) {
        if (const std::optional<ScopeRow> tree = store().scope(*txn_, ScopeKey::tree(id.column()))) governed = tree->governedBy;
      }
      records_.insert_or_assign(RecordRef{in, type.name, id},
                                Locked::compose(type, in, id, std::move(typed), std::move(spent), elsewhere.contains(id.key()), governed));
    }
  }

  Admission& a_;
  const Registry& registry_;
  const Origin& origin_;
  const Json::Value& wire_;
  std::optional<Json::Value> builtWire_;
  std::optional<std::string> epoch_;
  const Ms now_;
  const Sender caller_;
  KnownScopes known_;
  const int made_;
  std::optional<Builder> builder_;
  KnownRows* commandRows_ = nullptr;
  std::function<void(SyncTxn&)> beforeCommit_;
  WriteObservation observation_;
  WriteContext context_;
  std::unique_ptr<WriteObservation> commandObservation_;
  std::unique_ptr<WriteObservation> publicationObservation_;
  std::unique_ptr<WriteObservation> digestObservation_;
  HlcClock clock_{"srv"};
  std::optional<Shaped> shaped_;
  std::unique_ptr<SyncTxn> txn_;
  std::map<ScopeKey, ScopeWatermark> watermarks_;
  std::set<std::pair<std::string, std::string>> lockedIds_;
  std::map<RecordRef, Locked> records_;
  std::optional<ChangeSet> changes_;
  Json::Value detail_;
  std::vector<ScopeChange> published_;
  std::vector<ScopeKey> killed_;
  std::set<ScopeKey> effectScopes_;
  std::size_t effectBytes_ = 0;
};

Admission::Admission(const SyncCatalog& catalog, SyncStore& store, ChangeFeed& feed, ServerClock& clock, FailureReporter& failures, Limits limits)
    : catalog_(catalog), store_(store), feed_(feed), clock_(clock), failures_(failures), limits_(limits) {}

// An attempt whose command read a scope that moved is made again whole; the last one made answers it (§6.1 step 8).
AdmitOutcome Admission::admit(const Origin& origin, const Json::Value& intent, Ms serverNow) {
  for (int made = 1;; ++made) {
    try {
      return Attempt(*this, origin, intent, serverNow, made).run();
    } catch (const CommandMoved&) {
    }
  }
}

AdmitOutcome Admission::admitBuilt(const ServerOrigin& origin, const Json::Value& scopeIntent, Ms serverNow, const ReadingBuilder& builder) {
  const Origin server = origin;
  for (int made = 1;; ++made) {
    try {
      return Attempt(*this, server, scopeIntent, serverNow, made, Attempt::Builder{&builder}).run();
    } catch (const CommandMoved&) {
    }
  }
}

AdmitOutcome Admission::admitBuilt(const ServerOrigin& origin, const Json::Value& scopeIntent, Ms serverNow, const LockedBuilder& builder) {
  const Origin server = origin;
  return Attempt(*this, server, scopeIntent, serverNow, 1, Attempt::Builder{&builder}).run();
}

std::unique_lock<std::timed_mutex> Admission::takeStripe(const Writable& writes) {
  const ScopeKey& scope = writes.scope();
  std::unique_lock<std::timed_mutex> stripe(catalog_.scopeMutex(scope), std::defer_lock);
  if (!stripe.try_lock_for(std::chrono::milliseconds(limits_.lockTimeoutMs))) throw ScopeLockTimeout("the scope " + scope.text() + " stayed locked");
  return stripe;
}

std::unique_lock<std::timed_mutex> Admission::takeOwner(const UserId& owner) {
  std::unique_lock<std::timed_mutex> gate(catalog_.ownerMutex(owner), std::defer_lock);
  if (!gate.try_lock_for(std::chrono::milliseconds(limits_.lockTimeoutMs))) throw ScopeLockTimeout("owner admission stayed locked");
  return gate;
}

}
