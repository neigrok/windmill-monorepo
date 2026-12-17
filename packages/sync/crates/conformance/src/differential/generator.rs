use std::collections::BTreeMap;

use sync_core::json::{Json, ObjectBuilder};
use sync_core::limits::MAX_SKEW;
use sync_core::number::Number;

use crate::differential::held::{Held, Record, Scope};
use crate::differential::step::{Served, Step};

// Steps over the probe from one seed: three replicas of two accounts pushing intents, the server's calls,
// pulls from a cursor and from none, hellos, and requests sent again. Each step is drawn over the state the
// servers hold, so it names records that exist as often as ones that do not, and ids both accounts share. Now
// and then a request carries a version the server refuses, or a push body malformed or too large. An intent
// that may mint server stamps comes last in its push: one refused after it minted may have advanced the server's
// clock, and an intent after it would mint from another counter. Inverses restore what the state holds, under
// the versions it holds or others, and times past the skew bound reach step 2's clamp.
pub struct Generator {
    draws: Draws,
    server_now: u64,
    skew_ms: u64,
    pushed: BTreeMap<&'static str, Step>,
    called: Vec<Step>,
    cursors: BTreeMap<String, String>,
    runs: Vec<Json>,
    cards: u64,
    requests: u64,
}

// A seeded source of draws (SplitMix64): one seed is one sequence on every machine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draws {
    state: u64,
}

// A replica the generator pushes as: its id, the account it is bound to and the actor of its stamps.
struct Replica {
    id: &'static str,
    account: &'static str,
    actor: &'static str,
}

// Who writes an intent's stamps: a replica's actor, or the server, whose stamps step 9 mostly mints.
#[derive(Clone, Copy)]
enum Writer {
    Replica(&'static str),
    Server,
}

impl Generator {
    const ACCOUNTS: [&str; 2] = ["A", "B"];
    const REPLICAS: [Replica; 3] = [
        Replica::new("rp_000000000000000000000000000000a1", "A", "r_aaaaaaaaaaaa"),
        Replica::new("rp_000000000000000000000000000000a2", "A", "r_cccccccccccc"),
        Replica::new("rp_000000000000000000000000000000b1", "B", "r_bbbbbbbbbbbb"),
    ];
    const SERVER_ACTOR: &str = "r_eeeeeeeeeeee";
    const BOARDS: [&str; 6] = [
        "b_000000a0",
        "b_000000a1",
        "b_000000a2",
        "b_000000b0",
        "b_000000b1",
        "b_000000c0",
    ];
    const TAGS: [&str; 4] = ["oak", "ash", "elm", "fir"];
    const START_MS: u64 = 1_000_000;
    const STEP_MAX_MS: u64 = 3_000;
    const RUN_TICKED_MS: u64 = 600_000;

    pub fn new(seed: u64) -> Self {
        Self {
            draws: Draws::new(seed),
            server_now: Self::START_MS,
            skew_ms: u64::try_from(MAX_SKEW.as_millis()).unwrap_or(u64::MAX),
            pushed: BTreeMap::new(),
            called: Vec::new(),
            cursors: BTreeMap::new(),
            runs: Vec::new(),
            cards: 0,
            requests: 0,
        }
    }

    // The state every run starts from: two named accounts and nothing else.
    pub fn seed(&self) -> Step {
        let accounts = ObjectBuilder::new()
            .json("A", ObjectBuilder::new().str("name", "Ann").object())
            .json("B", ObjectBuilder::new().str("name", "Bob").object());
        let clock = ObjectBuilder::new().count("ms", 0).count("counter", 0);
        let state = ObjectBuilder::new()
            .str("epoch", "ep-1")
            .json("clock", clock.object())
            .json("accounts", accounts.object());

        Step::Seed {
            state: state.object(),
        }
    }

    // The next step over the state `held`, served past `clock_floor`, the ms of a clock one server advanced
    // beyond the other's, so that both mint from the same counter again.
    pub fn next(&mut self, held: &Json, clock_floor: Option<u64>) -> Step {
        let advanced = self.server_now + self.draws.below(Self::STEP_MAX_MS);
        self.server_now = clock_floor.map_or(advanced, |floor| advanced.max(floor + 1));

        let held = Held::new(held);
        match self.draws.below(100) {
            0..50 => self.push(held),
            50..66 => self.call(held),
            66..86 => self.pull(held),
            86..92 => self.hello(),
            _ => self.resend(held),
        }
    }

    // What a step's answer tells the steps after it: the cursor each page it pulled ends at.
    pub fn observe(&mut self, step: &Step, answer: &Json) {
        let Step::Pull { served, .. } = step else {
            return;
        };
        let body = answer.get("response").and_then(|response| response.get("body"));
        let pages = body.and_then(|body| body.get("pages")).and_then(Json::as_array);

        for page in pages.unwrap_or_default() {
            let Some(scope) = page.get("scope").and_then(Json::as_str) else {
                continue;
            };
            let place = format!("{} {scope}", served.account().unwrap_or("-"));
            match page.get("cursor").and_then(Json::as_str) {
                Some(cursor) => self.cursors.insert(place, cursor.to_string()),
                None => self.cursors.remove(&place),
            };
        }
    }

