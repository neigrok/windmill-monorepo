#include "products/journal/application/EchoSweep.h"

#include "platform/ai_service/AiText.h"
#include "platform/application/WriteObservation.h"
#include "products/journal/domain/Passage.h"
#include "products/journal/domain/SpanReconcile.h"

#include <trantor/utils/Logger.h>

#include <algorithm>
#include <cstdio>
#include <exception>
#include <map>
#include <optional>
#include <set>
#include <string>
#include <stdexcept>
#include <utility>
#include <vector>

namespace wm {

namespace {
// The repair cadence. Re-deriving an unchanged page is prevented by its stamps, not by the cadence.
constexpr double kEchoTickSeconds = 6.0 * 60.0 * 60.0;
constexpr double kEchoFirstTickSeconds = 60.0;
constexpr std::uint64_t kEchoLookbackMs = 24ull * 60 * 60 * 1000;

// The static names Sentry is told a page's fault under: an unsettled step, a pass the AI service would not take, and an
// answer no background call should get. Each is an Issue of its own.
constexpr std::string_view kDeriveIssue = "journal.echo.derive";
constexpr std::string_view kPassIssue = "journal.echo.pass_refused";
constexpr std::string_view kUnexpectedIssue = "journal.echo.unexpected_answer";

// What a step's failure does to the page and the pass (echoes-on-ai-service.md §4, §5): the word the step failed with —
// the AI service's stop or code, its client's `unreachable` or `unreadable`, or the adapter's `unreadable` — onto the
// queue's outcome, how much of the pass it stops, and the name Sentry is told it under, empty for a log line alone. An
// unsettled page counts an attempt; a deferred one (`budgetLimited`) counts none and stays due. A call whose answer the
// service no longer holds when a broken stream is asked again (`result_gone`, `call_unknown`) defers its page alone, and
// the next pass asks under a new callId.
struct StepFate {
  // None for a call the client never let leave, the account's Echoes not on: the page is withheld and nothing recorded.
  std::optional<CurationStatus> status;
  EchoHalt halt;
  std::string_view toldAs;
};

StepFate fateOf(const std::string& failure) {
  static const std::map<std::string, StepFate, std::less<>> fates{
      {"declined", {CurationStatus::refused, EchoHalt::page, {}}},
      {"truncated", {CurationStatus::truncated, EchoHalt::page, kDeriveIssue}},
      {"unreadable", {CurationStatus::schemaInvalid, EchoHalt::page, kDeriveIssue}},
      {"tool_calls", {CurationStatus::schemaInvalid, EchoHalt::page, kDeriveIssue}},
      {"provider_failed", {CurationStatus::transport, EchoHalt::page, kDeriveIssue}},
      {"provider_rejected", {CurationStatus::transport, EchoHalt::page, kDeriveIssue}},
      {"invalid_request", {CurationStatus::transport, EchoHalt::page, kDeriveIssue}},
      {"too_large", {CurationStatus::transport, EchoHalt::page, kDeriveIssue}},
      {"conflict", {CurationStatus::transport, EchoHalt::page, kDeriveIssue}},
      {"result_gone", {CurationStatus::budgetLimited, EchoHalt::page, {}}},
      {"call_unknown", {CurationStatus::budgetLimited, EchoHalt::page, {}}},
      {"subject_exhausted", {CurationStatus::budgetLimited, EchoHalt::account, {}}},
      {"concurrency_exhausted", {CurationStatus::budgetLimited, EchoHalt::account, {}}},
      {"rate_limited", {CurationStatus::budgetLimited, EchoHalt::account, {}}},
      {"background_exhausted", {CurationStatus::budgetLimited, EchoHalt::pass, {}}},
      {"busy", {CurationStatus::budgetLimited, EchoHalt::pass, {}}},
      {"paused", {CurationStatus::budgetLimited, EchoHalt::pass, {}}},
      {"accounting_unavailable", {CurationStatus::budgetLimited, EchoHalt::pass, {}}},
      {"provider_unavailable", {CurationStatus::budgetLimited, EchoHalt::pass, {}}},
      {"unreachable", {CurationStatus::budgetLimited, EchoHalt::pass, {}}},
      // A person's free pools: a server pass never draws on them, so meeting one means the service took it for a person's.
      {"free_month_exhausted", {CurationStatus::budgetLimited, EchoHalt::pass, kUnexpectedIssue}},
      {"free_day_exhausted", {CurationStatus::budgetLimited, EchoHalt::pass, kUnexpectedIssue}},
      {std::string(kFeatureUnasked), {std::nullopt, EchoHalt::account, {}}},
      {std::string(kFeatureOff), {std::nullopt, EchoHalt::account, {}}},
  };
  const auto fate = fates.find(failure);
  if (fate != fates.end()) return fate->second;
  if (failure.starts_with("pass_")) return {CurationStatus::budgetLimited, EchoHalt::pass, kPassIssue};
  return {CurationStatus::budgetLimited, EchoHalt::pass, kUnexpectedIssue};
}

// A page on its line: derived, settled by a refusal, deferred, or failed with an attempt counted.
std::string lineOutcome(CurationStatus status) {
  switch (status) {
    case CurationStatus::ok:
    case CurationStatus::emptyOk: return "ok";
    case CurationStatus::refused: return "refused";
    case CurationStatus::budgetLimited: return "budget_limited";
    case CurationStatus::transport:
    case CurationStatus::truncated:
    case CurationStatus::schemaInvalid: return "failed";
  }
  throw std::logic_error("a curation status outside the queue's");
}

// Disjoint counters: work delivered, work still owed, work that never will be, and work its account has not allowed.
void countPage(EchoSweepReport& report, const std::optional<CurationOutcome>& outcome) {
  if (!outcome) {
    ++report.pagesWithheld;
    return;
  }

  switch (outcome->status) {
    case CurationStatus::ok:
    case CurationStatus::emptyOk: ++report.pagesDerived; return;
    case CurationStatus::refused: ++report.pagesRefused; return;
    case CurationStatus::budgetLimited: ++report.pagesDeferred; return;
    case CurationStatus::transport:
    case CurationStatus::truncated:
    case CurationStatus::schemaInvalid: ++report.pagesFailed; return;
  }
}
}

EchoSweep::EchoSweep(EchoRepository& echoes, AiConsentRepository& consent, Segmenter& segmenter, Embedder& embedder,
                     Curator& curator, Clock& clock, SelectionRules rules, SweepBudget budget)
    : echoes_(echoes), consent_(consent), segmenter_(segmenter), embedder_(embedder), curator_(curator), clock_(clock),
      rules_(std::move(rules)), budget_(budget),
      heartbeat_("journal-echo", "journal") {}

void EchoSweep::start() {
  heartbeat_.start(kEchoFirstTickSeconds, kEchoTickSeconds, [this] {
    const std::uint64_t now = clock_.nowMs();
    const EchoSweepReport report = run(now - kEchoLookbackMs);
    if (report.pagesDerived > 0 || report.pagesFailed > 0 || report.pagesRefused > 0 || report.pagesDeferred > 0 ||
        report.pagesWithheld > 0 || report.accountsWithheld > 0)
      LOG_INFO << "journal echo: " << report.usersScanned << " users, " << report.pagesDerived
               << " pages, " << report.passagesEmbedded << " passages, " << report.echoesWritten
               << " echoes, " << report.triggersSkippedRefrain << " refrains, "
               << report.inboundEnqueued << " inbound, " << report.pagesFailed << " failed, "
               << report.pagesRefused << " refused, " << report.pagesDeferred << " deferred ("
               << report.pagesMoved << " moved during the pass), "
               << report.pagesWithheld << " withheld, " << report.unitsDiscarded
               << " units discarded, " << report.pagesOverBudget << " over budget, " << report.accountsStopped
               << " accounts stopped, " << report.accountsWithheld << " accounts withheld"
               << (report.passStoppedBy.empty() ? "" : ", pass stopped by " + report.passStoppedBy);
  });
  const bool armed =
      segmenter_.configured() && embedder_.configured() && curator_.configured();
  LOG_INFO << "journal echo: repair heartbeat armed, first sweep in " << kEchoFirstTickSeconds
           << "s (" << (armed ? "segmenter + embedder + curator configured" : "unwired — dark")
           << ")";
}

void EchoSweep::runAsync(std::uint64_t sinceMs, std::function<void(EchoSweepReport)> done,
                         bool rejudgeAll) {
  heartbeat_.queue([this, sinceMs, rejudgeAll, done = std::move(done)] {
    // `done` fires on every path.
    try {
      done(run(sinceMs, rejudgeAll));
    } catch (const std::exception& error) {
      reportCurrentWriteFailure(error);
      done(EchoSweepReport{});
    } catch (...) {
      reportCurrentUnknownWriteFailure();
      done(EchoSweepReport{});
    }
  });
}

PipelineVersions EchoSweep::versions() const {
  // The judging half is the curator's identity plus the selection knobs.
  return PipelineVersions{segmenter_.version(), embedder_.version(),
                          judgeVersion(curator_.version(), rules_)};
}

EchoSweepReport EchoSweep::derivePage(const UserId& user, const LocalDate& day) {
  return observed("journal.echo.derive_page", [&](EchoSweepReport& report) {
    ++report.usersScanned;

    if (!consent_.load(user).isOn(AiFeature::echoes)) {
      ++report.pagesWithheld;
      ++report.accountsWithheld;
      return;
    }

    const std::uint64_t corpusStamp = echoes_.corpusStamp(user);
    const std::optional<DuePage> page = echoes_.duePage(user, day, corpusStamp, versions());
    if (!page) return;

    const Derivation settled = settlePage(user, *page, corpusStamp, report);
    countPage(report, settled.outcome);
    if (!settled.outcome) ++report.accountsWithheld;
    else if (settled.halt == EchoHalt::account) ++report.accountsStopped;
    if (settled.halt == EchoHalt::pass) report.passStoppedBy = settled.failure;
  });
}

EchoSweepReport EchoSweep::run(std::uint64_t sinceMs, bool rejudgeAll) {
  return observed("journal.echo.sweep", [&](EchoSweepReport& report) {
    const std::vector<EchoUser> wrote = echoes_.activeSince(sinceMs);
    const std::vector<UserId> turnedOn = consent_.turnedOnSince(AiFeature::echoes, sinceMs);

    // An account that turned Echoes on is owed its pages as much as one that wrote, so both are scanned, each once.
    std::vector<UserId> scanned;
    std::set<std::string> seen;
    for (const EchoUser& writer : wrote)
      if (seen.insert(writer.user.str()).second) scanned.push_back(writer.user);
    for (const UserId& account : turnedOn)
      if (seen.insert(account.str()).second) scanned.push_back(account);

    for (const UserId& account : scanned) {
      sweepAccount(account, rejudgeAll ? AccountPages::all : AccountPages::due, report);
      if (!report.passStoppedBy.empty()) return;
    }
  });
}

void EchoSweep::turnedOn(const UserId& account) {
  {
    std::lock_guard guard{catchingUpLock_};
    if (!catchingUp_.insert(account.str()).second) return;
  }

  WriteContext fresh{freshWriteRequestId()};
  heartbeat_.queue([this, account] {
    {
      std::lock_guard guard{catchingUpLock_};
      catchingUp_.erase(account.str());
    }
    observed("journal.echo.catch_up",
             [&](EchoSweepReport& report) { sweepAccount(account, AccountPages::newestDueFirst, report); });
  });
}

EchoSweepReport EchoSweep::observed(std::string operation, const std::function<void(EchoSweepReport&)>& work) {
  WriteObservation observation{std::move(operation), "journal", "background"};
  WriteContext context{observation};
  const auto writes = observation.writeCount();
  try {
    EchoSweepReport report;
    // Any boundary missing makes the pass a no-op rather than an error: no row is written and every page stays due.
    if (!segmenter_.configured() || !embedder_.configured() || !curator_.configured()) {
      observation.skip();
      return report;
    }

    work(report);

    const bool withheld = report.pagesWithheld > 0 || report.accountsWithheld > 0;
    const bool settled = report.pagesDerived > 0 || report.pagesRefused > 0;
    if (!report.passStoppedBy.empty()) observation.code(report.passStoppedBy);
    if (report.pagesFailed > 0) observation.finish("failed");
    else if (report.pagesDeferred > 0) observation.finish("budget_limited");
    else if (withheld && !settled) observation.succeed("withheld");
    else if (observation.writeCount() == writes) observation.skip();
    else observation.finish(report.pagesRefused > 0 ? "refused" : "ok");
    return report;
  } catch (const std::exception& error) {
    observation.fail(error);
    throw;
  } catch (...) {
    observation.failUnknown();
    throw;
  }
}

void EchoSweep::sweepAccount(const UserId& user, AccountPages taken, EchoSweepReport& report) {
  ++report.usersScanned;

  if (!consent_.load(user).isOn(AiFeature::echoes)) {
    ++report.accountsWithheld;
    return;
  }

  // Read once and carried through the user's whole pass.
  const std::uint64_t corpusStamp = echoes_.corpusStamp(user);

  std::vector<DuePage> pages;
  switch (taken) {
    case AccountPages::due:
      pages = echoes_.duePages(user, corpusStamp, versions());
      break;
    case AccountPages::newestDueFirst:
      pages = echoes_.duePages(user, corpusStamp, versions());
      std::reverse(pages.begin(), pages.end());
      break;
    case AccountPages::all:
      pages = echoes_.allPages(user);
      break;
  }
  if (static_cast<int>(pages.size()) > budget_.pagesPerUser) {
    report.pagesOverBudget += static_cast<int>(pages.size()) - budget_.pagesPerUser;
    pages.erase(pages.begin() + budget_.pagesPerUser, pages.end());
  }

  // A page derived this pass may have moved text other pages reach into, so the reverse edge is
  // walked in the same pass, budgeted.
  std::set<std::string> queued;
  for (const DuePage& page : pages) queued.insert(page.day.iso());

  for (std::size_t i = 0; i < pages.size(); ++i) {
    const DuePage page = pages[i];
    const Derivation settled = settlePage(user, page, corpusStamp, report);
    countPage(report, settled.outcome);
    // The account's own refusal ends its part of the pass, and the service's ends all of it; every page not yet asked
    // stays due, with no attempt counted.
    if (!settled.outcome) {
      ++report.accountsWithheld;
      return;
    }
    if (settled.halt == EchoHalt::account) {
      ++report.accountsStopped;
      return;
    }
    if (settled.halt == EchoHalt::pass) {
      report.passStoppedBy = settled.failure;
      return;
    }
    // Walked on settled, not on success: a refused page replaced its own spans before the
    // curator was ever asked.
    if (!isSettled(settled.outcome->status)) continue;

    int enqueued = 0;
    for (const LocalDate& inbound : echoes_.inboundPages(user, page.day)) {
      if (enqueued >= budget_.inboundPerPage) break;
      if (!queued.insert(inbound.iso()).second) continue;
      // Read here because duePages did not name it: its own body never moved. A day the writer
      // has no page on is skipped.
      const std::optional<DuePage> body = echoes_.pageAt(user, inbound);
      if (!body) continue;
      pages.push_back(*body);
      ++enqueued;
      ++report.inboundEnqueued;
    }
  }
}

EchoSweep::Derivation EchoSweep::settlePage(const UserId& user, const DuePage& page, std::uint64_t corpusStamp,
                                            EchoSweepReport& report) {
  WriteObservation observation{"journal.echo.derive", "journal", "background"};
  WriteContext context{observation};
  const auto writes = observation.writeCount();
  try {
    Derivation derived = derive(user, page, corpusStamp, report);
    if (!derived.failure.empty()) observation.code(derived.failure);
    // A withheld page's curation stays as it stood; its line tells only of spans it stored before the gate.
    if (!derived.outcome) {
      if (observation.writeCount() == writes) observation.skip();
      else observation.succeed("withheld");
      return derived;
    }

    CurationOutcome& outcome = *derived.outcome;
    if (isSettled(outcome.status)) outcome.versions = versions();
    echoes_.recordCuration(user, page.day, outcome);
    if (isSuccess(outcome.status)) {
      observation.finish();
    } else if (derived.toldAs.empty()) {
      observation.finish(lineOutcome(outcome.status));
    } else {
      if (derived.toldAs != kDeriveIssue) observation.failureOperation(std::string(derived.toldAs));
      observation.fail(std::runtime_error("echo derivation failed"), lineOutcome(outcome.status));
    }
    return derived;
  } catch (const std::exception& error) {
    observation.fail(error);
    throw;
  } catch (...) {
    observation.failUnknown();
    throw;
  }
}

EchoSweep::Derivation EchoSweep::derive(const UserId& user, const DuePage& page, std::uint64_t corpusStamp,
                                        EchoSweepReport& report) {
  CurationOutcome outcome;
  outcome.bodyStampMs = page.bodyStampMs;
  outcome.corpusStamp = corpusStamp;
  // WHAT THIS PASS ACHIEVED, filled in as each step succeeds — not what the build would produce.
  // The difference is money: a dead embedder fails every page at step 3, and a pass that claimed a
  // segment version anyway would look cut when it is not, while a pass that claims none buys the
  // cut it already paid a vendor for again in six hours, and again, forever, producing no echoes.
  // Each string is written by the step that earned it, and storage keeps the ones a failed pass
  // leaves empty rather than clearing them.

  // 1 — cut the page into idea units. A vendor call, made only when the BYTES moved: `bodyMoved`
  // compares storage's digest of the body it cut against this one, so a save that set mood or
  // energy and left the text alone reads false here and buys nothing.
  const std::vector<StoredSpan> stored = echoes_.spansOf(user, page.day);
  std::vector<Passage> fresh;
  if (!page.bodyMoved && !stored.empty()) {
    // Located rather than trusted, so a stale claim cannot produce a passage that is not there.
    std::vector<std::string> texts;
    texts.reserve(stored.size());
    for (const StoredSpan& span : stored) texts.push_back(span.text);
    fresh = locateUnits(page.body, texts);
  } else {
    const Segmentation cut = segmenter_.unitsOf(user, page.body);
    report.unitsDiscarded += cut.discarded;
    // A failed cut is a failed call, never a page with nothing on it.
    if (!cut.ok) {
      const StepFate fate = fateOf(cut.failure);
      if (!fate.status) return {std::nullopt, cut.failure, fate.halt, fate.toldAs};
      outcome.status = *fate.status;
      outcome.error = "segmenter: " + cut.failure;
      // A refusal settles the page, so it ends carrying nothing. The spans are left alone.
      if (outcome.status == CurationStatus::refused) echoes_.clearEchoes(user, page.day);
      return {outcome, cut.failure, fate.halt, fate.toldAs};
    }
    fresh = cut.passages;
  }

  // An empty page is finished, not owed a retry.
  if (fresh.empty()) {
    echoes_.replaceSpans(user, page.day, {}, embedder_.version(), page.body, page.bodyStampMs);
    echoes_.replaceEchoes(user, page.day, CuratedEchoes{curator_.version(), {}});
    outcome.status = CurationStatus::emptyOk;
    return {outcome};
  }

  // 2 — reconcile, so unchanged text keeps its identity however far down the page it moved. It runs
  // BEFORE the embedder rather than after, which is only a reordering because reconciliation needs
  // nothing but text — and it is the whole saving: knowing which passages survived is what lets the
  // next step ask the embedder for the new ones alone. The embed round trip sits between the save
  // and the echo appearing, so this is latency and not only bill.
  std::vector<KnownSpan> known;
  known.reserve(stored.size());
  for (const StoredSpan& span : stored) known.push_back(KnownSpan{span.spanId, span.text});
  const std::vector<IdentifiedPassage> carried = reconcile(known, fresh);

  // 3 — embed what storage cannot already answer. Reuse is gated on the EMBEDDING VERSION, because
  // a cosine between two embedding spaces is meaningless, and on the RAW text rather than the
  // normalised identity reconcile carried the id by, because the vector is a function of the exact
  // bytes the embedder was handed.
  std::map<std::int64_t, const StoredSpan*> reusable;
  for (const StoredSpan& span : stored)
    if (span.embedVersion == embedder_.version()) reusable.emplace(span.spanId, &span);

  std::vector<std::vector<float>> vectors(carried.size());
  std::vector<std::string> texts;
  std::vector<std::size_t> asked;   // where each answer belongs in `vectors`
  for (std::size_t i = 0; i < carried.size(); ++i) {
    const auto held = reusable.find(carried[i].spanId);
    if (carried[i].spanId != 0 && held != reusable.end() &&
        held->second->text == carried[i].passage.text) {
      vectors[i] = held->second->vector;
      continue;
    }
    asked.push_back(i);
    texts.push_back(carried[i].passage.text);
  }
  // A short result is a failed call, never a page with fewer passages. Nothing to ask is not a
  // call at all, so an unchanged page reaches storage without touching the embedder.
  if (!texts.empty()) {
    const std::vector<std::vector<float>> fetched = embedder_.embed(texts);
    if (fetched.size() != texts.size()) {
      outcome.status = CurationStatus::transport;
      outcome.error = "embedder returned " + std::to_string(fetched.size()) + " of " +
                      std::to_string(texts.size());
      return {outcome, "embedder_short", EchoHalt::page, kDeriveIssue};
    }
    for (std::size_t i = 0; i < fetched.size(); ++i) vectors[asked[i]] = fetched[i];
    // What was BOUGHT, not what the page holds: the two differ now, and the gap is the saving.
    report.passagesEmbedded += static_cast<int>(fetched.size());
  }

  std::vector<SpanWrite> writes;
  writes.reserve(carried.size());
  for (std::size_t i = 0; i < carried.size(); ++i)
    writes.push_back(SpanWrite{carried[i].spanId, carried[i].passage, vectors[i]});
  const std::vector<Vectored> written =
      echoes_.replaceSpans(user, page.day, writes, embedder_.version(), page.body, page.bodyStampMs);

  // Storage took nothing, so a save changed the text during this pass. What it holds is the cut of an older text: there
  // is nothing to claim or to ask the curator about, and that save left the page due.
  if (written.empty()) {
    ++report.pagesMoved;
    outcome.status = CurationStatus::budgetLimited;
    outcome.error = "page_moved";
    return {outcome, outcome.error};
  }

  // Recorded HERE and not a line earlier, because these strings are a claim about what is IN
  // STORAGE, not about what this pass attempted. A pass that cut the page and then died at the
  // embedder stored nothing, so claiming a segment_version there would name the grammar that cut
  // units storage does not hold. The body digest above catches that case on its own now — no span
  // carries the new body's hash, so the page still reads as moved — but the claim would be a lie
  // either way, and `segment_version` is the half that answers a GRAMMAR bump rather than an edit.
  // Past this line both are true, so a curate that dies afterwards reads its units back instead of
  // re-buying the cut — which is the whole saving.
  outcome.versions.segment = segmenter_.version();
  outcome.versions.embed = embedder_.version();

  // 4 — retrieve. Reading the corpus back is also how tonight's passages acquire their minted ids.
  const std::vector<Vectored> corpus = echoes_.corpusOf(user, embedder_.version());
  std::vector<Vectored> tonight;
  std::vector<Vectored> history;
  for (const Vectored& span : corpus) {
    if (span.day == page.day) tonight.push_back(span);
    else history.push_back(span);
  }

  std::set<std::pair<std::int64_t, std::int64_t>> waved;
  for (const SpanPair& pair : echoes_.dismissalsOn(user, page.day))
    waved.insert({pair.triggerSpanId, pair.matchSpanId});

  // 5 — select, for the page. `nearestReported` 0: near misses cost another corpus scan.
  const PageSelection selection =
      selectForPage(tonight, history, waved, rules_, budget_.echoesPerPage, 0);
  report.triggersSkippedRefrain += selection.refrains;
  const std::vector<Pairing>& proposed = selection.pairings;

  // What this pass actively refused, before the curator is asked. A stored pairing is retracted
  // only by a judgement about that pair, so only fates that are properties of the pair itself belong
  // here: no shared uncommon word, and the same sentence said again.
  std::vector<SpanPair> structural;
  for (const TriggerTrace& trace : selection.traces)
    for (const CandidateNote& note : trace.notes)
      if (note.fate == Fate::noAnchor || note.fate == Fate::restatement)
        structural.push_back(SpanPair{trace.spanId, note.spanId});

  // Gathered by identity, so a passage two triggers both reached back to is sent once.
  std::map<std::int64_t, Vectored> offered;
  for (const Vectored& span : history)
    for (const Pairing& pairing : proposed)
      if (pairing.matchSpanId == span.spanId) offered.emplace(span.spanId, span);

  if (proposed.empty()) {
    echoes_.replaceEchoes(user, page.day, CuratedEchoes{curator_.version(), {}, structural});
    outcome.status = CurationStatus::emptyOk;
    return {outcome};
  }

  // 6 — curate. `ok == false` is a failed call, not the same as finding nothing.
  std::vector<Vectored> candidates;
  candidates.reserve(offered.size());
  for (const auto& [spanId, span] : offered) candidates.push_back(span);
  const Curation curation = curator_.curate(user, tonight, candidates, proposed);
  if (!curation.ok) {
    const StepFate fate = fateOf(curation.failure);
    if (!fate.status) return {std::nullopt, curation.failure, fate.halt, fate.toldAs};
    outcome.status = *fate.status;
    outcome.error = curation.failure;
    // A refusal settles the page; this page's spans were replaced before the curator was asked.
    if (outcome.status == CurationStatus::refused) echoes_.clearEchoes(user, page.day);
    return {outcome, curation.failure, fate.halt, fate.toldAs};
  }

  // 7 — persist what the curator kept.
  CuratedEchoes curated;
  curated.curatorVersion = curator_.version();
  curated.refused = structural;

  // The day collapse is forward-only, and persistence is additive — so a page that stored two echoes
  // into ONE past day before `maxPerMatchDay` existed would keep both rows forever, and the reader
  // would go on seeing two cards where the write side (a dismissal, a signal) has always addressed
  // one. The loser of a collapse is retracted, but ONLY once its day is actually represented: it is
  // a duplicate of a card that exists, not a pairing anybody refused, so retracting it while the
  // winner was itself rejected would quietly delete the day instead of deduplicating it.
  std::set<std::string> represented;
  for (const EchoRow& row : curated.rows) represented.insert(row.matchDay.iso());
  for (const TriggerTrace& trace : selection.traces)
    for (const CandidateNote& note : trace.notes)
      if (note.fate == Fate::sameDay && represented.count(note.day.iso()))
        curated.refused.push_back(SpanPair{trace.spanId, note.spanId});
  std::map<std::pair<std::int64_t, std::int64_t>, float> cosines;
  for (const Pairing& pairing : proposed)
    cosines[{pairing.triggerSpanId, pairing.matchSpanId}] = pairing.cosine;

  for (const Verdict& verdict : curation.verdicts) {
    // A refusal is recorded as well as a keep, or a stored pairing survives every later judgement.
    if (!verdict.related) {
      curated.refused.push_back(SpanPair{verdict.triggerSpanId, verdict.matchSpanId});
      continue;
    }
    const auto match = offered.find(verdict.matchSpanId);
    const auto cosine = cosines.find({verdict.triggerSpanId, verdict.matchSpanId});
    // A verdict naming a pairing nobody proposed is dropped rather than trusted.
    if (match == offered.end() || cosine == cosines.end()) continue;
    curated.rows.push_back(EchoRow{verdict.triggerSpanId, match->second.day, verdict.matchSpanId,
                                   cosine->second, verdict.relation, verdict.speakerIsSelf});
  }
  echoes_.replaceEchoes(user, page.day, curated);
  report.echoesWritten += static_cast<int>(curated.rows.size());
  outcome.status = curated.rows.empty() ? CurationStatus::emptyOk : CurationStatus::ok;
  return {outcome};
}

}
