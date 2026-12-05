#include "products/gym/adapters/postgres/PgNotesRepository.h"

#include "platform/adapters/postgres/PgPool.h"
#include "products/gym/adapters/postgres/PgGymRows.h"

#include <pqxx/pqxx>

#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace wm::gym {

namespace {
constexpr std::string_view kNoteColumns =
    "id, user_id, title, body, position, "
    "(extract(epoch from updated_at) * 1000)::bigint AS updated_ms";

// As stored: the column checks carry the entity's three bounds, and a blank title reads as it trims.
template <typename Row>
Note noteFrom(const Row& row) {
  return Note{Stored{},
              NoteId{row["id"].template as<std::string>()},
              UserId{row["user_id"].template as<std::string>()},
              row["title"].template as<std::string>(),
              row["body"].template as<std::string>(),
              row["position"].template as<int>(),
              instantFrom(row["updated_ms"])};
}
}

PgNotesRepository::PgNotesRepository(std::shared_ptr<PgPool> pool) : pool_(std::move(pool)) {}

std::vector<Note> PgNotesRepository::notes(const UserId& user) {
  PgLease conn{*pool_};
  pqxx::work txn{*conn};
  pqxx::result rows = txn.exec_params(
      "SELECT " + std::string(kNoteColumns) + " FROM gym_notes WHERE user_id = $1::uuid ORDER BY position",
      user.str());
  std::vector<Note> notes;
  for (const auto& row : rows) notes.push_back(noteFrom(row));
  return notes;
}

}