    // A replica's next intents, at times sent past a gap, over an `n` admitted before, as another account,
    // under a credential no session holds or none.
    fn push(&mut self, held: Held<'_>) -> Step {
        let replica = self.draws.choose(&Self::REPLICAS);
        let other = Self::ACCOUNTS.iter().copied().find(|account| *account != replica.account());
        let other = other.unwrap_or(replica.account());
        let last_n = held.last_n(replica.id());
        let served = Served::new(Some(replica.account()), self.server_now);

        let (served, account, first_n) = match self.draws.below(100) {
            0..3 => (served, replica.account(), last_n + 2),
            3..6 if last_n > 0 => (served, replica.account(), last_n),
            6..8 => (served, other, last_n + 1),
            8..10 if last_n > 0 => (Served::new(Some(other), self.server_now), other, last_n + 1),
            10..12 => (served.unresolved(), replica.account(), last_n + 1),
            12..13 => (
                Served::new(None, self.server_now),
                replica.account(),
                last_n + 1,
            ),
            _ => (served, replica.account(), last_n + 1),
        };
        let served = match self.draws.below(100) {
            0..3 => served.with_schema(self.draws.choose(&["1", "06", "7"])),
            _ => served,
        };

        let last = first_n + self.draws.below(3);
        let mut intents = Vec::new();
        for n in first_n..=last {
            let may_mint = n == last && self.draws.percent(45);
            let intent = self.replica_intent(held, replica, may_mint);
            intents.push(intent.count("n", n).object());
        }
        if self.draws.percent(5) {
            let scope = Scope::product(replica.account());
            let writer = Writer::Replica(replica.actor());
            intents = (first_n..first_n + 4)
                .map(|n| self.new_card(&scope, writer).count("n", n).object())
                .collect();
        }
        let intents = match self.draws.below(100) {
            0..2 => (first_n..first_n + 65)
                .map(|n| ObjectBuilder::new().str("scope", "self/probe").count("n", n).object())
                .collect(),
            _ => intents,
        };

        let request = ObjectBuilder::new()
            .str("replica", replica.id())
            .str("account", account)
            .count("ackThrough", self.draws.below(last_n + 1))
            .json("intents", Json::Array(intents.into()));
        let request = match self.draws.below(100) {
            0..2 => request.bool("unknown", true),
            _ => request,
        };
        let step = Step::Push {
            served,
            request: request.object(),
        };
        self.pushed.insert(replica.id(), step.clone());
        step
    }

    // A call of one to three parts, under a request id of its own most often.
    fn call(&mut self, held: Held<'_>) -> Step {
        let account = *self.draws.choose(&Self::ACCOUNTS);
        self.requests += 1;

        let parts = 1 + self.draws.below(3);
        let intents: Vec<Json> = match self.draws.below(100) {
            0..10 => {
                let scope = Scope::product(account);
                (0..4).map(|_| self.new_card(&scope, Writer::Server).object()).collect()
            }
            10..20 => self.run_with_laps(),
            _ => (0..parts).map(|_| self.server_intent(held, account)).collect(),
        };
        let request_id = self.draws.percent(80).then(|| format!("req-{}", self.requests));
        let step = Step::Call {
            account: account.to_string(),
            request_id,
            tool: "probe.fuzz".to_string(),
            args: ObjectBuilder::new().count("k", self.requests).object(),
            intents,
            server_now: self.server_now,
        };
        self.called.push(step.clone());
        step
    }

    // One to three scopes, each from the cursor its last page ended at, from none, or from one no server wrote.
    fn pull(&mut self, held: Held<'_>) -> Step {
        let served = match self.draws.below(100) {
            0..8 => Served::new(None, self.server_now),
            8..11 => Served::new(Some("A"), self.server_now).unresolved(),
            _ => Served::new(Some(*self.draws.choose(&Self::ACCOUNTS)), self.server_now),
        };
        let account = served.account().unwrap_or("A");

        let count = 1 + self.draws.below(3);
        let mut scopes = Vec::new();
        for _ in 0..count {
            let board = self.board(held, Some(account));
            let reference = match self.draws.below(100) {
                0..45 => "self/probe".to_string(),
                45..80 => format!("tree/{board}"),
                80..98 => format!("self/overlay/{board}"),
                _ => "self/nope".to_string(),
            };

            let place = format!("{} {reference}", served.account().unwrap_or("-"));
            let stored = self.cursors.get(&place).cloned();
            let cursor = match (stored, self.draws.below(100)) {
                (_, 0..3) => Json::String("AAAA".into()),
                (Some(cursor), 3..70) => Json::String(cursor.into()),
                (Some(_) | None, _) => Json::Null,
            };
            scopes.push(
                ObjectBuilder::new().str("scope", &reference).json("cursor", cursor).object(),
            );
        }

        let request = ObjectBuilder::new().json("scopes", Json::Array(scopes.into()));
        Step::Pull {
            served,
            request: request.object(),
        }
    }

    fn hello(&mut self) -> Step {
        let served = match self.draws.below(10) {
            0..2 => Served::new(None, self.server_now),
            2..3 => Served::new(Some("B"), self.server_now).unresolved(),
            _ => Served::new(Some(*self.draws.choose(&Self::ACCOUNTS)), self.server_now),
        };
        Step::Hello { served }
    }

