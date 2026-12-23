#include "platform/ai_passes/SignServerPass.h"

namespace wm {

std::variant<SignedServerPass, ServerPassRefusal> SignServerPass::run(const std::string& account, AiFeature feature) {
  if (!isUuid(account)) return ServerPassRefusal::accountGone;
  const std::optional<User> user = accounts_.findUserById(UserId{account});
  if (!user || user->deletedAt) return ServerPassRefusal::accountGone;

  const std::optional<FeatureAnswer> answer = consent_.load(user->id).answer(feature);
  if (!answer) return ServerPassRefusal::featureUnasked;
  if (answer->answer == AiAnswer::off) return ServerPassRefusal::featureOff;

  const UnixMs now = clock_.nowMs();
  return SignedServerPass{passes_.serverPass(user->id, static_cast<long long>(now)),
                          now + static_cast<UnixMs>(kAiPassLifetimeMs)};
}

}
