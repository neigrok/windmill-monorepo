#include "platform/application/sync/Admission.h"

#include "platform/application/WorkerPool.h"
#include "platform/application/WriteObservation.h"

#include "platform/domain/sync/Admit.h"
#include "platform/domain/sync/Jcs.h"
#include "platform/domain/sync/Restore.h"
#include "platform/domain/sync/Shape.h"

#include <algorithm>
#include <chrono>
#include <functional>
#include <iterator>
#include <map>
#include <memory>
#include <set>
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
  Attempt(Admission& admission, const Origin& origin, const Json::Value& wire, Ms now, const ServerBuilder* builder = nullptr)
      : a_(admission),
        registry_(admission.catalog_.registry()),
        origin_(origin),
        wire_(wire),
        now_(now),
        caller_{std::visit([](const auto& o) { return o.account; }, origin), std::holds_alternative<ServerOrigin>(origin)}, builder_(builder),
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
        stripe = a_.takeStripe(shaped_->scope);
        clock_ = a_.clock_.copy();
        return admitUnderLock();
      } catch (const ServerBuildAborted&) {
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
    if (key == scope()) return scopeRow_;
    if (const auto locked = scopes_.find(key); locked != scopes_.end()) return locked->second;
    return readScope(key, RowLock::none);
  }

  std::vector<Row> scanScope(const ScopeKey& key, const std::string& type, const FeedQuery& query) override {
    if (missingScopes_.contains(key)) return {};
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

  AdmitOutcome admitUnderLock() {
    txn_ = store().begin(TxnMode::write);                                 // 3.2
    if (std::optional<OutOfTurn> out = lockOrigin()) return *out;         // 3.3
    lockScopes();                                                         // 3.4, 3.5
    checkAccess();                                                        // 3.7
    if (std::optional<AdmitOutcome> answered = lookUpCall()) return *answered;  // 4
    if (builder_) {
      const std::optional<Json::Value> built = (*builder_)(*txn_);
      if (!built && txn_->reservedSpent().empty()) {
        const Json::Value result = okResult(scopeRow_->seq, std::nullopt, {});
        recordResult(result);
        txn_->commit();
        return Admitted{result};
      }
      if (built) {
        builtWire_ = *built;
        observeCommand(*builtWire_);
        Shaped shaped = shapeIntent(registry_, *builtWire_, Sender{caller_.account, true}, now_, a_.limits_.maxSkewMs);
        if (shaped.scope != scope()) throw Refusal(code::invalid);
        shaped_ = std::move(shaped);
        for (const ScopeKey& tree : argumentTrees()) {
          if (!lockedTrees_.contains(tree)) throw Refusal(code::invalid);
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
    discoverEffectScopes();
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
    Json::Value result = okResult(scopeRow_->seq, commandWriteMap(), detail_);  // 16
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

  // 3.4 and 3.5: an overlay's tree held shared; an absent scope a write may create inserted; then, in one
  // ascending pass, the intent's scope row and every tree a command argument names.
  void lockScopes() {
    if (scope().kind() == ScopeKind::overlay) tree_ = store().scope(*txn_, scope().governingTree(), RowLock::keyShare);
    const std::optional<ScopeRow> current = store().scope(*txn_, scope(), RowLock::none);
    if (accessWith(current).create) {
      const std::optional<std::string> governedBy =
          scope().kind() == ScopeKind::overlay ? std::optional(scope().governingTree().text()) : std::nullopt;
      store().insertScope(*txn_, scope(), caller_.account, governedBy);
    }
    std::map<ScopeKey, RowLock> pass{{scope(), RowLock::noKeyUpdate}};
    for (const ScopeKey& tree : argumentTrees()) pass.emplace(tree, RowLock::share);
    for (const auto& [key, mode] : pass) {
      std::optional<ScopeRow> row = store().scope(*txn_, key, mode);
      if (key.kind() == ScopeKind::tree) lockedTrees_.insert(key);
      if (key == scope()) scopeRow_ = std::move(row);
      else if (row) scopes_.emplace(key, std::move(*row));
    }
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

  // 3.7: not-found, scope-dead or forbidden, then the origin rules.
  void checkAccess() {
    const Access access = accessWith(scopeRow_);
    if (!access.write) throw Refusal(access.refusal);
    for (const Delta& delta : intent().d) {
      const Origins& origins = registry_.type(delta.t)->origins;
      if (!(caller_.server ? origins.server : origins.replica)) throw Refusal(code::forbidden);
    }
    if (!intent().cmd) return;
    const CommandDef& def = *registry_.command(intent().cmd->name);
    if ((def.serverInternal && !caller_.server) || !(caller_.server ? def.origins.server : def.origins.replica)) throw Refusal(code::forbidden);
  }

  Access accessWith(const std::optional<ScopeRow>& row) const {
    std::optional<ScopeFacts> facts;
    if (row) facts = row->facts();
    std::optional<ScopeFacts> tree = facts;
    if (scope().kind() == ScopeKind::overlay) tree = tree_ ? std::optional(tree_->facts()) : std::nullopt;
    return accessOf(scope(), facts, tree, caller_.account);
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
    CommandOutcome outcome = a_.catalog_.command(intent().cmd->name).run(ctx);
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

  // A scope other than the intent's as the intent reads it. An inverse command reads a tree without a lock before it
  // locks it, so no lock asks for one its caller cannot read. One read as absent stays so, whatever commits after.
  std::optional<ScopeRow> readScope(const ScopeKey& key, RowLock lock) {
    if (!inverse() || key.kind() != ScopeKind::tree) return store().scope(*txn_, key, lock);
    if (absentTrees_.contains(key)) return std::nullopt;
    std::optional<ScopeRow> seen = readable(store().scope(*txn_, key, RowLock::none));
    if (seen && lock != RowLock::none) seen = readable(store().scope(*txn_, key, lock));
    if (!seen) absentTrees_.insert(key);
    return seen;
  }

  // To an inverse command a tree its caller cannot read is an absent one, from discovery on (§6.4, INV-7(e)).
  std::optional<ScopeRow> readable(std::optional<ScopeRow> tree) const {
    if (!tree || tree->owner == caller_.account) return tree;
    const ScopeFacts facts = tree->facts();
    return accessOf(tree->key, facts, facts, caller_.account).read ? tree : std::nullopt;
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

  // The scope a reference of the evidence names, while it is alive and the caller reads it.
  std::optional<ScopeRow> standing(const std::string& ref) {
    const std::optional<ScopeKey> key = resolve(registry_, ref, caller_.account);
    std::optional<ScopeRow> row = key ? scope(*key) : std::nullopt;
    if (!row || row->dead) return std::nullopt;
    const std::optional<ScopeRow> tree = key->kind() == ScopeKind::overlay ? scope(key->governingTree()) : row;
    const std::optional<ScopeFacts> facts = tree ? std::optional(tree->facts()) : std::nullopt;
    return accessOf(*key, row->facts(), facts, caller_.account).read ? row : std::nullopt;
  }

  // The first condition an inverse command's evidence breaks against the scopes it names as its caller reads them.
  // Each statement sees what committed before it, so a scope no lock holds is judged after the row read in it: what
  // its owner writes once it is closed is never told.
  std::optional<std::string> brokenEvidence() {
    const std::map<std::pair<ScopeKey, std::string>, std::set<RecordId>> named = evidenceIds();
    std::map<std::pair<ScopeKey, std::string>, std::map<std::string, Row>> found;
    const EvidenceReader read{
        .row = [&](const std::string& ref, const std::string& type, const RecordId& id) -> std::optional<Row> {
          const std::optional<ScopeKey> key = resolve(registry_, ref, caller_.account);
          if (!key) return std::nullopt;
          const auto [rows, unread] = found.try_emplace({*key, type});
          if (unread) rows->second = evidenceRows(*key, *registry_.type(type), named.at({*key, type}));
          const auto row = rows->second.find(id.key());
          if (!standing(ref) || row == rows->second.end()) return std::nullopt;
          return row->second;
        },
        .seq = [this](const std::string& ref) -> std::optional<Seq> {
          const std::optional<ScopeRow> named = standing(ref);
          return named ? std::optional(named->seq) : std::nullopt;
        },
    };
    return evidenceSkip(read, intent().cmd->args["evidence"], *epoch_);
  }

  // The records of one type an inverse's evidence names in one scope, a spent id where no typed row holds it. No row
  // lock is asked for: the lock on a scope its caller owns holds its rows still, and any other scope's are read as they
  // stand (§6.1 step 8).
  std::map<std::string, Row> evidenceRows(const ScopeKey& in, const TypeDef& type, const std::set<RecordId>& named) {
    const std::vector<RecordId> ids{named.begin(), named.end()};
    std::map<std::string, Row> rows = a_.catalog_.store(type.name).rows(*txn_, in, ids, RowLock::none);
    if (type.deadRows == DeadRows::spent) rows.merge(store().spentIn(*txn_, in, type, ids));
    return rows;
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
  // checks its deltas trigger; then the command's own. The scopes an inverse's evidence names join the pass that locks
  // them where its caller owns them; any other is never locked, nor its governing id, so no owner waits for a stranger.
  void discoverEffectScopes() {
    effectScopes_.insert(scope());
    std::set<ScopeKey> targets{scope()};
    const CheckCtx ctx{registry_, *scopeRow_, caller_, now_, *this, *txn_, intent()};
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
      targets.merge(rules->discoverEffectScopes(ctx));
    }
    if (intent().cmd) targets.merge(a_.catalog_.command(intent().cmd->name).discoverEffectScopes(commandCtx()));
    std::set<ScopeKey> pass = targets;
    for (const ScopeKey& key : evidenceScopes()) {
      if (targets.contains(key)) continue;
      const std::optional<ScopeRow> seen = readScope(key, RowLock::none);
      if (seen && seen->owner == caller_.account) pass.insert(key);
    }
    std::vector<std::pair<std::string, RecordId>> governors;
    const TypeDef* governing = registry_.governingType();
    if (governing && governing->idSpace == IdSpace::global) {
      for (const ScopeKey& key : targets) {
        if (key != scope() && key.kind() != ScopeKind::product) governors.emplace_back(governing->name, RecordId(key.treeId()));
      }
    }
    lockGlobalIds(governors);
    std::map<ScopeKey, ScopeRow> trees;
    for (const ScopeKey& key : pass) {
      if (key == scope() || key.kind() != ScopeKind::overlay) continue;
      // A tree is locked before its overlay, as its death locks them; one only an evidence overlay leads to is not.
      if (!targets.contains(key) && !pass.contains(key.governingTree())) continue;
      const auto tree = readScope(key.governingTree(), RowLock::keyShare);
      if (tree) trees.emplace(tree->key, *tree);
    }
    for (const ScopeKey& key : pass) {
      if (key == scope()) continue;
      if (!targets.contains(key)) {
        if (const auto row = readScope(key, RowLock::share)) scopes_.insert_or_assign(key, *row);
        continue;
      }
      if (!resolve(registry_, key.ref(), caller_.account)) throw Refusal(code::invalid);
      if (key.kind() != ScopeKind::tree && key.account() != caller_.account) throw Refusal(code::forbidden);
      const auto row = readScope(key, RowLock::noKeyUpdate);
      const std::optional<ScopeFacts> facts = row ? std::optional(row->facts()) : std::nullopt;
      if (key.kind() == ScopeKind::product && row) {
        if (row->owner != caller_.account) throw Refusal(code::forbidden);
        if (row->dead) throw Refusal(code::scopeDead);
      } else if (row || key.kind() == ScopeKind::overlay) {
        // A target answers as the caller's intent in it would, an overlay, stored or not, as its tree.
        std::optional<ScopeFacts> tree = facts;
        if (key.kind() == ScopeKind::overlay) {
          const auto held = trees.find(key.governingTree());
          tree = held == trees.end() ? std::nullopt : std::optional(held->second.facts());
        }
        const Access access = accessOf(key, facts, tree, caller_.account);
        if (!access.write) throw Refusal(access.refusal);
      }
      if (!row) {
        missingScopes_.insert(key);
        continue;
      }
      scopes_.insert_or_assign(key, *row);
    }
    effectScopes_ = targets;
    if (scopedEffects()) {
      watermarks_.emplace(scope(), ScopeWatermark{scopeRow_->seq, scopeRow_->seq});
      for (const ScopeKey& key : targets) {
        if (key == scope()) continue;
        const auto row = scopes_.find(key);
        const std::optional<Seq> seq = row == scopes_.end() ? std::nullopt : std::optional(row->second.seq);
        watermarks_.emplace(key, ScopeWatermark{seq, seq});
      }
    }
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
    std::map<std::string, Seq> seqs{{scope().text(), scopeRow_->seq}};
    for (const auto& [key, row] : scopes_) seqs.emplace(key.text(), row.seq);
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
      CheckCtx ctx{registry_, *scopeRow_, caller_, now_, *this, *txn_, intent()};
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
    std::map<std::string, std::map<std::string, std::int64_t>> counters{{scope().text(), scopeRow_->counters}};
    for (const auto& [key, row] : scopes_) counters.emplace(key.text(), row.counters);
    changes_->checkCaps(counters);
  }

  void validateMissingScopes() {
    std::set<ScopeKey> created;
    for (const Governed& governed : changes_->lifecycle()) {
      if (governed.created) created.insert(governed.tree);
    }
    for (const ScopeKey& key : missingScopes_) {
      if (created.contains(key)) continue;
      const auto changedScopes = changes_->otherScopes();
      if (scopedEffects() && std::find(changedScopes.begin(), changedScopes.end(), key) == changedScopes.end()) continue;
      throw Refusal(code::notFound);
    }
  }

  // 13 for the intent's scope.
  void applyIntentScope() {
    const ScopeRow& row = *scopeRow_;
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
    if (write) persist(*write, *scopeRow_);
  }

  // A governing create inserts its tree before that tree's effects are applied.
  void createScopes() {
    for (const Governed& governed : changes_->lifecycle()) {
      if (!governed.created) continue;
      if (scopedEffects() && !watermarks_.contains(governed.tree)) {
        const auto before = store().scope(*txn_, governed.tree, RowLock::none);
        watermarks_.emplace(governed.tree, ScopeWatermark{before ? std::optional(before->seq) : std::nullopt, std::nullopt});
      }
      store().insertScope(*txn_, governed.tree, caller_.account, governed.governedBy);
      const auto row = store().scope(*txn_, governed.tree, RowLock::none);
      if (!row || row->dead) throw Refusal(code::scopeDead);
      if (row->owner != caller_.account || row->governedBy != governed.governedBy) throw Refusal(code::idTaken);
      scopes_.insert_or_assign(governed.tree, *row);
      if (scopedEffects()) watermarks_.at(governed.tree).seq = row->seq;
    }
  }

  void killScopes() {
    for (const Governed& governed : changes_->lifecycle()) {
      if (governed.created) continue;
      if (scopedEffects()) {
        for (const ScopeKey& key : {governed.tree, ScopeKey::overlay(caller_.account, governed.tree.treeId())}) {
          if (watermarks_.contains(key)) continue;
          const auto row = store().scope(*txn_, key, RowLock::none);
          if (row && row->owner == caller_.account && !row->dead) watermarks_.emplace(key, ScopeWatermark{row->seq, row->seq});
        }
      }
      std::vector<ScopeKey> killed = store().killTree(*txn_, governed.tree, now_);
      killed_.insert(killed_.end(), killed.begin(), killed.end());
    }
    std::sort(killed_.begin(), killed_.end());
    killed_.erase(std::unique(killed_.begin(), killed_.end()), killed_.end());
  }

  // 14: the remaining declared scopes, each at its own seq and digest.
  void applyOtherScopes() {
    for (const ScopeKey& key : changes_->otherScopes()) {
      ScopeRow& row = scopes_.at(key);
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
    const bool transient = dynamic_cast<const ScopeLockTimeout*>(&error) || dynamic_cast<const WorkerPoolStopping*>(&error) ||
                           a_.store_.classify(error) == FaultClass::transient;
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
    return CommandCtx{registry_, *scopeRow_, caller_, now_, intent().cmd->args, *this, *txn_, wire["cmd"]["args"], *epoch_};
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
      if (!missingScopes_.contains(in)) {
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
        if (const std::optional<ScopeRow> tree = store().scope(*txn_, ScopeKey::tree(id.column()), RowLock::none)) governed = tree->governedBy;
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
  const ServerBuilder* builder_;
  WriteObservation observation_;
  WriteContext context_;
  std::unique_ptr<WriteObservation> commandObservation_;
  std::unique_ptr<WriteObservation> publicationObservation_;
  std::unique_ptr<WriteObservation> digestObservation_;
  HlcClock clock_{"srv"};
  std::optional<Shaped> shaped_;
  std::unique_ptr<SyncTxn> txn_;
  std::optional<ScopeRow> tree_;
  std::optional<ScopeRow> scopeRow_;
  std::map<ScopeKey, ScopeRow> scopes_;
  std::map<ScopeKey, ScopeWatermark> watermarks_;
  std::set<ScopeKey> lockedTrees_;
  std::set<std::pair<std::string, std::string>> lockedIds_;
  std::map<RecordRef, Locked> records_;
  std::optional<ChangeSet> changes_;
  Json::Value detail_;
  std::vector<ScopeChange> published_;
  std::vector<ScopeKey> killed_;
  std::set<ScopeKey> effectScopes_;
  std::set<ScopeKey> missingScopes_;
  std::set<ScopeKey> absentTrees_;
  std::size_t effectBytes_ = 0;
};

Admission::Admission(const SyncCatalog& catalog, SyncStore& store, ChangeFeed& feed, ServerClock& clock, FailureReporter& failures, Limits limits)
    : catalog_(catalog), store_(store), feed_(feed), clock_(clock), failures_(failures), limits_(limits) {}

AdmitOutcome Admission::admit(const Origin& origin, const Json::Value& intent, Ms serverNow) {
  return Attempt(*this, origin, intent, serverNow).run();
}

AdmitOutcome Admission::admitBuilt(const ServerOrigin& origin, const Json::Value& scopeIntent, Ms serverNow, const ServerBuilder& builder) {
  const Origin server = origin;
  return Attempt(*this, server, scopeIntent, serverNow, &builder).run();
}

std::unique_lock<std::timed_mutex> Admission::takeStripe(const ScopeKey& scope) {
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