    // A push or a call sent again, later: a push as its replica last sent it, a call as it was made or, under
    // its request id, with other arguments.
    fn resend(&mut self, held: Held<'_>) -> Step {
        let replica = self.draws.choose(&Self::REPLICAS);
        let pushed = self.pushed.get(replica.id()).cloned();
        let called = self.draws.pick(&self.called).cloned();

        match (self.draws.percent(50), pushed, called) {
            (true, Some(Step::Push { served, request }), _) => Step::Push {
                served: served.at(self.server_now),
                request,
            },
            (
                _,
                _,
                Some(Step::Call {
                    account,
                    request_id,
                    tool,
                    args,
                    intents,
                    ..
                }),
            ) => {
                let conflicting = ObjectBuilder::new().count("k", 0).object();
                Step::Call {
                    account,
                    request_id,
                    tool,
                    args: if self.draws.percent(25) {
                        conflicting
                    } else {
                        args
                    },
                    intents,
                    server_now: self.server_now,
                }
            }
            (_, _, _) => self.push(held),
        }
    }

    // One intent of a replica, its `n` yet to come: deltas to its product scope, a tree or an overlay, or one
    // that may mint, a command or a run's death.
    fn replica_intent(
        &mut self,
        held: Held<'_>,
        replica: &Replica,
        may_mint: bool,
    ) -> ObjectBuilder {
        let board = self.board(held, Some(replica.account()));
        let (scope, types) = match self.draws.below(100) {
            0..60 => (
                Scope::product(replica.account()),
                [
                    "board", "card", "lap", "board", "fact", "card", "lap", "run",
                ],
            ),
            60..80 => (
                Scope::tree(&board),
                ["meta", "tag", "link", "tag", "link", "meta", "tag", "meta"],
            ),
            _ => (Scope::overlay(replica.account(), &board), ["mark"; 8]),
        };
        let writer = Writer::Replica(replica.actor());
        if may_mint {
            return self.minting_intent(held, &scope, writer);
        }

        let count = 1 + self.draws.below(2);
        let mut deltas = Vec::new();
        for _ in 0..count {
            let t = *self.draws.choose(&types);
            deltas.push(self.delta(held, &scope, t, writer));
        }
        let intent = ObjectBuilder::new().str("scope", scope.reference());
        let intent = self.guarded(held, &scope, intent, &mut deltas);
        intent.json("d", Json::Array(deltas.into()))
    }

    // An intent of the server's own: its stamps null where step 9 mints them, at times its server fields.
    fn server_intent(&mut self, held: Held<'_>, account: &str) -> Json {
        let board = self.board(held, Some(account));
        let (scope, types) = match self.draws.below(100) {
            0..20 => {
                let scope = Scope::product(account);
                return self.minting_intent(held, &scope, Writer::Server).object();
            }
            20..26 => {
                let scope = Scope::tree(&board);
                return self.minting_intent(held, &scope, Writer::Server).object();
            }
            26..60 => (
                Scope::product(account),
                ["board", "card", "card", "card", "run", "lap", "day", "fact"],
            ),
            60..95 => (
                Scope::tree(&board),
                ["meta", "tag", "link", "meta", "meta", "tag", "link", "tag"],
            ),
            _ => (Scope::overlay(account, &board), ["mark"; 8]),
        };

        let count = 1 + self.draws.below(2);
        let mut deltas = Vec::new();
        for _ in 0..count {
            let t = *self.draws.choose(&types);
            deltas.push(self.delta(held, &scope, t, Writer::Server));
        }
        let intent = ObjectBuilder::new().str("scope", scope.reference());
        let intent = self.guarded(held, &scope, intent, &mut deltas);
        intent.json("d", Json::Array(deltas.into())).object()
    }

    // A command of the probe, an inverse, or a delta that kills an alive run and so its laps.
    fn minting_intent(&mut self, held: Held<'_>, scope: &Scope, writer: Writer) -> ObjectBuilder {
        let intent = ObjectBuilder::new().str("scope", scope.reference());
        if !scope.is_product() {
            if self.draws.percent(60) {
                return self.inverse(held, scope, writer, intent);
            }
            let tag = *self.draws.choose(&Self::TAGS);
            let label = *self.draws.choose(&["Oak", "Ash", "Elm"]);
            let args = ObjectBuilder::new().str("tag", tag).str("label", label);
            return intent.json("cmd", Self::command("probe.adopt", args));
        }

        let runs = held.records(scope, "run");
        let alive_run = runs.iter().find(|run| run.is_alive());
        let run = self.draws.pick(&runs).map(Record::id);
        let run = run.unwrap_or_else(|| self.fresh_id("run"));
        let board = self.board(held, None);
        let child = *self.draws.choose(&Self::BOARDS);
        let command = match (self.draws.below(13), alive_run) {
            (0..=2, _) => {
                let started_before = *self.draws.choose(&[0, 5_000, Self::RUN_TICKED_MS]);
                let started_at = match self.draws.below(8) {
                    0 => self.server_now + self.skew_ms + 9_000,
                    _ => self.server_now.saturating_sub(started_before),
                };
                let args = ObjectBuilder::new()
                    .json("id", self.fresh_id("run"))
                    .count("startedAt", started_at)
                    .bool("join", self.draws.percent(60));
                let args = if self.draws.percent(50) {
                    args.str("label", "Morning")
                } else {
                    args
                };
                Self::command("probe.start", args)
            }
            (3, _) => Self::command(
                "probe.copy",
                ObjectBuilder::new().str("src", &board).str("dst", child),
            ),
            (4, _) => {
                let args = ObjectBuilder::new()
                    .str("parent", &board)
                    .str("child", child)
                    .str("title", "Plan");
                Self::command("probe.branch", args)
            }
            (5, _) => {
                let tag = *self.draws.choose(&Self::TAGS);
                let args =
                    ObjectBuilder::new().str("board", &board).str("tag", tag).str("child", child);
                Self::command("probe.sprout", args)
            }
            (6 | 7, Some(alive_run)) => {
                let life = Json::Array([Json::String("dead".into()), self.stamp(writer)].into());
                let death = ObjectBuilder::new()
                    .str("t", "run")
                    .json("id", alive_run.id())
                    .json("born", alive_run.born().unwrap_or(Json::Null))
                    .json("life", life);
                return intent.json("d", Json::Array([death.object()].into()));
            }
            (8..=10, _) => return self.inverse(held, scope, writer, intent),
            (11, _) => Self::command("probe.tick", ObjectBuilder::new()),
            (_, _) => {
                let ended_before = *self.draws.choose(&[0, 0, Self::RUN_TICKED_MS * 2]);
                let ended_at = match self.draws.below(6) {
                    0 => self.server_now + self.skew_ms + 1_000,
                    _ => self.server_now.saturating_sub(ended_before),
                };
                let args = ObjectBuilder::new().json("runId", run).count("endedAt", ended_at);
                Self::command("probe.end", args)
            }
        };
        intent.json("cmd", command)
    }

