#include "platform/domain/AiFuse.h"
#include "platform/domain/AiUsage.h"

#include "test/testing.h"

#include <json/json.h>

#include <limits>
#include <memory>
#include <optional>
#include <string>
#include <thread>
#include <vector>

using namespace wm;

namespace {

Json::Value parse(const std::string& text) {
  Json::Value value;
  Json::CharReaderBuilder builder;
  std::string errors;
  const std::unique_ptr<Json::CharReader> reader{builder.newCharReader()};
  reader->parse(text.c_str(), text.c_str() + text.size(), &value, &errors);
  return value;
}

}

TEST(ai_usage_tokens_come_off_a_real_reply_in_all_four_buckets) {
  const Json::Value reply = parse(R"({
    "id": "msg_01",
    "model": "claude-sonnet-5",
    "stop_reason": "end_turn",
    "usage": {
      "input_tokens": 412,
      "output_tokens": 1180,
      "cache_read_input_tokens": 9024,
      "cache_creation_input_tokens": 2048
    }
  })");

  const TokenUse tokens = tokensFrom(reply["usage"]);
  CHECK_EQ(tokens.input, 412);
  CHECK_EQ(tokens.output, 1180);
  CHECK_EQ(tokens.cacheRead, 9024);
  CHECK_EQ(tokens.cacheWrite, 2048);
}

TEST(ai_usage_an_unreadable_usage_object_counts_zero_and_never_throws) {
  const TokenUse absent = tokensFrom(Json::Value{});
  CHECK_EQ(absent.input, 0);
  CHECK_EQ(absent.output, 0);
  CHECK_EQ(absent.cacheRead, 0);
  CHECK_EQ(absent.cacheWrite, 0);

  const TokenUse null = tokensFrom(parse(R"({"usage": null})")["usage"]);
  CHECK_EQ(null.input, 0);
  CHECK_EQ(null.output, 0);

  const TokenUse notAnObject = tokensFrom(parse(R"({"usage": "1200"})")["usage"]);
  CHECK_EQ(notAnObject.input, 0);
  CHECK_EQ(notAnObject.output, 0);

  const TokenUse garbage = tokensFrom(parse(R"({
    "input_tokens": "many", "output_tokens": null, "cache_read_input_tokens": {"a": 1}
  })"));
  CHECK_EQ(garbage.input, 0);
  CHECK_EQ(garbage.output, 0);
  CHECK_EQ(garbage.cacheRead, 0);
  CHECK_EQ(garbage.cacheWrite, 0);

  const TokenUse partial = tokensFrom(parse(R"({"input_tokens": 30})"));
  CHECK_EQ(partial.input, 30);
  CHECK_EQ(partial.output, 0);
  CHECK_EQ(partial.cacheRead, 0);
  CHECK_EQ(partial.cacheWrite, 0);
}

// Model prices use nano-USD per token.
TEST(ai_usage_each_model_family_prices_from_its_own_rate) {
  const TokenUse tokens{1000, 1000, 0, 0};

  CHECK_EQ(costNanos("claude-opus-5", tokens), std::optional<long long>(30'000'000));
  CHECK_EQ(costNanos("claude-opus-4-8", tokens), std::optional<long long>(30'000'000));
  CHECK_EQ(costNanos("claude-opus-4-7", tokens), std::optional<long long>(30'000'000));
  CHECK_EQ(costNanos("claude-opus-4-6", tokens), std::optional<long long>(30'000'000));
  CHECK_EQ(costNanos("claude-fable-5", tokens), std::optional<long long>(60'000'000));
  CHECK_EQ(costNanos("claude-mythos-5", tokens), std::optional<long long>(60'000'000));
  CHECK_EQ(costNanos("claude-sonnet-5", tokens), std::optional<long long>(12'000'000));
  CHECK_EQ(costNanos("claude-sonnet-4-6", tokens), std::optional<long long>(18'000'000));
  CHECK_EQ(costNanos("claude-haiku-4-5", tokens), std::optional<long long>(6'000'000));
  CHECK_EQ(costNanos("claude-haiku-4-5-20251001", tokens), std::optional<long long>(6'000'000));
}

