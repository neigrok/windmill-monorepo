use std::collections::{BTreeMap, BTreeSet};

use domain::deeds::ActivityRow;
use domain::gallery::{Exhibit, Fork, Listing};
use domain::ids::AccountId;
use domain::records::{Hue, Visibility};
use serde_json::{Value, json};
use storage::activity::PgActivity;
use sync_core::json::Json;
use sync_server::ports::store::ScopeState;

use crate::errors::CopyError;
use crate::source::SourceSnapshot;
use crate::verification::cpp_answers::CppAnswers;

// What roadmap's own tables should hold, built apart from the projections from source rows and C++ list_trees.
pub struct ExpectedTables {
    activity: BTreeMap<String, Value>,
    forks: BTreeMap<String, Value>,
    listings: BTreeMap<String, Value>,
}

impl ExpectedTables {
    // Each legacy verb the feed tells. A `hue` is one of the palette, else the C++ server skipped the row.
    pub const TOLD: [ToldVerb; 11] = [
        ToldVerb {
            verb: "CreateNode",
            deed: "stepAdded",
            members: &[("step", "id"), ("label", "label")],
        },
        ToldVerb {
            verb: "DeleteNode",
            deed: "stepRemoved",
            members: &[("step", "id")],
        },
        ToldVerb {
            verb: "RenameNode",
            deed: "stepRenamed",
            members: &[("step", "id"), ("label", "label")],
        },
        ToldVerb {
            verb: "SetNodeColor",
            deed: "stepRecolored",
            members: &[("step", "id"), ("hue", "color")],
        },
        ToldVerb {
            verb: "AddKind",
            deed: "kindAdded",
            members: &[("kind", "id"), ("hue", "hue")],
        },
        ToldVerb {
            verb: "RemoveKind",
            deed: "kindRemoved",
            members: &[("kind", "id")],
        },
        ToldVerb {
            verb: "RecolorKind",
            deed: "kindRecolored",
            members: &[("kind", "id"), ("hue", "hue")],
        },
        ToldVerb {
            verb: "RenameKind",
            deed: "kindRenamed",
            members: &[("kind", "id"), ("label", "label")],
        },
        ToldVerb {
            verb: "DescribeKind",
            deed: "kindDescribed",
            members: &[("kind", "id")],
        },
        ToldVerb {
            verb: "AddEdge",
            deed: "linked",
            members: &[("from", "from"), ("to", "to")],
        },
        ToldVerb {
            verb: "RemoveEdge",
            deed: "unlinked",
            members: &[("from", "from"), ("to", "to")],
        },
    ];

    pub fn new(snapshot: &SourceSnapshot, answers: &CppAnswers) -> ExpectedTables {
        let trees = snapshot.trees();

        let mut activity = BTreeMap::new();
        for op in snapshot.ops() {
            if !trees.contains_key(op.tree()) {
                continue;
            }
            let Ok(payload) = serde_json::from_str::<Value>(op.payload()) else {
                continue;
            };
            let Some(deeds) = ExpectedTables::told_deeds(op.verb(), &payload) else {
                continue;
            };
            if deeds.is_empty() {
                continue;
            }

            let row = json!({
                "tree": op.tree(),
                "seq": op.seq(),
                "gesture": op.op_id().strip_prefix("gesture:"),
                "actor": op.actor(),
                "deeds": deeds,
                "at": op.at(),
            });
            activity.insert(format!("{} {}", op.tree(), op.seq()), row);
        }

        let mut forks = BTreeMap::new();
        for (tree, scope) in &trees {
            if scope.state() != ScopeState::Alive {
                continue;
            }
            let meta = scope.rows().iter().find(|row| row.type_name() == "meta");
            let forked_from =
                meta.and_then(|meta| meta.json().get("f")?.get("forkedFrom")?.as_array()?.first());
            let Some(Json::String(source)) = forked_from else {
                continue;
            };
            let fork = json!({"fork": tree, "source": &**source, "owner": scope.owner().as_str()});
            forks.insert((*tree).to_owned(), fork);
        }

        let mut listings = BTreeMap::new();
        for (owner, pages) in answers.list_trees() {
            if AccountId::new(owner).is_house() {
                continue;
            }
            let listed =
                pages.pages().iter().filter_map(|page| page.get("trees")?.as_array()).flatten();
            for summary in listed {
                let Some(tree) = summary.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let title = summary.get("title").and_then(Value::as_str).unwrap_or_default();
                let total = summary.get("total").and_then(Value::as_u64).unwrap_or_default();
                if title.trim_matches(&Exhibit::TITLE_BLANKS[..]).is_empty()
                    || total < Exhibit::MIN_STEPS as u64
                {
                    continue;
                }

                let fork_count = forks.values().filter(|fork| fork["source"] == tree).count();
                let reach = trees.get(tree).and_then(|scope| {
                    let meta = scope.rows().iter().find(|row| row.type_name() == "meta")?;
                    let reach = meta.json().get("f")?.get("reach")?.as_array()?.first()?;
                    reach.as_str().map(str::to_owned)
                });
                let listing = json!({
                    "tree": tree,
                    "owner": owner,
                    "title": title,
                    "done": summary.get("done"),
                    "total": total,
                    "forks": fork_count,
                    "updatedAt": summary.get("updatedAt"),
                    "source": forks.get(tree).map(|fork| fork["source"].clone()),
                    "reach": reach.unwrap_or_else(|| "private".to_owned()),
                });
                listings.insert(tree.to_owned(), listing);
            }
        }

        ExpectedTables {
            activity,
            forks,
            listings,
        }
    }

