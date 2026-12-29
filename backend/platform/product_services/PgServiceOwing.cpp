#include "platform/product_services/PgServiceOwing.h"

#include <utility>

namespace wm::product_services {

PgServiceOwing::PgServiceOwing(std::shared_ptr<PgOwedCalls> calls) : calls_(std::move(calls)) {}

ServiceOwing::Ending PgServiceOwing::credentialsEnded(pqxx::work& txn, const std::vector<std::string>& ids) {
  calls_->oweRevokes(txn, ids);
  return Ending::marked;
}

void PgServiceOwing::accountNamed(pqxx::work& txn, const UserId& account, const std::string& name) {
  calls_->owePut(txn, account, name);
}

void PgServiceOwing::forkFollowed(pqxx::work& txn, const UserId& account, const std::string& source, UnixMs now) {
  calls_->owePlant(txn, account, source, static_cast<std::int64_t>(now));
}

void PgServiceOwing::echoesAnswered(pqxx::work& txn, const UserId& account, const FeatureAnswer& answer) {
  calls_->oweEchoes(txn, account, answer.answer == AiAnswer::on, answer.answeredAtMs);
}

ServiceOwing::Erasure PgServiceOwing::accountEnded(pqxx::work& txn, const UserId& account) {
  calls_->oweErasure(txn, account);
  return Erasure::owed;
}

bool PgServiceOwing::erasureOwed(pqxx::work& txn, const UserId& account) { return calls_->erasureOwed(txn, account); }

std::vector<UserId> PgServiceOwing::erasuresOwed(pqxx::work& txn) { return calls_->erasuresOwed(txn); }

}
