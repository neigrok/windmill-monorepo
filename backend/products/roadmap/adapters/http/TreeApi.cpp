#include "products/roadmap/adapters/http/TreeApi.h"

#include "platform/adapters/http/Caller.h"
#include "platform/adapters/http/JsonReply.h"
#include "platform/application/WriteObservation.h"
#include "products/roadmap/adapters/json/SubgraphJson.h"
#include "products/roadmap/adapters/json/TreeJson.h"
#include "products/roadmap/application/ActivityFeed.h"
#include "products/roadmap/application/TreeRoom.h"
#include "products/roadmap/domain/Access.h"
#include "products/roadmap/domain/Guides.h"
#include "products/roadmap/domain/OpenedTrees.h"

#include <algorithm>
#include <mutex>

namespace wm {

TreeApi::TreeApi(std::shared_ptr<AuthService> auth, std::shared_ptr<TreeForks> fork, std::shared_ptr<EngineReadModels> engine,
                 std::shared_ptr<FailureReporter> failures)
    : auth_(std::move(auth)), fork_(std::move(fork)), engine_(std::move(engine)), failures_(std::move(failures)) {}

// An absent tree, one this caller may not read, and an infrastructure failure all answer false, so all three become one
// 404 and a failure never tells a stranger which ids are real. The failure alone files an Issue, under one static
// operation.
bool TreeApi::readRecords(const std::string& treeId, const std::optional<UserId>& caller,
                          const std::function<void(const ReadableRoadmap&)>& read) {
  WriteObservation observation{"roadmap.tree.read", "roadmap", "rest", "", failures_.get()};
  WriteContext context{observation};
  try {
    const std::optional<ReadableRoadmap> roadmap = engine_->open(TreeId{treeId}, caller);
    if (roadmap) read(*roadmap);
    observation.skip();
    return roadmap.has_value();
  } catch (const std::exception& error) {
    observation.fail(error);
    return false;
  }
}

void TreeApi::forkTree(const drogon::HttpRequestPtr& req, HttpCallback&& callback, const std::string& treeId) {
  const std::optional<UserId> caller = SentCaller::of(req, *auth_).account();
  if (!caller) {
    callback(error(drogon::k401Unauthorized, "sign in to fork"));
    return;
  }
  std::shared_ptr<Json::Value> json = req->getJsonObject();
  if (json && !json->isObject()) {
    callback(error(drogon::k400BadRequest, "invalid json body"));
    return;
  }
  std::string newId = json ? json->get("id", "").asString() : "";      // optional — minted when absent
  std::string title = json ? json->get("title", "").asString() : "";   // optional — inherited when absent
  if (!newId.empty() && !wellFormedTreeId(newId)) {
    callback(error(drogon::k400BadRequest, "id must be t_ followed by 16 lowercase hex characters", "bad-id"));
    return;
  }
  // The name the copy is asked to carry is held to the bounds a document's title is, before the source is touched.
  if (std::optional<Admission> refusal = admitTitle(title)) {
    callback(error(drogon::k400BadRequest, refusal->reason));
    return;
  }

  // A fork sent with a request key — `requestId` in the body or the Idempotency-Key header — is one fork however often
  // it is sent: a resend after a lost answer or a cut-short copy answers the same new roadmap.
  std::string requestKey = json ? json->get("requestId", "").asString() : "";
  if (requestKey.empty()) requestKey = req->getHeader("Idempotency-Key");
  if (requestKey.size() > 128 || requestKey.find_first_of(std::string("#\0", 2)) != std::string::npos) {
    callback(error(drogon::k400BadRequest, "requestId must be at most 128 characters, holding no \"#\"", "bad-request-id"));
    return;
  }

  TreeForks::Result forked = fork_->fork(TreeId{treeId}, newId, title, *caller,
                                         requestKey.empty() ? std::nullopt : std::optional<std::string>(requestKey));
  if (forked.outcome == TreeForks::Outcome::busy) {
    callback(error(drogon::k503ServiceUnavailable, "the fork could not be made just now; send it again", "busy"));
    return;
  }
  if (forked.outcome == TreeForks::Outcome::requestConflict) {
    callback(error(drogon::k409Conflict, "this requestId was sent before for another fork", "request-conflict"));
    return;
  }
  if (forked.outcome == TreeForks::Outcome::noSource) {
    callback(error(drogon::k404NotFound, "no such tree"));
    return;
  }
  if (forked.outcome == TreeForks::Outcome::conflict) {
    callback(error(drogon::k409Conflict, "a tree with that id already exists"));
    return;
  }
  if (forked.outcome == TreeForks::Outcome::notARoot) {
    callback(jsonResponse(toJson(*forked.notARoot, "a subtree is copied with its root, so fork the root"),
                          drogon::k409Conflict));
    return;
  }

  Json::Value body(Json::objectValue);
  body["seq"] = static_cast<Json::Int64>(0);
  body["data"] = toJson(forked.data);
  callback(jsonResponse(body, drogon::k201Created));
}

void TreeApi::getProgress(const drogon::HttpRequestPtr& req, HttpCallback&& callback, const std::string& treeId) {
  const SentCaller sent = SentCaller::of(req, *auth_);
  if (sent.refused()) {
    callback(refusedCredentials());
    return;
  }
  const std::optional<Json::Value> answer = progressAnswer(treeId, sent.account());
  if (!answer) {
    callback(error(drogon::k404NotFound, "no such tree"));
    return;
  }
  callback(jsonResponse(*answer));
}

std::optional<Json::Value> TreeApi::progressAnswer(const std::string& treeId, const std::optional<UserId>& caller) {
  ShownProgress shown;
  if (!readRecords(treeId, caller, [&](const ReadableRoadmap& roadmap) { shown = engine_->progress(roadmap); })) return std::nullopt;
  return toJson(shown);
}

void TreeApi::getActivity(const drogon::HttpRequestPtr& req, HttpCallback&& callback, const std::string& treeId) {
  Seq since = 0;
  std::size_t limit = 100;
  try {
    if (!req->getParameter("since").empty()) since = std::stoull(req->getParameter("since"));
    if (!req->getParameter("limit").empty()) limit = std::min<std::size_t>(std::stoul(req->getParameter("limit")), 500);
  } catch (const std::exception&) {
    callback(error(drogon::k400BadRequest, "since and limit must be numbers"));
    return;
  }
  const SentCaller sent = SentCaller::of(req, *auth_);
  if (sent.refused()) {
    callback(refusedCredentials());
    return;
  }
  const std::optional<Json::Value> answer = activityAnswer(treeId, sent.account(), since, limit);
  if (!answer) {
    callback(error(drogon::k404NotFound, "no such tree"));
    return;
  }
  callback(jsonResponse(*answer));
}

std::optional<Json::Value> TreeApi::activityAnswer(const std::string& treeId, const std::optional<UserId>& caller, Seq since,
                                                   std::size_t limit) {
  std::vector<ActivityEvent> events;
  if (!readRecords(treeId, caller, [&](const ReadableRoadmap& roadmap) { events = engine_->activity(roadmap, since, limit); }))
    return std::nullopt;

  Json::Value list(Json::arrayValue);
  for (const ActivityEvent& event : events) {
    Json::Value item(Json::objectValue);
    item["id"] = std::to_string(event.seq);
    item["seq"] = static_cast<Json::Int64>(event.seq);
    item["at"] = static_cast<Json::Int64>(event.at);
    item["actor"] = event.actor;
    item["verb"] = event.verb;
    if (!event.node.empty()) item["nodeId"] = event.node.str();
    item["label"] = event.label;
    item["kind"] = event.kind;
    item["summary"] = event.summary;
    list.append(item);
  }
  Json::Value body(Json::objectValue);
  body["events"] = list;
  return body;
}

}
