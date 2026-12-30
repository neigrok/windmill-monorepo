use domain::PRODUCT;
use domain::deeds::{ActivityRow, Deed, Deeds};
use domain::ids::{AccountId, GestureId, KindId, StepId, TreeId, TreeSeq};
use domain::records::Hue;
use domain::repositories::ActivityRepository;
use domain::time::EpochMillis;
use domain::values::AgentName;
use serde_json::{Value, json};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row};
use sync_postgres::errors::{UnreadColumn, store_fault};
use sync_postgres::store::PgHandle;
use sync_server::errors::StoreFault;

// `roadmap.activity`: one row per tree and seq, its deeds as JSON.
#[derive(Default)]
pub struct PgActivity;

impl PgActivity {
    pub fn new() -> PgActivity {
        PgActivity
    }

    // How many rows the table holds.
    pub async fn count(&self, connection: &mut PgConnection) -> Result<u64, StoreFault> {
        let counted: i64 = sqlx::query_scalar("select count(*) from roadmap.activity")
            .fetch_one(connection)
            .await
            .map_err(store_fault)?;

        Ok(counted.cast_unsigned())
    }

    // Every row, by tree and seq.
    pub async fn find_all(
        &self,
        connection: &mut PgConnection,
    ) -> Result<Vec<ActivityRow>, StoreFault> {
        let rows = sqlx::query(
            "select tree, seq, gesture, actor, agent, deeds::text as deeds, at from roadmap.activity
             order by tree collate \"C\", seq",
        )
        .fetch_all(connection)
        .await
        .map_err(store_fault)?;

        rows.iter().map(PgActivity::stored_row).collect()
    }

    pub fn stored_row(row: &PgRow) -> Result<ActivityRow, StoreFault> {
        let tree: String = row.try_get("tree").map_err(store_fault)?;
        let seq: i64 = row.try_get("seq").map_err(store_fault)?;
        let gesture: Option<String> = row.try_get("gesture").map_err(store_fault)?;
        let actor: String = row.try_get("actor").map_err(store_fault)?;
        let agent: Option<String> = row.try_get("agent").map_err(store_fault)?;
        let deeds: String = row.try_get("deeds").map_err(store_fault)?;
        let at: i64 = row.try_get("at").map_err(store_fault)?;

        let tree = TreeId::new(&tree)
            .map_err(|_| UnreadColumn::quoted(PRODUCT, "roadmap.activity.tree", &tree))?;

        let row = ActivityRow::new(
            tree,
            TreeSeq::new(seq.cast_unsigned()),
            gesture.as_deref().map(GestureId::new),
            AccountId::new(&actor),
            PgActivity::stored_deeds(&deeds)?,
            EpochMillis::new(at.cast_unsigned()),
        );
        Ok(row.with_agent(agent.as_deref().and_then(AgentName::new)))
    }

    // Each deed as an object named by its `deed`, in the order told.
    pub fn deeds_json(deeds: &Deeds) -> String {
        let told: Vec<Value> = deeds
            .deeds()
            .iter()
            .map(|deed| match deed {
                Deed::RoadmapRenamed { title } => {
                    json!({"deed": "roadmapRenamed", "title": title})
                }
                Deed::GuideChanged => json!({"deed": "guideChanged"}),
                Deed::StepDescribed { step } => {
                    json!({"deed": "stepDescribed", "step": step.as_str()})
                }
                Deed::StepAdded { step, label } => {
                    json!({"deed": "stepAdded", "step": step.as_str(), "label": label})
                }
                Deed::StepRemoved { step } => json!({"deed": "stepRemoved", "step": step.as_str()}),
                Deed::KindAdded { kind, hue } => {
                    json!({"deed": "kindAdded", "kind": kind.as_str(), "hue": hue.name()})
                }
                Deed::KindRemoved { kind } => json!({"deed": "kindRemoved", "kind": kind.as_str()}),
                Deed::KindRecolored { kind, hue } => {
                    json!({"deed": "kindRecolored", "kind": kind.as_str(), "hue": hue.name()})
                }
                Deed::KindRenamed { kind, label } => {
                    json!({"deed": "kindRenamed", "kind": kind.as_str(), "label": label})
                }
                Deed::KindDescribed { kind } => {
                    json!({"deed": "kindDescribed", "kind": kind.as_str()})
                }
                Deed::StepRenamed { step, label } => {
                    json!({"deed": "stepRenamed", "step": step.as_str(), "label": label})
                }
                Deed::StepRecolored { step, hue } => {
                    json!({"deed": "stepRecolored", "step": step.as_str(), "hue": hue.name()})
                }
                Deed::Linked { from, to } => {
                    json!({"deed": "linked", "from": from.as_str(), "to": to.as_str()})
                }
                Deed::Unlinked { from, to } => {
                    json!({"deed": "unlinked", "from": from.as_str(), "to": to.as_str()})
                }
            })
            .collect();

        Value::Array(told).to_string()
    }