    // An inverse of the probe's: a capture beside the delta it records, a restore of what the scope holds, or,
    // in a product scope, the unbranch of a board over the evidence a branch would have left.
    fn inverse(
        &mut self,
        held: Held<'_>,
        scope: &Scope,
        writer: Writer,
        intent: ObjectBuilder,
    ) -> ObjectBuilder {
        let (capture, restore, types) = match (scope.is_product(), scope.is_tree()) {
            (true, _) => (
                "probe.capture",
                "probe.restore",
                ["card", "run", "lap", "board"],
            ),
            (false, true) => (
                "probe.captureTree",
                "probe.restoreTree",
                ["meta", "tag", "link", "tag"],
            ),
            (false, false) => ("probe.captureOverlay", "probe.restoreOverlay", ["mark"; 4]),
        };

        match self.draws.below(10) {
            0..4 => {
                let t = *self.draws.choose(&types);
                let records = held.records(scope, t);
                let delta = match self.draws.pick(&records).copied() {
                    Some(record) if self.draws.percent(70) => self.rewrite(record, t, writer),
                    Some(_) | None => self.delta(held, scope, t, writer),
                };
                let command = Self::command(capture, ObjectBuilder::new());
                intent.json("d", Json::Array([delta].into())).json("cmd", command)
            }
            8.. if scope.is_product() => {
                let command = Self::command("probe.unbranch", self.unbranch(held, scope));
                intent.json("cmd", command)
            }
            _ => {
                let count = 1 + self.draws.below(3);
                let mut operations = Vec::new();
                for _ in 0..count {
                    let t = *self.draws.choose(&types);
                    let records = held.records(scope, t);
                    let target = self.draws.pick(&records).copied();
                    operations.push(self.restore_operation(t, target));
                }
                let epoch = if self.draws.percent(95) {
                    "ep-1"
                } else {
                    "ep-0"
                };
                let args = ObjectBuilder::new()
                    .str("expectedEpoch", epoch)
                    .json("operations", Json::Array(operations.into()));
                intent.json("cmd", Self::command(restore, args))
            }
        }
    }

    // A card created under an id no card held before, so that a few of them in a row reach the cap.
    fn new_card(&mut self, scope: &Scope, writer: Writer) -> ObjectBuilder {
        self.cards += 1;
        let stamp = self.stamp(writer);
        let life = Json::Array([Json::String("alive".into()), stamp.clone()].into());
        let title = Json::Array([Json::String("Big task".into()), stamp.clone()].into());
        let card = ObjectBuilder::new()
            .str("t", "card")
            .str("id", &format!("cardx{:04}", self.cards))
            .json("born", stamp)
            .json("life", life)
            .json("f", ObjectBuilder::new().json("title", title).object());
        let intent = ObjectBuilder::new().str("scope", scope.reference());
        intent.json("d", Json::Array([card.object()].into()))
    }

    // A run the server starts, and two laps under it, each numbered by step 11.
    fn run_with_laps(&mut self) -> Vec<Json> {
        self.cards += 1;
        let run = format!("runx{:04}", self.cards);
        let start = ObjectBuilder::new()
            .str("id", &run)
            .count("startedAt", self.server_now)
            .bool("join", false);
        let started = ObjectBuilder::new().str("scope", "self/probe");
        let started = started.json("cmd", Self::command("probe.start", start));

        let alive = Json::Array([Json::String("alive".into()), Json::Null].into());
        let laps = ["a", "b"].map(|lap| {
            let at = Json::Array([Json::Number(Number::count(self.server_now)), Json::Null].into());
            let fields = ObjectBuilder::new().json(
                "runId",
                Json::Array([Json::String(run.as_str().into()), Json::Null].into()),
            );
            let lap = ObjectBuilder::new()
                .str("t", "lap")
                .str("id", &format!("lapx{:04}{lap}", self.cards))
                .json("born", Json::Null)
                .json("life", alive.clone())
                .json("f", fields.json("at", at).object());
            let intent = ObjectBuilder::new().str("scope", "self/probe");
            intent.json("d", Json::Array([lap.object()].into())).object()
        });
        [started.object()].into_iter().chain(laps).collect()
    }

