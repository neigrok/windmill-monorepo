#include "products/roadmap/adapters/postgres/PgRoadmapErasure.h"

#include <string>

namespace wm {

AccountErasure roadmapAccountErasure() {
  const std::string engine = "SELECT id FROM roadmap_trees WHERE scope_key = 'acct:' || $1::uuid::text || '/roadmap'";
  const std::string owned = "(SELECT id FROM trees WHERE owner_id = $1::uuid UNION " + engine + ")";
  return {{
      "DELETE FROM tree_nodes WHERE tree_id IN " + owned,
      "DELETE FROM tree_edges WHERE tree_id IN " + owned,
      "DELETE FROM tree_kinds WHERE tree_id IN " + owned,
      "DELETE FROM tree_og_images WHERE tree_id IN " + owned,
      "DELETE FROM tree_og_videos WHERE tree_id IN " + owned,
      "DELETE FROM tree_ops WHERE tree_id IN " + owned,
      "DELETE FROM node_progress WHERE tree_id IN " + owned + " OR user_id = $1::uuid::text",
      "DELETE FROM trees WHERE owner_id = $1::uuid RETURNING id",
  }, {}};
}

}