    // The deeds one command tells by the verb table, in order; none where the C++ server skipped the row.
    pub fn told_deeds(verb: &str, payload: &Value) -> Option<Vec<Value>> {
        if verb == "Batch" {
            let mut deeds = Vec::new();
            let members =
                payload.get("commands").and_then(Value::as_array).cloned().unwrap_or_default();
            for member in members {
                let verb = member.get("kind").and_then(Value::as_str).unwrap_or_default();
                let payload = member.get("payload").cloned().unwrap_or(Value::Null);
                deeds.extend(ExpectedTables::told_deeds(verb, &payload)?);
            }
            return Some(deeds);
        }
        if verb == "DescribeKind" && payload.get("description").is_none() {
            return Some(Vec::new());
        }
        let Some(told_verb) = ExpectedTables::TOLD.iter().find(|told| told.verb == verb) else {
            return Some(Vec::new());
        };

        let mut told = serde_json::Map::new();
        told.insert("deed".to_owned(), json!(told_verb.deed));
        for (member, read_from) in told_verb.members {
            let value = payload.get(read_from).and_then(Value::as_str);
            if *member == "hue" && !Hue::palette().iter().any(|hue| Some(hue.name()) == value) {
                return None;
            }
            told.insert((*member).to_owned(), json!(value.unwrap_or_default()));
        }

        Some(vec![Value::Object(told)])
    }

    // Holds every activity row written to the one its tree_ops row tells, field by field.
    pub fn check_activity(&self, written: &[ActivityRow]) -> Result<(), CopyError> {
        let mut written_rows = BTreeMap::new();
        for row in written {
            let deeds = PgActivity::deeds_json(row.deeds());
            let json = json!({
                "tree": row.tree().text(),
                "seq": row.seq().value(),
                "gesture": row.gesture().map(|gesture| gesture.as_str()),
                "actor": row.actor().as_str(),
                "deeds": serde_json::from_str::<Value>(&deeds).unwrap_or(Value::Null),
                "at": row.at().millis(),
            });
            written_rows.insert(format!("{} {}", row.tree().text(), row.seq().value()), json);
        }

        ExpectedTables::check_keyed("roadmap.activity", &self.activity, &written_rows)
    }

    // Holds every fork written to the one a source meta names.
    pub fn check_forks(&self, written: &[Fork]) -> Result<(), CopyError> {
        let written_forks: BTreeMap<String, Value> = written
            .iter()
            .map(|fork| {
                let json = json!({"fork": fork.fork().text(), "source": fork.source().text(), "owner": fork.owner().as_str()});
                (fork.fork().text(), json)
            })
            .collect();

        ExpectedTables::check_keyed("roadmap.forks", &self.forks, &written_forks)
    }

    // Holds each listing to its owner's C++ list_trees summary, the forks expected and its meta's reach.
    pub fn check_listings(&self, written: &[Listing]) -> Result<(), CopyError> {
        let written_listings: BTreeMap<String, Value> = written
            .iter()
            .map(|listing| {
                let reach = match listing.reach() {
                    Visibility::Private => "private",
                    Visibility::Public => "public",
                };
                let json = json!({
                    "tree": listing.tree().text(),
                    "owner": listing.owner().as_str(),
                    "title": listing.cover().title(),
                    "done": listing.cover().counts().done(),
                    "total": listing.cover().counts().total(),
                    "forks": listing.ranking().forks(),
                    "updatedAt": listing.ranking().updated_at().millis(),
                    "source": listing.source().map(|source| source.text()),
                    "reach": reach,
                });
                (listing.tree().text(), json)
            })
            .collect();

        ExpectedTables::check_keyed("roadmap.listings", &self.listings, &written_listings)
    }

    // Holds each written row to the one expected at its key, naming the first field that differs.
    pub fn check_keyed(
        table: &'static str,
        expected: &BTreeMap<String, Value>,
        written: &BTreeMap<String, Value>,
    ) -> Result<(), CopyError> {
        let keys: BTreeSet<&String> = expected.keys().chain(written.keys()).collect();
        for key in keys {
            let otherwise = |field: &str| CopyError::ProjectedOtherwise {
                table,
                key: key.as_str().into(),
                field: field.into(),
            };
            let (Some(expected), Some(written)) = (expected.get(key), written.get(key)) else {
                return Err(otherwise("row"));
            };
            let differences = CppAnswers::find_differences(expected, written);
            if let Some(first) = differences.first() {
                return Err(otherwise(first));
            }
        }

        Ok(())
    }
}

// A legacy verb the feed tells: its deed, and each deed member beside the payload member it is read from.
pub struct ToldVerb {
    verb: &'static str,
    deed: &'static str,
    members: &'static [(&'static str, &'static str)],
}