    // A write over a record as stored: a client field under a fresh stamp, or a mark's memo over its revision.
    fn rewrite(&mut self, record: Record<'_>, t: &str, writer: Writer) -> Json {
        let delta = ObjectBuilder::new().str("t", t).json("id", record.id());
        let delta = match record.born() {
            Some(born) => delta.json("born", born),
            None => delta,
        };
        if t == "mark" {
            let memo = self.memo(Some(record));
            return delta.json("x", ObjectBuilder::new().json("memo", memo).object()).object();
        }

        let registers = Self::registers(t);
        let client: Vec<&str> = registers
            .iter()
            .filter(|(name, server_written)| !server_written && *name != "runId")
            .map(|(name, _)| *name)
            .collect();
        let Some(name) = self.draws.pick(&client).copied() else {
            return delta.object();
        };
        let register = Json::Array([self.value(t, name), self.stamp(writer)].into());
        delta.json("f", ObjectBuilder::new().json(name, register).object()).object()
    }

    // One operation of a restore: a field, a text or a life taken back at the version it is held at or another,
    // a created record killed over its footprint, or a record created again.
    fn restore_operation(&mut self, t: &str, target: Option<Record<'_>>) -> Json {
        let operation = ObjectBuilder::new().str("t", t);
        let Some(record) = target.filter(|_| self.draws.percent(80)) else {
            let registers = Self::registers(t);
            let mut fields = ObjectBuilder::new();
            if let Some((name, _)) = self.draws.pick(&registers).copied() {
                fields = fields.json(name, self.value(t, name));
            }
            let values = ObjectBuilder::new().json("f", fields.object());
            let operation = operation.str("kind", "createRecord").json("id", self.fresh_id(t));
            return operation.json("values", values.object()).object();
        };
        let operation = operation.json("id", record.id());
        let stamped = |stamp: Option<Json>| {
            let stamp = stamp.unwrap_or_else(|| Json::String("1000:0:r_aaaaaaaaaaaa".into()));
            ObjectBuilder::new().str("kind", "stamp").json("stamp", stamp).object()
        };

        if let (Some(born), 0..2) = (record.born(), self.draws.below(10)) {
            let row_seq = record.seq().unwrap_or(1);
            let row_seq = if self.draws.percent(80) {
                row_seq
            } else {
                row_seq + 1
            };
            let born_slot = ObjectBuilder::new().str("kind", "born").object();
            let life_slot = ObjectBuilder::new().str("kind", "life").object();
            let footprint = [
                ObjectBuilder::new().json("slot", born_slot).json("version", stamped(Some(born))),
                ObjectBuilder::new()
                    .json("slot", life_slot)
                    .json("version", stamped(record.life_stamp())),
            ];
            let footprint = footprint.map(ObjectBuilder::object);
            let operation = operation.str("kind", "createdRecord").count("rowSeq", row_seq);
            return operation.json("footprint", Json::Array(footprint.into())).object();
        }

        let operation = operation.str("kind", "field");
        if t == "mark" {
            let revision = record.text_rev("memo").unwrap_or(0);
            let revision = if self.draws.percent(80) {
                revision
            } else {
                revision + 1
            };
            let slot = ObjectBuilder::new().str("kind", "text").str("name", "memo");
            let expected = ObjectBuilder::new().str("kind", "text").count("revision", revision);
            let before = *self.draws.choose(&["", "red", "blue green"]);
            let operation =
                operation.json("slot", slot.object()).json("expected", expected.object());
            return operation.str("before", before).object();
        }

        let registers = Self::registers(t);
        let field = self.draws.pick(&registers).map(|(name, _)| *name);
        let (slot, stored, before) = match field.filter(|_| self.draws.percent(70)) {
            Some(name) => {
                let slot = ObjectBuilder::new().str("kind", "field").str("name", name);
                (slot, record.stamp(name), self.value(t, name))
            }
            None => {
                let before = if record.is_alive() { "dead" } else { "alive" };
                let slot = ObjectBuilder::new().str("kind", "life");
                (slot, record.life_stamp(), Json::String(before.into()))
            }
        };
        let expected = match (stored, self.draws.below(10)) {
            (Some(stored), 0..7) => stamped(Some(stored)),
            (_, 7..9) => {
                let born = record.born().unwrap_or(Json::Null);
                ObjectBuilder::new().str("kind", "absent").json("born", born).object()
            }
            (_, _) => stamped(None),
        };
        let operation = operation.json("slot", slot.object()).json("expected", expected);
        operation.json("before", before).object()
    }

