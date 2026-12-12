#pragma once

#include "platform/domain/Auth.h"
#include "platform/domain/Owed.h"

#include <cstdint>
#include <string>
#include <vector>

namespace wm {

// What a revoke's answer leaves of it: `settled` once Apple holds no authorization for the token; `unsealable` for a
// token no seal key of this process opens, which every attempt answers alike until its key is back; `owed` otherwise.
enum class AppleRevokeOutcome { settled, owed, unsealable };

// What Apple's revoke endpoint answered for one refresh token, `answer` a bounded word: `revoked` for its 200, which
// Apple also answers for a token already invalid; Apple's own `error` for a 400 (`invalid_grant`, `invalid_client`, …);
// the status for any other answer; `timeout`, `unreachable`, `tls`, `network` or `bad-reply` for none; `unsealable`
// for a token the seal cannot open, and `unconfigured` or `unsigned` for a client that cannot sign the call, none of
// which reaches Apple. Only `revoked` and `invalid_grant`, a token Apple holds no authorization for, settle it.
struct AppleRevokeAnswer {
  AppleRevokeOutcome outcome = AppleRevokeOutcome::owed;
  std::string answer;
};

// Apple's revoke endpoint, POST /auth/revoke with the opened refresh token and `token_type_hint=refresh_token`. It
// never throws: an answer that is no answer leaves the revoke owed.
struct AppleRevoker {
  virtual ~AppleRevoker() = default;
  virtual AppleRevokeAnswer revoke(const SealedSecret& refreshToken) = 0;
};

// One revoke a deleted Apple door owes, kept until Apple takes it or the backend gives it up, 30 days after it was
// owed, whether or not this process can send it (RetentionStore). It holds the sealed token alone: no account, subject
// or address.
struct OwedAppleRevoke {
  static constexpr std::int64_t kGivenUpAfterMs = 30LL * 24 * 60 * 60 * 1000;

  std::int64_t id = 0;
  SealedSecret refreshToken;
  Owed owed;
};

// The revokes the backend owes Apple: each recorded in the transaction that deleted an Apple door holding a token,
// whatever deleted it — its account's erasure, or the person removing the door.
struct OwedAppleRevokes {
  virtual ~OwedAppleRevokes() = default;
  // At most `limit` revokes due at `nowMs`, the longest owed first.
  virtual std::vector<OwedAppleRevoke> due(std::int64_t nowMs, int limit) = 0;
  // Still owed, as an attempt left it.
  virtual void keep(const OwedAppleRevoke& owed) = 0;
  // Apple took it: the sealed token goes.
  virtual void settle(std::int64_t id) = 0;
};

}
