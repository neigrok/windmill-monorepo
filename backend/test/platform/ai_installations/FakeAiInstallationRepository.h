#pragma once

#include "platform/ai_installations/AiInstallations.h"

#include <algorithm>
#include <map>
#include <stdexcept>
#include <string>
#include <vector>

namespace wm::fake {

// Installations in memory: each row by its credential's digest, the network every issue and admission was counted under,
// a network's limit counted per digest, and the account each installation is bound to. `fail` makes every call throw a
// message that must never reach a log.
struct FakeAiInstallationRepository : AiInstallationRepository {
  std::map<std::string, AiInstallationRow> rows;
  std::map<std::string, std::string> boundAccounts;
  std::vector<AiInstallationNetwork> issues;
  std::vector<AiInstallationNetwork> admissions;
  bool fail = false;

  std::optional<AiInstallationRow> find(const std::string& digest) override {
    failIfAsked();
    const auto row = rows.find(digest);
    if (row == rows.end()) return std::nullopt;
    return row->second;
  }
  std::optional<std::string> boundAccount(const std::string& installationId) override {
    failIfAsked();
    const auto bound = boundAccounts.find(installationId);
    if (bound == boundAccounts.end()) return std::nullopt;
    return bound->second;
  }
  AiInstallationCode issue(const AiInstallationRow& row, const AiInstallationNetwork& network) override {
    failIfAsked();
    rows.emplace(row.tokenDigest, row);
    issues.push_back(network);
    return AiInstallationCode::Ok;
  }
  AiInstallationCode admit(const std::string& installationId, const std::string&, const AiInstallationNetwork& network,
                           long long) override {
    failIfAsked();
    if (boundAccounts.count(installationId)) return AiInstallationCode::DeviceBound;
    const auto counted = std::count_if(admissions.begin(), admissions.end(),
                                       [&](const AiInstallationNetwork& admitted) { return admitted.digest == network.digest; });
    if (counted >= network.limit) return AiInstallationCode::RateLimited;
    admissions.push_back(network);
    return AiInstallationCode::Ok;
  }
  AiInstallationCode bind(const std::string& installationId, const std::string& accountId, long long) override {
    failIfAsked();
    const auto [bound, inserted] = boundAccounts.emplace(installationId, accountId);
    if (inserted) return AiInstallationCode::Ok;
    return bound->second == accountId ? AiInstallationCode::Replay : AiInstallationCode::DeviceBound;
  }
  void prune(long long) override {}

private:
  void failIfAsked() const {
    if (fail) throw std::runtime_error("PRIVATE installation and request detail");
  }
};

}