    // The arguments of an unbranch: a parent and the child a branch would have created under it, with the
    // evidence the branch would have left, as the state holds it or not.
    fn unbranch(&mut self, held: Held<'_>, product: &Scope) -> ObjectBuilder {
        let parent = self.board(held, None);
        let child = self.board(held, None);
        let parent_tree = Scope::tree(&parent);
        let child_tree = Scope::tree(&child);
        let stamp = |stamp: Option<Json>| {
            let stamp = stamp.unwrap_or_else(|| Json::String("1000:0:r_aaaaaaaaaaaa".into()));
            ObjectBuilder::new().str("kind", "stamp").json("stamp", stamp).object()
        };

        let metas = held.records(&parent_tree, "meta");
        let title = metas.first().and_then(|meta| meta.stamp("title"));
        let target = ObjectBuilder::new()
            .str("scope", parent_tree.reference())
            .str("t", "meta")
            .str("id", "meta")
            .json(
                "slot",
                ObjectBuilder::new().str("kind", "field").str("name", "title").object(),
            );
        let owned =
            ObjectBuilder::new().json("target", target.object()).json("version", stamp(title));

        let boards = held.records(product, "board");
        let board = boards.iter().find(|board| board.id() == Json::String(child.as_str().into()));
        let born = board.and_then(Record::born);
        let life = board.and_then(Record::life_stamp);
        let row_seq = board.and_then(Record::seq).unwrap_or(1);
        let footprint = [("born", born), ("life", life)].map(|(slot, version)| {
            let slot = ObjectBuilder::new().str("kind", slot).object();
            ObjectBuilder::new().json("slot", slot).json("version", stamp(version)).object()
        });
        let record =
            ObjectBuilder::new().str("scope", "self/probe").str("t", "board").str("id", &child);
        let created = ObjectBuilder::new()
            .json("record", record.object())
            .count("rowSeq", row_seq)
            .json("footprint", Json::Array(footprint.into()));
        let created_scope = ObjectBuilder::new()
            .str("scope", child_tree.reference())
            .count("seq", held.seq(&child_tree).unwrap_or(1));

        let evidence = ObjectBuilder::new()
            .str("expectedEpoch", "ep-1")
            .json("ownedFields", Json::Array([owned.object()].into()))
            .json(
                "unchangedCreatedRecords",
                Json::Array([created.object()].into()),
            )
            .json(
                "unchangedCreatedScopes",
                Json::Array([created_scope.object()].into()),
            );
        let title = *self.draws.choose(&["Plan", "Root"]);
        let input =
            ObjectBuilder::new().str("parent", &parent).str("child", &child).str("title", title);
        ObjectBuilder::new().json("input", input.object()).json("evidence", evidence.object())
    }

    fn command(name: &str, args: ObjectBuilder) -> Json {
        ObjectBuilder::new().str("name", name).json("args", args.object()).object()
    }

    // One delta of type `t`: a create, an edit, a kill or a revival of a record that may exist, a keyed put, or
    // a write to a record with no life.
    fn delta(&mut self, held: Held<'_>, scope: &Scope, t: &str, writer: Writer) -> Json {
        if t == "lap" {
            let runs = held.records(scope, "run");
            self.runs = runs.iter().filter(|run| run.is_alive()).map(Record::id).collect();
        }
        let records = held.records(scope, t);
        let target = self.draws.percent(60).then(|| self.draws.pick(&records).copied()).flatten();
        let id = target.map_or_else(|| self.fresh_id(t), |record| record.id());
        let stamp = self.stamp(writer);
        let delta = ObjectBuilder::new().str("t", t).json("id", id);

        match t {
            "board" | "card" | "run" | "lap" | "tag" => {
                let stored_born = target.and_then(|record| record.born());
                let born = match &stored_born {
                    Some(born) if self.draws.percent(85) => born.clone(),
                    Some(_) | None => stamp.clone(),
                };
                let alive = Json::Array([Json::String("alive".into()), stamp.clone()].into());
                let dead = Json::Array([Json::String("dead".into()), stamp.clone()].into());
                let delta = match self.draws.below(100) {
                    0..40 => {
                        let born = match stored_born {
                            Some(born) if self.draws.percent(30) => born,
                            Some(_) | None => stamp.clone(),
                        };
                        let created =
                            Json::Array([Json::String("alive".into()), born.clone()].into());
                        let delta = delta.json("born", born.clone()).json("life", created);
                        self.fields(delta, t, writer, &born, true)
                    }
                    40..70 => self.fields(delta.json("born", born), t, writer, &stamp, false),
                    70..88 => delta.json("born", born).json("life", dead),
                    _ => {
                        let delta = delta.json("born", born).json("life", alive);
                        self.fields(delta, t, writer, &stamp, false)
                    }
                };
                delta.object()
            }
            "day" | "fact" | "link" => {
                let state = if self.draws.percent(75) {
                    "alive"
                } else {
                    "dead"
                };
                let life = Json::Array([Json::String(state.into()), stamp.clone()].into());
                let delta = delta.json("life", life);
                match state {
                    "alive" => self.fields(delta, t, writer, &stamp, true).object(),
                    _ => delta.object(),
                }
            }
            "mark" => {
                let delta = self.fields(delta, t, writer, &stamp, false);
                if !self.draws.percent(75) {
                    return delta.object();
                }
                let memo = self.memo(target);
                delta.json("x", ObjectBuilder::new().json("memo", memo).object()).object()
            }
            _ => self.fields(delta, t, writer, &stamp, true).object(),
        }
    }

    // Registers `[value, stamp]` of a type's fields: most client fields of a create, a few of an edit, and at
    // times a server field a replica may not write.
    fn fields(
        &mut self,
        delta: ObjectBuilder,
        t: &str,
        writer: Writer,
        stamp: &Json,
        create: bool,
    ) -> ObjectBuilder {
        let mut fields = ObjectBuilder::new();
        for (name, server_written) in Self::registers(t) {
            let wanted = self.draws.percent(if create { 70 } else { 35 });
            let allowed = match writer {
                Writer::Server => true,
                Writer::Replica(_) => !server_written || self.draws.percent(3),
            };
            if !wanted || !allowed {
                continue;
            }

            let stamp = if self.draws.percent(80) {
                stamp.clone()
            } else {
                self.stamp(writer)
            };
            let register = Json::Array([self.value(t, name), stamp].into());
            fields = fields.json(name, register);
        }

        if fields.is_empty() {
            return delta;
        }
        delta.json("f", fields.object())
    }

