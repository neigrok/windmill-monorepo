#pragma once

#include "platform/adapters/postgres/PgAuthRepository.h"

namespace wm {

// Every roadmap row an account owns that no foreign key to users cascades from, in both stores: in the engine's, the
// overlays other accounts keep of its roadmaps, their marks on them; in roadmap's own tables, which the server no longer
// writes, its trees with all they hold, everyone's progress on them included, and its own progress anywhere. Its
// activity, cards and tending runs go with them. The engine's rows of the account's own scopes go with those scopes.
AccountErasure roadmapAccountErasure();

}
