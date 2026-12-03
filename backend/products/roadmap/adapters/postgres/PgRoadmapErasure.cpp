#include "products/roadmap/adapters/postgres/PgRoadmapErasure.h"

#include <string>

namespace wm {

AccountErasure roadmapAccountErasure() {
  const std::string engine = "SELECT id FROM roadmap_trees WHERE scope_key = 'acct:' || $1::uuid::text || '/roadmap'";
  const std::string owned = "(SELECT id FROM trees WHERE owner_id = $1::uuid UNION " + engine + ")";
  const std::string overlays = "(SELECT key FROM sync_scopes WHERE kind = 'overlay' AND governed_by IN (SELECT 'tree:' || id FROM (" +
                               engine + ") AS roadmaps))";
  return {{
      "DELETE FROM sync_spent WHERE scope_key IN " + overlays,
      "DELETE FROM sync_scopes WHERE key IN " + overlays,
      "DELETE FROM tree_nodes WHERE tree_id IN " + owned,
      "DELETE FROM tree_edges WHERE tree_id IN " + owned,
      "DELETE FROM tree_kinds WHERE tree_id IN " + owned,
      "DELETE FROM tree_og_images WHERE tree_id IN " + owned,
      "DELETE FROM tree_og_videos WHERE tree_id IN " + owned,
      "DELETE FROM tree_ops WHERE tree_id IN " + owned,
      "DELETE FROM node_progress WHERE tree_id IN " + owned + " OR user_id = $1::uuid::text",
      "DELETE FROM tend_runs WHERE tree_id IN " + owned + " OR user_id = $1::uuid",
      "DELETE FROM trees WHERE owner_id = $1::uuid RETURNING id",
  }, {}};
}

}