    // A text write of a mark's memo over a base: the stored revision, an older or an unknown one, or a text.
    fn memo(&mut self, target: Option<Record<'_>>) -> Json {
        let text = target.and_then(|record| record.text("memo"));
        let rev = target.and_then(|record| record.text_rev("memo"));
        let base = match (text, rev, self.draws.below(100)) {
            (_, Some(rev), 0..40) => ObjectBuilder::new().count("rev", rev),
            (_, Some(rev), 40..50) => ObjectBuilder::new().count("rev", rev.saturating_sub(1)),
            (Some(text), _, 50..70) => ObjectBuilder::new().str("text", text),
            (_, _, 70..85) => ObjectBuilder::new().count("rev", *self.draws.choose(&[0, 1, 2, 9])),
            (_, _, _) => {
                ObjectBuilder::new().str("text", self.draws.choose(&["", "red blue", "blue green"]))
            }
        };

        let words = ["red", "blue", "green", "pink", "oak", "é", "日本"];
        let count = self.draws.below(6);
        let text: Vec<&str> = (0..count).map(|_| *self.draws.choose(&words)).collect();
        let text = if self.draws.percent(8) {
            "z".repeat(41)
        } else {
            text.join(" ")
        };
        ObjectBuilder::new().str("text", &text).json("base", base.object()).object()
    }

    // At times a guard on a field of the first delta's type, at the stamp stored there or another, or on a
    // register a delta put first writes again under the stamp stored there, so that the delta carries it.
    fn guarded(
        &mut self,
        held: Held<'_>,
        scope: &Scope,
        intent: ObjectBuilder,
        deltas: &mut Vec<Json>,
    ) -> ObjectBuilder {
        let t = deltas.first().and_then(|delta| delta.get("t")).and_then(Json::as_str);
        let Some(t) = t.filter(|_| self.draws.percent(15)).map(str::to_string) else {
            return intent;
        };
        let t = t.as_str();
        let registers = Self::registers(t);
        let Some((field, _)) = self.draws.pick(&registers).copied() else {
            return intent;
        };

        let records = held.records(scope, t);
        let target = self.draws.pick(&records).copied();
        let carried = target.and_then(|record| Some((record, record.register(field)?)));
        let stamp = match (carried, target.and_then(|record| record.stamp(field))) {
            (Some((record, register)), _) if self.draws.percent(30) => {
                let delta = ObjectBuilder::new().str("t", t).json("id", record.id());
                let delta = match record.born() {
                    Some(born) => delta.json("born", born),
                    None => delta,
                };
                let fields = ObjectBuilder::new().json(field, register);
                deltas.insert(0, delta.json("f", fields.object()).object());
                Json::Null
            }
            (_, Some(stored)) if self.draws.percent(60) => stored,
            (_, Some(_) | None) if self.draws.percent(50) => Json::Null,
            (_, Some(_) | None) => self.stamp(Writer::Replica(Self::SERVER_ACTOR)),
        };
        let id = target.map_or_else(|| self.fresh_id(t), |record| record.id());
        let guard = ObjectBuilder::new()
            .str("t", t)
            .json("id", id)
            .str("field", field)
            .json("stamp", stamp);
        intent.json("guard", Json::Array([guard.object()].into()))
    }

    // A register's stamp: the server's null, which step 9 mints, or a stamp of now or a little before, at times
    // ahead within the skew bound or past it, long ago, or no stamp at all.
    fn stamp(&mut self, writer: Writer) -> Json {
        let actor = match writer {
            Writer::Server if self.draws.percent(80) => return Json::Null,
            Writer::Server => Self::SERVER_ACTOR,
            Writer::Replica(actor) => actor,
        };
        let skew = self.skew_ms;
        let ms = match self.draws.below(200) {
            0..4 => self.server_now + skew + 1 + self.draws.below(3),
            4..8 => self.server_now + self.draws.below(skew),
            8..18 => 500 + self.draws.below(500),
            18..19 => return Json::String("garbage".into()),
            _ => self.server_now - self.draws.below(5_000),
        };
        let counter = if self.draws.percent(30) {
            self.draws.below(3)
        } else {
            0
        };
        Json::String(format!("{ms}:{counter}:{actor}").into())
    }

