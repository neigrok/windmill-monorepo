#pragma once

#include "platform/adapters/postgres/PgAuthRepository.h"

namespace wm {

// Every roadmap row an account owns that no foreign key to users cascades from: in roadmap's own tables, which the
// server no longer writes, its trees with all they hold, everyone's progress on them included, and its own progress
// anywhere. Its activity and cards go with them. The engine's rows go with the account's scopes, and with them the
// overlays other accounts keep of its roadmaps (PgAuthRepository::eraseAccount).
AccountErasure roadmapAccountErasure();

}