// The modifiers ride on the model's INPUT rate: a read is a tenth of it, a 5m ephemeral write a quarter more. Integer maths — a double here would be a rounding error in money.
TEST(ai_usage_cache_reads_and_writes_price_off_the_input_rate) {
  // Sonnet 5 input is 2000 nanos a token, so a read is 200 and a write 2500.
  CHECK_EQ(costNanos("claude-sonnet-5", TokenUse{0, 0, 10'000, 0}),
           std::optional<long long>(2'000'000));
  CHECK_EQ(costNanos("claude-sonnet-5", TokenUse{0, 0, 0, 10'000}),
           std::optional<long long>(25'000'000));

  CHECK_EQ(costNanos("claude-sonnet-5", TokenUse{400, 1000, 8000, 2000}),
           std::optional<long long>(400 * 2000 + 1000 * 10000 + 8000 * 200 + 2000 * 2500));

  // opus input is 5000, so a read is 500 and a write 6250 — the ×1.25 is exact, not truncated.
  CHECK_EQ(costNanos("claude-opus-5", TokenUse{0, 0, 0, 4}), std::optional<long long>(25'000));
}

TEST(ai_usage_a_dated_snapshot_resolves_to_the_alias_it_pins) {
  const TokenUse tokens{1000, 1000, 0, 0};
  CHECK_EQ(costNanos("claude-sonnet-5-20260114", tokens), std::optional<long long>(12'000'000));
  CHECK_EQ(costNanos("claude-opus-5-20260301", tokens), std::optional<long long>(30'000'000));
  CHECK_EQ(costNanos("claude-haiku-4-5-20251001", tokens), std::optional<long long>(6'000'000));
}

// Talk's model, at the vendor's duration rate: $0.0045/min = 75,000 nanos/second.
TEST(ai_usage_the_transcription_model_is_priced_by_the_audio_duration_it_bills) {
  CHECK_EQ(durationCostNanos("gpt-transcribe", 12), std::optional<long long>(900'000));
  CHECK_EQ(durationCostNanos("gpt-transcribe", 0), std::optional<long long>(0));
  CHECK_EQ(durationCostNanos("gpt-transcribe-20261201", 10), std::optional<long long>(750'000));
  CHECK_FALSE(durationCostNanos("gpt-transcribe-mini", 10).has_value());
  CHECK_FALSE(durationCostNanos("gpt-transcribe", -1).has_value());
  CHECK_FALSE(durationCostNanos("gpt-transcribe", std::numeric_limits<long long>::max()).has_value());
  CHECK_FALSE(durationCostNanos("whisper-1", 10).has_value());
  CHECK_FALSE(durationCostNanos("gpt-4o-transcribe", 10).has_value());
  CHECK_FALSE(costNanos("gpt-4o-transcribe", TokenUse{1000, 100, 0, 0}).has_value());
  CHECK_FALSE(costNanos("gpt-transcribe", TokenUse{1000, 100, 0, 0}).has_value());

  CHECK_EQ(floorDurationCostNanos("gpt-transcribe", 12), 900'000);
  CHECK_EQ(floorDurationCostNanos("gpt-transcribe", 0), 0);
  CHECK_EQ(floorDurationCostNanos("gpt-transcribe", -5), 0);
  CHECK_EQ(floorDurationCostNanos("unknown-asr-model", 10), 750'000);
  CHECK_EQ(floorDurationCostNanos("unknown-asr-model", std::numeric_limits<long long>::max()),
           std::numeric_limits<long long>::max());
}

TEST(ai_usage_duration_seconds_rounds_up_fractions_and_rejects_unreadable_values) {
  CHECK_EQ(durationSecondsFrom(parse(R"({"type":"duration","seconds":0})")), std::optional<long long>(0));
  CHECK_EQ(durationSecondsFrom(parse(R"({"type":"duration","seconds":0.0})")), std::optional<long long>(0));
  CHECK_EQ(durationSecondsFrom(parse(R"({"type":"duration","seconds":12})")), std::optional<long long>(12));
  CHECK_EQ(durationSecondsFrom(parse(R"({"type":"duration","seconds":12.0})")), std::optional<long long>(12));
  CHECK_EQ(durationSecondsFrom(parse(R"({"type":"duration","seconds":12.5})")), std::optional<long long>(13));
  CHECK_EQ(durationSecondsFrom(parse(R"({"type":"duration","seconds":0.001})")), std::optional<long long>(1));
  CHECK_EQ(durationSecondsFrom(parse(R"({"type":"duration","seconds":86400})")), std::optional<long long>(86'400));
  CHECK_EQ(durationSecondsFrom(parse(R"({"type":"duration","seconds":86399.9})")), std::optional<long long>(86'400));

  for (const std::string bad : {
           R"(null)",
           R"("12")",
           R"({})",
           R"({"type":"tokens","input_tokens":100,"output_tokens":10})",
           R"({"type":"duration"})",
           R"({"type":"duration","seconds":null})",
           R"({"type":"duration","seconds":"12.5"})",
           R"({"type":"duration","seconds":true})",
           R"({"type":"duration","seconds":false})",
           R"({"type":"duration","seconds":-1})",
           R"({"type":"duration","seconds":-0.1})",
           R"({"type":"duration","seconds":86401})",
           R"({"type":"duration","seconds":86400.1})",
           R"({"type":"duration","seconds":18446744073709551615})"})
    CHECK_FALSE(durationSecondsFrom(parse(bad)).has_value());

  Json::Value nanUsage(Json::objectValue);
  nanUsage["type"] = "duration";
  nanUsage["seconds"] = std::numeric_limits<double>::quiet_NaN();
  CHECK_FALSE(durationSecondsFrom(nanUsage).has_value());

  Json::Value infUsage(Json::objectValue);
  infUsage["type"] = "duration";
  infUsage["seconds"] = std::numeric_limits<double>::infinity();
  CHECK_FALSE(durationSecondsFrom(infUsage).has_value());
}

TEST(ai_usage_unified_spend_prices_duration_and_token_models_and_floors_unknown_models) {
  AiSpend talk;
  talk.model = "gpt-transcribe";
  talk.audioSeconds = 13;
  CHECK_EQ(costNanos(talk), std::optional<long long>(975'000));
  CHECK_EQ(floorCostNanos(talk), 975'000);

  // A failed call on gpt-transcribe has zero audio seconds and is still priced (Some(0)), not unpriced.
  AiSpend failedTalk;
  failedTalk.model = "gpt-transcribe";
  failedTalk.audioSeconds = 0;
  CHECK_EQ(costNanos(failedTalk), std::optional<long long>(0));
  CHECK_EQ(floorCostNanos(failedTalk), 0);

  AiSpend snapshotTalk;
  snapshotTalk.model = "gpt-transcribe-20261201";
  snapshotTalk.audioSeconds = 10;
  CHECK_EQ(costNanos(snapshotTalk), std::optional<long long>(750'000));
  CHECK_EQ(floorCostNanos(snapshotTalk), 750'000);

  AiSpend negativeTalk;
  negativeTalk.model = "gpt-transcribe";
  negativeTalk.audioSeconds = -1;
  CHECK_FALSE(costNanos(negativeTalk).has_value());
  CHECK_EQ(floorCostNanos(negativeTalk), 0);

  AiSpend claude;
  claude.model = "claude-sonnet-5";
  claude.tokens = TokenUse{1000, 1000, 0, 0};
  CHECK_EQ(costNanos(claude), std::optional<long long>(12'000'000));
  CHECK_EQ(floorCostNanos(claude), 12'000'000);

  AiSpend unknownDuration;
  unknownDuration.model = "unknown-model";
  unknownDuration.audioSeconds = 10;
  CHECK_FALSE(costNanos(unknownDuration).has_value());
  CHECK_EQ(floorCostNanos(unknownDuration), 750'000);

  AiSpend unknownBoth;
  unknownBoth.model = "unknown-model";
  unknownBoth.tokens = TokenUse{1000, 0, 0, 0};
  unknownBoth.audioSeconds = 10;
  CHECK_FALSE(costNanos(unknownBoth).has_value());
  CHECK_EQ(floorCostNanos(unknownBoth), 10'000'000 + 750'000);
}

// Unpriced returns nothing at all, so the row stores null and every total it lands in is marked a floor.
TEST(ai_usage_a_model_we_cannot_price_returns_nothing_rather_than_zero) {
  const TokenUse tokens{1000, 1000, 0, 0};
  CHECK_FALSE(costNanos("gpt-4o", tokens).has_value());
  CHECK_FALSE(costNanos("", tokens).has_value());
  CHECK_FALSE(costNanos("claude", tokens).has_value());
  CHECK_FALSE(costNanos("claude-opus", tokens).has_value());
  CHECK_FALSE(costNanos("laude-opus-5", tokens).has_value());
}

// The whole reason the unit is nanos: in micro-dollars haiku input is 1 per 1000 tokens, so a 300-token call truncates to ZERO.
TEST(ai_usage_a_three_hundred_token_haiku_call_does_not_round_to_zero) {
  const std::optional<long long> input = costNanos("claude-haiku-4-5", TokenUse{300, 0, 0, 0});
  REQUIRE(input.has_value());
  CHECK_EQ(*input, 300'000);

  const std::optional<long long> cached = costNanos("claude-haiku-4-5", TokenUse{0, 0, 300, 0});
  REQUIRE(cached.has_value());
  CHECK_EQ(*cached, 30'000);
}

// At the limit the door is shut, and remaining never goes negative.
TEST(ai_usage_the_allowance_answers_under_at_and_over_the_limit) {
  const AiAllowance under{kFreeMonthlyAiNanos, 1'000'000'000};
  CHECK(under.allows());
  CHECK_EQ(under.remainingNanos(), 24'000'000'000);

  const AiAllowance at{kFreeMonthlyAiNanos, kFreeMonthlyAiNanos};
  CHECK_FALSE(at.allows());
  CHECK_EQ(at.remainingNanos(), 0);

  const AiAllowance over{kFreeMonthlyAiNanos, kFreeMonthlyAiNanos + 12'345};
  CHECK_FALSE(over.allows());
  CHECK_EQ(over.remainingNanos(), 0);

  const AiAllowance fresh;
  CHECK_FALSE(fresh.allows());
  CHECK_EQ(fresh.remainingNanos(), 0);

  CHECK_EQ(kFreeMonthlyAiNanos, 25'000'000'000);
  CHECK_EQ(kProMonthlyAiNanos, 50'000'000'000);
  CHECK_EQ(kHourlyFuseNanos, 20'000'000'000);
}

// The window is trailing, not cumulative: spend that has aged out stops counting.
TEST(ai_fuse_spend_older_than_the_window_stops_counting) {
  AiFuse fuse{1000, 100};

  fuse.spent(400, 1'000);
  CHECK_EQ(fuse.trailingNanos(1'000), 400);
  CHECK(fuse.allows(1'000));

  fuse.spent(400, 1'050);
  CHECK_EQ(fuse.trailingNanos(1'050), 800);
  CHECK(fuse.allows(1'050));

  CHECK_EQ(fuse.trailingNanos(1'100), 400);
  CHECK_EQ(fuse.trailingNanos(1'150), 0);
  CHECK(fuse.allows(1'150));
}

// Over the ceiling it refuses, and it remembers that it refused, so the alert is sent once.
TEST(ai_fuse_refuses_over_the_ceiling_and_recovers_when_the_window_passes) {
  AiFuse fuse{1000, 100};
  CHECK(fuse.allows(1'000));
  CHECK_FALSE(fuse.tripped());

  fuse.spent(600, 1'000);
  CHECK(fuse.allows(1'000));
  CHECK_FALSE(fuse.tripped());

  fuse.spent(400, 1'010);  // exactly at the ceiling: the budget is spent, so the door is shut
  CHECK_EQ(fuse.trailingNanos(1'010), 1000);
  CHECK_FALSE(fuse.allows(1'010));
  CHECK(fuse.tripped());

  fuse.spent(5, 1'200);  // the two old samples age out as this one lands
  CHECK_EQ(fuse.trailingNanos(1'200), 5);
  CHECK(fuse.allows(1'200));
  CHECK(fuse.tripped());  // still true: it HAS refused, and that is what the flag says
}

// Five event-loop threads is the real deployment, so the accumulator has to be exact under all of them at once.
TEST(ai_fuse_counts_every_concurrent_add_exactly) {
  AiFuse fuse{1'000'000'000, 1'000'000};

  std::vector<std::thread> threads;
  for (int t = 0; t < 5; ++t) {
    threads.emplace_back([&fuse] {
      for (int i = 0; i < 2000; ++i) {
        fuse.spent(7, 500'000);
        fuse.allows(500'000);
        fuse.trailingNanos(500'000);
      }
    });
  }
  for (std::thread& thread : threads) thread.join();

  CHECK_EQ(fuse.trailingNanos(500'000), 5 * 2000 * 7);
  CHECK(fuse.allows(500'000));
  CHECK_FALSE(fuse.tripped());
}

// allows() must prune: spent() is reached only on a call this gate lets through, so without pruning here one bad hour refuses every seam for the life of the process.
TEST(ai_fuse_recovers_on_its_own_when_nothing_spends_again) {
  AiFuse fuse{1000, 100};

  fuse.spent(1000, 1'000);
  CHECK_FALSE(fuse.allows(1'000));

  // Nothing spends after this point, because nothing CAN. The window must still clear on the strength of the clock alone.
  CHECK_FALSE(fuse.allows(1'050));
  CHECK(fuse.allows(1'101));
  CHECK_EQ(fuse.trailingNanos(1'101), 0);
}

// A call that fails after the fuse reopened still spent, so the fuse counts it and shuts again once the window fills;
// its trip stays the one it already reported.
TEST(ai_fuse_counts_what_a_call_spends_after_it_reopens_and_shuts_again_when_the_window_fills) {
  AiFuse fuse{1000, 100};
  fuse.spent(1000, 1'000);
  CHECK_FALSE(fuse.allows(1'000));
  CHECK(fuse.tripped());

  CHECK(fuse.allows(1'101));
  fuse.spent(600, 1'101);
  CHECK(fuse.allows(1'150));
  fuse.spent(400, 1'150);
  CHECK_EQ(fuse.trailingNanos(1'150), 1000);
  CHECK_FALSE(fuse.allows(1'150));
  CHECK(fuse.tripped());

  CHECK(fuse.allows(1'251));
  CHECK_EQ(fuse.trailingNanos(1'251), 0);
}

// An unpriced model is charged the dearest rate we know, not nothing.
TEST(ai_usage_a_model_we_cannot_price_is_charged_the_dearest_rate_rather_than_nothing) {
  const TokenUse tokens{1'000'000, 0, 0, 0};

  CHECK_FALSE(costNanos("claude-unknown-9", tokens).has_value());
  // fable/mythos input is the dearest at $10/MTok, so a million input tokens floors at $10.
  CHECK_EQ(floorCostNanos("claude-unknown-9", tokens), 10'000'000'000LL);
  CHECK_EQ(floorCostNanos("claude-haiku-4-5", tokens), 1'000'000'000LL);
}

// Longest-prefix matching exists for dated snapshots and must not adopt a differently-priced sibling.
TEST(ai_usage_a_prefix_match_takes_a_dated_snapshot_and_refuses_anything_else) {
  const TokenUse tokens{1'000'000, 0, 0, 0};

  CHECK_EQ(costNanos("claude-sonnet-5-20260114", tokens).value_or(-1), 2'000'000'000LL);
  CHECK_FALSE(costNanos("claude-opus-5-mini", tokens).has_value());
  CHECK_FALSE(costNanos("claude-opus-5-nano-20260601", tokens).has_value());
}
