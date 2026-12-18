use domain::deeds::{ActivityRow, Deed, Deeds};
use domain::ids::{AccountId, GestureId, KindId, StepId, TreeId, TreeSeq};
use domain::records::Hue;
use domain::time::EpochMillis;
use serde_json::Value;

use crate::errors::CopyError;

// A row of the C++ activity log, `tree_ops`: one gesture's deeds in a roadmap at the seq its latest intent took,
// told in the legacy command algebra (CommandJson.cpp).
#[derive(Clone, Debug, PartialEq)]
pub struct LegacyOp {
    tree: String,
    seq: i64,
    actor: String,
    op_id: String,
    verb: String,
    payload: String,
    at: i64,
}

impl LegacyOp {
    // The verbs the C++ server still read that tell nothing the feed shows any more: burned with the algebra.
    const BURNED: [&str; 6] = [
        "AnnotateNode",
        "PruneDangling",
        "ReconnectEdge",
        "ReorderKinds",
        "RepositionNode",
        "TransitiveReduction",
    ];

    pub fn new(
        tree: String,
        seq: i64,
        actor: String,
        op_id: String,
        verb: String,
        payload: String,
        at: i64,
    ) -> LegacyOp {
        LegacyOp {
            tree,
            seq,
            actor,
            op_id,
            verb,
            payload,
            at,
        }
    }

    pub fn tree(&self) -> &str {
        &self.tree
    }

    // The activity row it becomes: its deeds in the feed's words, its gesture where its op names one. None where
    // every verb it told is burned, or its tree is none a roadmap could have.
    pub fn activity_row(&self) -> Result<Option<ActivityRow>, CopyError> {
        let unread = || CopyError::UnreadOp {
            tree: self.tree.as_str().into(),
            seq: self.seq,
            verb: self.verb.as_str().into(),
        };

        let Ok(tree) = TreeId::new(&self.tree) else {
            return Ok(None);
        };
        let payload: Value = serde_json::from_str(&self.payload).map_err(|_| unread())?;
        let deeds = LegacyOp::deeds(&self.verb, &payload).ok_or_else(unread)?;
        if deeds.is_empty() {
            return Ok(None);
        }

        let gesture = self.op_id.strip_prefix("gesture:").map(GestureId::new);
        let seq = u64::try_from(self.seq).map_err(|_| unread())?;
        let at = u64::try_from(self.at).map_err(|_| unread())?;

        Ok(Some(ActivityRow::new(
            tree,
            TreeSeq::new(seq),
            gesture,
            AccountId::new(&self.actor),
            Deeds::new(deeds),
            EpochMillis::new(at),
        )))
    }

    // What one command tells in the feed's words, a batch's members in their order; none where it cannot be read.
    pub fn deeds(verb: &str, payload: &Value) -> Option<Vec<Deed>> {
        let text = |name: &str| payload.get(name).and_then(Value::as_str);
        let step = |name: &str| text(name).and_then(|id| StepId::new(id).ok());
        let kind = || text("id").and_then(|id| KindId::new(id).ok());
        let label = || text("label").map(str::to_owned);
        let hue = |name: &str| {
            let name = text(name)?;
            Hue::palette().into_iter().find(|hue| hue.name() == name)
        };

        let deed = match verb {
            "CreateNode" => Deed::StepAdded {
                step: step("id")?,
                label: label()?,
            },
            "DeleteNode" => Deed::StepRemoved { step: step("id")? },
            "RenameNode" => Deed::StepRenamed {
                step: step("id")?,
                label: label()?,
            },
            "SetNodeColor" => Deed::StepRecolored {
                step: step("id")?,
                hue: hue("color")?,
            },
            "AddKind" => Deed::KindAdded {
                kind: kind()?,
                hue: hue("hue")?,
            },
            "RemoveKind" => Deed::KindRemoved { kind: kind()? },
            "RecolorKind" => Deed::KindRecolored {
                kind: kind()?,
                hue: hue("hue")?,
            },
            "RenameKind" => Deed::KindRenamed {
                kind: kind()?,
                label: label()?,
            },
            "DescribeKind" => Deed::KindDescribed { kind: kind()? },
            "AddEdge" => Deed::Linked {
                from: step("from")?,
                to: step("to")?,
            },
            "RemoveEdge" => Deed::Unlinked {
                from: step("from")?,
                to: step("to")?,
            },
            "Batch" => {
                let mut deeds = Vec::new();
                for member in payload.get("commands")?.as_array()? {
                    let verb = member.get("kind")?.as_str()?;
                    deeds.extend(LegacyOp::deeds(verb, member.get("payload")?)?);
                }
                return Some(deeds);
            }
            burned if LegacyOp::BURNED.contains(&burned) => return Some(Vec::new()),
            _ => return None,
        };

        Some(vec![deed])
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    // A batch tells its members in order, the burned verbs dropped; an unknown verb is no deed the copy guesses.
    #[test]
    fn a_legacy_command_tells_the_deeds_the_feed_shows() {
        let batch = json!({"commands": [
            {"kind": "CreateNode", "payload": {"id": "tie-a-bowline", "label": "Tie a bowline", "icon": "", "color": "sky"}},
            {"kind": "ReorderKinds", "payload": {"order": ["skill", "theory"]}},
            {"kind": "RecolorKind", "payload": {"id": "safety", "hue": "plum"}},
            {"kind": "AddEdge", "payload": {"from": "rig-the-boat", "to": "tie-a-bowline"}},
            {"kind": "SetNodeColor", "payload": {"id": "tie-a-bowline", "color": "gold"}}
        ]});

        let told = LegacyOp::deeds("Batch", &batch);
        let unknown = LegacyOp::deeds("TidyTree", &json!({}));
        let unreadable = LegacyOp::deeds("RenameNode", &json!({"id": "tie-a-bowline"}));

        let step = |id: &str| StepId::new(id).unwrap();
        assert_eq!(
            told,
            Some(vec![
                Deed::StepAdded {
                    step: step("tie-a-bowline"),
                    label: "Tie a bowline".to_owned(),
                },
                Deed::KindRecolored {
                    kind: KindId::new("safety").unwrap(),
                    hue: Hue::Plum,
                },
                Deed::Linked {
                    from: step("rig-the-boat"),
                    to: step("tie-a-bowline"),
                },
                Deed::StepRecolored {
                    step: step("tie-a-bowline"),
                    hue: Hue::Gold,
                },
            ])
        );
        assert_eq!((unknown, unreadable), (None, None));
    }

    #[test]
    fn an_op_of_burned_verbs_alone_becomes_no_activity_and_a_gesture_is_kept() {
        let op = |verb: &str, payload: &str| {
            LegacyOp::new(
                "t_00000000000000a1".to_owned(),
                7,
                "00000000-0000-4000-8000-00000000000a".to_owned(),
                "gesture:john-rename".to_owned(),
                verb.to_owned(),
                payload.to_owned(),
                1_000,
            )
        };

        let burned = op("RepositionNode", "{}").activity_row().unwrap();
        let renamed = op(
            "RenameNode",
            r#"{"id": "rig-the-boat", "label": "Rig the dinghy"}"#,
        )
        .activity_row()
        .unwrap()
        .unwrap();

        assert_eq!(burned, None);
        assert_eq!(
            (
                renamed.seq(),
                renamed.gesture().map(GestureId::as_str),
                renamed.at()
            ),
            (
                TreeSeq::new(7),
                Some("john-rename"),
                EpochMillis::new(1_000)
            )
        );
    }
}