    pub fn stored_deeds(text: &str) -> Result<Deeds, UnreadColumn> {
        let unread = || UnreadColumn::new(PRODUCT, "roadmap.activity.deeds", text.as_bytes());
        let Ok(Value::Array(told)) = serde_json::from_str::<Value>(text) else {
            return Err(unread());
        };

        let mut deeds = Vec::new();
        for deed in &told {
            let text = |name: &str| deed.get(name).and_then(Value::as_str);
            let label = || text("label").map(str::to_owned);
            let step = |name: &str| text(name).and_then(|id| StepId::new(id).ok());
            let kind = || text("kind").and_then(|id| KindId::new(id).ok());
            let hue = || {
                let name = text("hue")?;
                Hue::palette().into_iter().find(|hue| hue.name() == name)
            };

            let read = match text("deed") {
                Some("roadmapRenamed") => text("title").map(|title| Deed::RoadmapRenamed {
                    title: title.to_owned(),
                }),
                Some("guideChanged") => Some(Deed::GuideChanged),
                Some("stepDescribed") => step("step").map(|step| Deed::StepDescribed { step }),
                Some("stepAdded") => {
                    step("step").zip(label()).map(|(step, label)| Deed::StepAdded { step, label })
                }
                Some("stepRemoved") => step("step").map(|step| Deed::StepRemoved { step }),
                Some("kindAdded") => {
                    kind().zip(hue()).map(|(kind, hue)| Deed::KindAdded { kind, hue })
                }
                Some("kindRemoved") => kind().map(|kind| Deed::KindRemoved { kind }),
                Some("kindRecolored") => {
                    kind().zip(hue()).map(|(kind, hue)| Deed::KindRecolored { kind, hue })
                }
                Some("kindRenamed") => {
                    kind().zip(label()).map(|(kind, label)| Deed::KindRenamed { kind, label })
                }
                Some("kindDescribed") => kind().map(|kind| Deed::KindDescribed { kind }),
                Some("stepRenamed") => {
                    step("step").zip(label()).map(|(step, label)| Deed::StepRenamed { step, label })
                }
                Some("stepRecolored") => {
                    step("step").zip(hue()).map(|(step, hue)| Deed::StepRecolored { step, hue })
                }
                Some("linked") => {
                    step("from").zip(step("to")).map(|(from, to)| Deed::Linked { from, to })
                }
                Some("unlinked") => {
                    step("from").zip(step("to")).map(|(from, to)| Deed::Unlinked { from, to })
                }
                Some(_) | None => None,
            };
            deeds.push(read.ok_or_else(unread)?);
        }

        Ok(Deeds::new(deeds))
    }

    // Each row whole; of two rows at one key the later stands.
    pub async fn put(
        &self,
        connection: &mut PgConnection,
        rows: &[&ActivityRow],
    ) -> Result<(), StoreFault> {
        if rows.is_empty() {
            return Ok(());
        }

        let trees: Vec<String> = rows.iter().map(|row| row.tree().text()).collect();
        let seqs: Vec<i64> = rows.iter().map(|row| row.seq().value().cast_signed()).collect();
        let gestures: Vec<Option<&str>> =
            rows.iter().map(|row| row.gesture().map(GestureId::as_str)).collect();
        let actors: Vec<&str> = rows.iter().map(|row| row.actor().as_str()).collect();
        let agents: Vec<Option<&str>> =
            rows.iter().map(|row| row.agent().map(AgentName::as_str)).collect();
        let deeds: Vec<String> =
            rows.iter().map(|row| PgActivity::deeds_json(row.deeds())).collect();
        let ats: Vec<i64> = rows.iter().map(|row| row.at().millis().cast_signed()).collect();

        sqlx::query(
            "insert into roadmap.activity (tree, seq, gesture, actor, agent, deeds, at)
             select tree, seq, gesture, actor, agent, deeds::jsonb, at
             from unnest($1::text[], $2::bigint[], $3::text[], $4::text[], $5::text[], $6::text[], $7::bigint[])
               as row (tree, seq, gesture, actor, agent, deeds, at)
             order by tree, seq
             on conflict (tree, seq) do update set
               gesture = excluded.gesture, actor = excluded.actor, agent = excluded.agent, deeds = excluded.deeds,
               at = excluded.at",
        )
        .bind(trees)
        .bind(seqs)
        .bind(gestures)
        .bind(actors)
        .bind(agents)
        .bind(deeds)
        .bind(ats)
        .execute(connection)
        .await
        .map_err(store_fault)?;

        Ok(())
    }

