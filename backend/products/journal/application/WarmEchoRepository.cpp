#include "products/journal/application/WarmEchoRepository.h"

#include <utility>

namespace wm {

WarmEchoRepository::WarmEchoRepository(EchoRepository& storage, Clock& clock, std::uint64_t ttlMs)
    : storage_(storage), clock_(clock), ttlMs_(ttlMs) {}

std::vector<Vectored> WarmEchoRepository::corpusOf(const UserId& user,
                                                   const std::string& embedVersion) {
  const std::uint64_t nowMs = clock_.nowMs();
  const std::uint64_t corpusStamp = storage_.corpusStamp(user);
  std::uint64_t writesBefore = 0;
  {
    std::lock_guard<std::mutex> guard{lock_};
    writesBefore = writes_[user.str()];
    auto held = warm_.find(user.str());
    if (held != warm_.end() && held->second.embedVersion == embedVersion &&
        held->second.corpusStamp == corpusStamp &&
        nowMs - held->second.loadedAtMs < ttlMs_) {
      std::vector<Vectored> corpus;
      for (const auto& [day, passages] : held->second.byDay)
        corpus.insert(corpus.end(), passages.begin(), passages.end());
      return corpus;
    }
  }

  // Loaded outside the lock.
  std::vector<Vectored> corpus = storage_.corpusOf(user, embedVersion);

  Warm fresh;
  fresh.embedVersion = embedVersion;
  fresh.corpusStamp = corpusStamp;
  fresh.loadedAtMs = nowMs;
  for (const Vectored& span : corpus) fresh.byDay[span.day.iso()].push_back(span);

  std::lock_guard<std::mutex> guard{lock_};
  ++loads_;

  // Expired entries are dropped here; the read path's TTL check only decides whether a copy is used.
  for (auto it = warm_.begin(); it != warm_.end();) {
    if (it->first != user.str() && nowMs - it->second.loadedAtMs >= ttlMs_) it = warm_.erase(it);
    else ++it;
  }

  // A write landed while the load was in flight: answer this caller, but do not keep it.
  if (writes_[user.str()] != writesBefore) return corpus;
  warm_[user.str()] = std::move(fresh);
  return corpus;
}

std::vector<Vectored> WarmEchoRepository::replaceSpans(const UserId& user, const LocalDate& day,
                                                       const std::vector<SpanWrite>& spans,
                                                       const std::string& embedVersion,
                                                       const std::string& body,
                                                       std::uint64_t bodyStampMs) {
  const std::uint64_t stampBefore = storage_.corpusStamp(user);
  std::vector<Vectored> stored =
      storage_.replaceSpans(user, day, spans, embedVersion, body, bodyStampMs);
  const std::uint64_t stampAfter = storage_.corpusStamp(user);

  std::lock_guard<std::mutex> guard{lock_};
  ++writes_[user.str()];
  auto held = warm_.find(user.str());
  if (held == warm_.end()) return stored;
  // The splice adds this write alone, so it holds only over the copy storage stood at before it: one that another
  // hand moved, or that is in another embedding space, is dropped.
  if (held->second.embedVersion != embedVersion || held->second.corpusStamp != stampBefore) {
    warm_.erase(held);
    return stored;
  }
  if (stampAfter == stampBefore) return stored;
  // An empty write is a page with nothing on it, so the day leaves the corpus.
  if (stored.empty()) held->second.byDay.erase(day.iso());
  else held->second.byDay[day.iso()] = stored;
  held->second.corpusStamp = stampAfter;
  return stored;
}

int WarmEchoRepository::loads() const {
  std::lock_guard<std::mutex> guard{lock_};
  return loads_;
}

int WarmEchoRepository::warmUsers() const {
  std::lock_guard<std::mutex> guard{lock_};
  return static_cast<int>(warm_.size());
}

std::vector<EchoUser> WarmEchoRepository::activeSince(std::uint64_t sinceMs) {
  return storage_.activeSince(sinceMs);
}
std::uint64_t WarmEchoRepository::corpusStamp(const UserId& user) {
  return storage_.corpusStamp(user);
}
std::vector<DuePage> WarmEchoRepository::duePages(const UserId& user, std::uint64_t corpusStamp,
                                                  const PipelineVersions& versions) {
  return storage_.duePages(user, corpusStamp, versions);
}
std::optional<DuePage> WarmEchoRepository::duePage(const UserId& user, const LocalDate& day,
                                                   std::uint64_t corpusStamp,
                                                   const PipelineVersions& versions) {
  return storage_.duePage(user, day, corpusStamp, versions);
}
std::optional<DuePage> WarmEchoRepository::pageAt(const UserId& user, const LocalDate& day) {
  return storage_.pageAt(user, day);
}

std::vector<DuePage> WarmEchoRepository::allPages(const UserId& user) {
  return storage_.allPages(user);
}

std::vector<StoredSpan> WarmEchoRepository::spansOf(const UserId& user, const LocalDate& day) {
  return storage_.spansOf(user, day);
}
std::vector<SpanPair> WarmEchoRepository::dismissalsOn(const UserId& user,
                                                       const LocalDate& triggerDay) {
  return storage_.dismissalsOn(user, triggerDay);
}
void WarmEchoRepository::dismissPair(const UserId& user, const LocalDate& triggerDay,
                                     const LocalDate& matchDay) {
  storage_.dismissPair(user, triggerDay, matchDay);
}
void WarmEchoRepository::dismissPage(const UserId& user, const LocalDate& triggerDay) {
  storage_.dismissPage(user, triggerDay);
}
void WarmEchoRepository::dismissOffer(const UserId& user, const LocalDate& day) {
  storage_.dismissOffer(user, day);
}
void WarmEchoRepository::recordSignal(const UserId& user, const LocalDate& triggerDay,
                                      const LocalDate& matchDay, EchoSignal kind) {
  storage_.recordSignal(user, triggerDay, matchDay, kind);
}
void WarmEchoRepository::recordPageSignal(const UserId& user, const LocalDate& triggerDay,
                                          EchoSignal kind) {
  storage_.recordPageSignal(user, triggerDay, kind);
}
void WarmEchoRepository::replaceEchoes(const UserId& user, const LocalDate& triggerDay,
                                       const CuratedEchoes& curated) {
  storage_.replaceEchoes(user, triggerDay, curated);
}
void WarmEchoRepository::clearEchoes(const UserId& user, const LocalDate& triggerDay) {
  storage_.clearEchoes(user, triggerDay);
}

void WarmEchoRepository::recordCuration(const UserId& user, const LocalDate& day,
                                        const CurationOutcome& outcome) {
  storage_.recordCuration(user, day, outcome);
}
std::vector<LocalDate> WarmEchoRepository::inboundPages(const UserId& user,
                                                        const LocalDate& matchDay) {
  return storage_.inboundPages(user, matchDay);
}
std::vector<EchoView> WarmEchoRepository::echoesFor(const UserId& user, const LocalDate& from,
                                                    const LocalDate& to) {
  return storage_.echoesFor(user, from, to);
}
std::vector<LocalDate> WarmEchoRepository::retiredOffers(const UserId& user, const LocalDate& from,
                                                         const LocalDate& to) {
  return storage_.retiredOffers(user, from, to);
}
int WarmEchoRepository::pagesWritten(const UserId& user) {
  return storage_.pagesWritten(user);
}

}