    // A value of a field: in its domain almost always, at times one its domain refuses.
    fn value(&mut self, t: &str, field: &str) -> Json {
        let text = |text: &str| Json::String(text.into());
        let count = |count: u64| Json::Number(Number::count(count));
        let number = |value: f64| Number::new(value).map_or(Json::Null, Json::Number);
        let refused = self.draws.percent(2);

        let choices: Vec<Json> = match (t, field, refused) {
            ("card", "title", false) => {
                ["Hi", "Big task", "Small task", "John Doe"].map(text).into()
            }
            ("card", "title", true) => vec![text(""), text("A title too long"), count(5)],
            ("card", "body", _) => ["Text", "", "Some body"].map(text).into(),
            ("card", "ord", false) => ["a0", "a1", "Zz", "a0V"].map(text).into(),
            ("card", "ord", true) => vec![text(""), count(7)],
            ("card", "size", false) => vec![Json::Null, number(1.5), number(-2.25), count(500)],
            ("card", "size", true) => vec![number(0.005), count(501)],
            ("card", "claim", _) => ["John", "Jane", "Doe"].map(text).into(),
            ("card", "tier", false) => ["draft", "review", "done", "dropped"].map(text).into(),
            ("card", "tier", true) => vec![text("nope"), count(3)],
            ("card", "attachment", _) => {
                vec![
                    Json::Null,
                    ObjectBuilder::new().str("id", "abcdefgh").object(),
                ]
            }
            ("run", "label", _) => vec![Json::Null, text("Morning"), text("Evening")],
            ("run", "endedAt", _) => vec![Json::Null, count(self.server_now)],
            ("run", "startedAt", _) => vec![
                count(self.server_now),
                count(5_000),
                count(self.server_now + self.skew_ms + 7_000),
            ],
            ("lap", "runId", _) => match self.draws.pick(&self.runs).cloned() {
                Some(run) if self.draws.percent(75) => vec![run],
                Some(_) | None => vec![self.fresh_id("run")],
            },
            ("lap", "at", _) => vec![
                count(1_200),
                count(self.server_now),
                count(self.server_now + self.skew_ms + 7_000),
            ],
            ("lap", "weight", false) => vec![count(10), number(-2.5), number(99.99)],
            ("lap", "weight", true) => vec![number(0.001)],
            ("day", "score", false) => vec![count(self.draws.below(11))],
            ("day", "score", true) => vec![count(11)],
            ("fact", "value", _) => vec![count(80), number(0.1), number(12.3)],
            ("fact", "at", _) => vec![count(5_000), count(0)],
            ("meta", "title", _) => ["Plan", "Other plan", ""].map(text).into(),
            ("meta", "visibility", false) => ["private", "unlisted", "public"].map(text).into(),
            ("meta", "visibility", true) => vec![text("hidden")],
            ("tag", "label", _) => ["Oak", "Ash", "Elm"].map(text).into(),
            ("link", "strength", false) => vec![count(self.draws.below(10))],
            ("link", "strength", true) => vec![count(10)],
            ("mark", "done", _) => vec![Json::Bool(true), Json::Bool(false), Json::Null],
            ("mark", "opens", _) => vec![text(self.draws.choose(&Self::BOARDS))],
            ("board", "parent", _) => {
                let board = *self.draws.choose(&Self::BOARDS);
                let tag = *self.draws.choose(&Self::TAGS);
                vec![
                    Json::Null,
                    ObjectBuilder::new().str("board", board).str("tag", tag).object(),
                ]
            }
            (_, _, _) => vec![text("x")],
        };
        self.draws.pick(&choices).cloned().unwrap_or(Json::Null)
    }

    // A type's registers, each with whether the server writes it; serials and texts take none.
    fn registers(t: &str) -> Vec<(&'static str, bool)> {
        let client = |names: &[&'static str]| -> Vec<(&'static str, bool)> {
            names.iter().map(|name| (*name, false)).collect()
        };
        match t {
            "card" => client(&[
                "title",
                "body",
                "ord",
                "size",
                "claim",
                "tier",
                "attachment",
            ]),
            "run" => vec![("startedAt", false), ("label", false), ("endedAt", true)],
            "lap" => client(&["runId", "at", "weight"]),
            "day" => client(&["score"]),
            "fact" => client(&["value", "at"]),
            "meta" => vec![("title", false), ("visibility", true)],
            "tag" => client(&["label"]),
            "link" => client(&["strength"]),
            "mark" => client(&["done", "opens"]),
            "board" => vec![("parent", true)],
            _ => vec![],
        }
    }

    // An id from a small pool of its type, shared by both accounts, so that global ids collide.
    fn fresh_id(&mut self, t: &str) -> Json {
        let at = self.draws.below(10);
        let id = match t {
            "board" => self.draws.choose(&Self::BOARDS).to_string(),
            "card" => format!("card{at:04}"),
            "run" => format!("run{:05}", at / 3),
            "lap" => format!("lap{at:05}"),
            "day" | "fact" => format!("2027-01-0{}", 1 + at / 2),
            "meta" => "meta".to_string(),
            "tag" | "mark" => self.draws.choose(&Self::TAGS).to_string(),
            "link" => {
                let from = Json::String((*self.draws.choose(&Self::TAGS)).into());
                let to = Json::String((*self.draws.choose(&Self::TAGS)).into());
                return Json::Array([from, to].into());
            }
            _ => format!("note{at:04}"),
        };
        Json::String(id.into())
    }

    // A board whose tree an account may write or read: its own most often, then anyone's, then one of the pool.
    fn board(&mut self, held: Held<'_>, owner: Option<&str>) -> String {
        let own = held.boards(owner);
        let all = held.boards(None);
        let pooled = *self.draws.choose(&Self::BOARDS);

        let chosen = match self.draws.below(100) {
            0..60 => self.draws.pick(&own).copied(),
            60..85 => self.draws.pick(&all).copied(),
            _ => None,
        };
        chosen.unwrap_or(pooled).to_string()
    }
}

impl Replica {
    const fn new(id: &'static str, account: &'static str, actor: &'static str) -> Self {
        Self { id, account, actor }
    }

    fn id(&self) -> &'static str {
        self.id
    }

    fn account(&self) -> &'static str {
        self.account
    }

    fn actor(&self) -> &'static str {
        self.actor
    }
}

impl Draws {
    pub fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    pub fn draw(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mixed = (self.state ^ (self.state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    // A draw below `bound`; a bound of 0 draws 0.
    pub fn below(&mut self, bound: u64) -> u64 {
        self.draw().checked_rem(bound).unwrap_or(0)
    }

    // True `percent` times in a hundred.
    pub fn percent(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    // One item of a list, none of an empty one.
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        let index = self.below(items.len() as u64);
        items.get(usize::try_from(index).unwrap_or(usize::MAX))
    }

    // One item of a list that holds some.
    pub fn choose<'a, T, const N: usize>(&mut self, items: &'a [T; N]) -> &'a T {
        let Some(item) = self.pick(items) else {
            unreachable!("a list of {N} items to choose from holds some");
        };
        item
    }
}