    pub async fn remove(
        &self,
        connection: &mut PgConnection,
        keys: &[(TreeId, TreeSeq)],
    ) -> Result<(), StoreFault> {
        if keys.is_empty() {
            return Ok(());
        }

        let trees: Vec<String> = keys.iter().map(|(tree, _)| tree.text()).collect();
        let seqs: Vec<i64> = keys.iter().map(|(_, seq)| seq.value().cast_signed()).collect();

        sqlx::query(
            "delete from roadmap.activity activity
             using unnest($1::text[], $2::bigint[]) as removed (tree, seq)
             where activity.tree = removed.tree and activity.seq = removed.seq",
        )
        .bind(trees)
        .bind(seqs)
        .execute(connection)
        .await
        .map_err(store_fault)?;

        Ok(())
    }

    pub async fn purge(
        &self,
        connection: &mut PgConnection,
        trees: &[TreeId],
    ) -> Result<(), StoreFault> {
        let trees: Vec<String> = trees.iter().map(|tree| tree.text()).collect();

        sqlx::query("delete from roadmap.activity where tree = any($1::text[])")
            .bind(trees)
            .execute(connection)
            .await
            .map_err(store_fault)?;

        Ok(())
    }
}

impl<H: PgHandle> ActivityRepository<H> for PgActivity {
    type Fault = StoreFault;

    async fn find_by_gesture(
        &self,
        handle: &mut H,
        gesture: &GestureId,
        trees: &[TreeId],
    ) -> Result<Vec<ActivityRow>, StoreFault> {
        if trees.is_empty() {
            return Ok(Vec::new());
        }

        let tree_texts: Vec<String> = trees.iter().map(|tree| tree.text()).collect();

        let found = sqlx::query(
            "select tree, seq, gesture, actor, agent, deeds::text as deeds, at from roadmap.activity
             where gesture = $1 and tree = any($2::text[])
             order by tree",
        )
        .bind(gesture.as_str())
        .bind(tree_texts)
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        found.iter().map(PgActivity::stored_row).collect()
    }

    async fn find_latest_after(
        &self,
        handle: &mut H,
        tree: TreeId,
        since: TreeSeq,
        limit: usize,
    ) -> Result<Vec<ActivityRow>, StoreFault> {
        let since = i64::try_from(since.value()).unwrap_or(i64::MAX);
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);

        let found = sqlx::query(
            "select * from (
               select tree, seq, gesture, actor, agent, deeds::text as deeds, at from roadmap.activity
               where tree = $1 and seq > $2
               order by seq desc
               limit $3
             ) as latest
             order by seq",
        )
        .bind(tree.text())
        .bind(since)
        .bind(limit)
        .fetch_all(handle.connection())
        .await
        .map_err(store_fault)?;

        found.iter().map(PgActivity::stored_row).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_deed_reads_back_as_it_was_stored_and_an_unknown_one_is_named_with_its_column() {
        let step = |id: &str| StepId::new(id).unwrap();
        let kind = |id: &str| KindId::new(id).unwrap();
        let deeds = Deeds::new(vec![
            Deed::RoadmapRenamed {
                title: "Big plan".to_owned(),
            },
            Deed::GuideChanged,
            Deed::StepDescribed {
                step: step("big-task"),
            },
            Deed::StepAdded {
                step: step("big-task"),
                label: "Big task".to_owned(),
            },
            Deed::StepRemoved {
                step: step("old-task"),
            },
            Deed::KindAdded {
                kind: kind("learn"),
                hue: Hue::Brick,
            },
            Deed::KindRemoved {
                kind: kind("milestone"),
            },
            Deed::KindRecolored {
                kind: kind("build"),
                hue: Hue::Gold,
            },
            Deed::KindRenamed {
                kind: kind("build"),
                label: "Make".to_owned(),
            },
            Deed::KindDescribed {
                kind: kind("build"),
            },
            Deed::StepRenamed {
                step: step("big-task"),
                label: "Bigger task".to_owned(),
            },
            Deed::StepRecolored {
                step: step("big-task"),
                hue: Hue::Sky,
            },
            Deed::Linked {
                from: step("big-task"),
                to: step("small-task"),
            },
            Deed::Unlinked {
                from: step("small-task"),
                to: step("old-task"),
            },
        ]);

        let stored = PgActivity::deeds_json(&deeds);
        let unknown = PgActivity::stored_deeds(r#"[{"deed":"tidied","label":"Big task"}]"#);

        assert_eq!(PgActivity::stored_deeds(&stored), Ok(deeds));
        assert_eq!(
            unknown.map_err(|error| error.to_string()),
            Err("roadmap.activity.deeds holds 38 bytes, which roadmap does not read".to_owned())
        );
    }
}
