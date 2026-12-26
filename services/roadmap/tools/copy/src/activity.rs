use product_roadmap::deeds::{ActivityRow, Deed, Deeds};
use product_roadmap::ids::{AccountId, GestureId, KindId, StepId, TreeId, TreeSeq};
use product_roadmap::records::Hue;
use product_roadmap::time::EpochMillis;
use serde_json::Value;

use crate::errors::CopyError;

// A row of the C++ activity log, `tree_ops`: one gesture's deeds at one seq, in the legacy command algebra.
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
    // The verbs the C++ server still read that tell nothing the service's feed shows: burned with the algebra.
    pub const BURNED: [&str; 6] = [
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

    pub fn seq(&self) -> i64 {
        self.seq
    }

    pub fn actor(&self) -> &str {
        &self.actor
    }

    pub fn op_id(&self) -> &str {
        &self.op_id
    }

    pub fn verb(&self) -> &str {
        &self.verb
    }

    pub fn payload(&self) -> &str {
        &self.payload
    }

    pub fn at(&self) -> i64 {
        self.at
    }

    // What the row tells, read as leniently as the C++ server read it; refused for a verb or an id it never read.
    pub fn activity_row(&self, tree: TreeId) -> Result<ReadOp, CopyError> {
        let unread = || CopyError::UnreadOp {
            tree: self.tree.as_str().into(),
            seq: self.seq,
            verb: self.verb.as_str().into(),
        };

        let Ok(payload) = serde_json::from_str::<Value>(&self.payload) else {
            return Ok(ReadOp::Skipped(SkippedOp::UnreadablePayload));
        };
        let deeds = match LegacyOp::deeds(&self.verb, &payload).ok_or_else(unread)? {
            Told::Deeds(deeds) => deeds,
            Told::Skipped(skipped) => return Ok(ReadOp::Skipped(skipped)),
        };
        if deeds.is_empty() {
            return Ok(ReadOp::Untold);
        }

        let gesture = self.op_id.strip_prefix("gesture:").map(GestureId::new);
        let seq = u64::try_from(self.seq).map_err(|_| unread())?;
        let at = u64::try_from(self.at).map_err(|_| unread())?;

        Ok(ReadOp::Told(ActivityRow::new(
            tree,
            TreeSeq::new(seq),
            gesture,
            AccountId::new(&self.actor),
            Deeds::new(deeds),
            EpochMillis::new(at),
        )))
    }

    // One command's deeds, a batch's in order: a missing label reads empty, a hue off the palette skips the row.
    pub fn deeds(verb: &str, payload: &Value) -> Option<Told> {
        let payload = LegacyPayload::new(payload);

        let deed = match verb {
            "CreateNode" => Deed::StepAdded {
                step: payload.step("id")?,
                label: payload.label()?,
            },
            "DeleteNode" => Deed::StepRemoved {
                step: payload.step("id")?,
            },
            "RenameNode" => Deed::StepRenamed {
                step: payload.step("id")?,
                label: payload.label()?,
            },
            "SetNodeColor" => {
                let step = payload.step("id")?;
                let Some(hue) = payload.hue("color") else {
                    return Some(Told::Skipped(SkippedOp::OffPaletteColour));
                };
                Deed::StepRecolored { step, hue }
            }
            "AddKind" => {
                let kind = payload.kind()?;
                let Some(hue) = payload.hue("hue") else {
                    return Some(Told::Skipped(SkippedOp::OffPaletteHue));
                };
                Deed::KindAdded { kind, hue }
            }
            "RemoveKind" => Deed::KindRemoved {
                kind: payload.kind()?,
            },
            "RecolorKind" => {
                let kind = payload.kind()?;
                let Some(hue) = payload.hue("hue") else {
                    return Some(Told::Skipped(SkippedOp::OffPaletteHue));
                };
                Deed::KindRecolored { kind, hue }
            }
            "RenameKind" => Deed::KindRenamed {
                kind: payload.kind()?,
                label: payload.label()?,
            },
            "DescribeKind" => {
                let kind = payload.kind()?;
                if !payload.describes() {
                    return Some(Told::Deeds(Vec::new()));
                }
                Deed::KindDescribed { kind }
            }
            "AddEdge" => Deed::Linked {
                from: payload.step("from")?,
                to: payload.step("to")?,
            },
            "RemoveEdge" => Deed::Unlinked {
                from: payload.step("from")?,
                to: payload.step("to")?,
            },
            "Batch" => return LegacyOp::batch_deeds(&payload),
            other => {
                let is_burned = LegacyOp::BURNED.contains(&other);
                return is_burned.then(|| Told::Deeds(Vec::new()));
            }
        };

        Some(Told::Deeds(vec![deed]))
    }

    // A batch tells its members' deeds in order; one member the C++ server skipped skips the whole row.
    pub fn batch_deeds(payload: &LegacyPayload) -> Option<Told> {
        let mut deeds = Vec::new();
        for member in payload.members()? {
            let verb = member.get("kind")?.as_str()?;
            let member_payload = member.get("payload")?;

            match LegacyOp::deeds(verb, member_payload)? {
                Told::Deeds(told) => deeds.extend(told),
                Told::Skipped(skipped) => return Some(Told::Skipped(skipped)),
            }
        }
        Some(Told::Deeds(deeds))
    }
}

// A legacy command's payload as CommandJson.cpp reads it: ids that must parse, a label read leniently, a palette hue.
pub struct LegacyPayload<'p> {
    payload: &'p Value,
}

impl<'p> LegacyPayload<'p> {
    pub fn new(payload: &'p Value) -> LegacyPayload<'p> {
        LegacyPayload { payload }
    }

    pub fn text(&self, name: &str) -> Option<&'p str> {
        self.payload.get(name).and_then(Value::as_str)
    }

    pub fn step(&self, name: &str) -> Option<StepId> {
        StepId::new(self.text(name)?).ok()
    }

    pub fn kind(&self) -> Option<KindId> {
        KindId::new(self.text("id")?).ok()
    }

    // The label, empty where the payload lacks one; none where it is no string.
    pub fn label(&self) -> Option<String> {
        match self.payload.get("label") {
            None | Some(Value::Null) => Some(String::new()),
            Some(Value::String(label)) => Some(label.clone()),
            Some(_) => None,
        }
    }

    // The palette hue it names; none for a hue off the palette, which the C++ server could not decode.
    pub fn hue(&self, name: &str) -> Option<Hue> {
        let name = self.text(name)?;
        Hue::palette().into_iter().find(|hue| hue.name() == name)
    }

    // Whether a kind's description is set at all; an unset one tells nothing.
    pub fn describes(&self) -> bool {
        self.payload.get("description").is_some()
    }

    // A batch's members, each its verb beside its own payload; none where one cannot be read.
    pub fn members(&self) -> Option<&'p [Value]> {
        let members = self.payload.get("commands")?.as_array()?;

        Some(members.as_slice())
    }
}

// What one legacy command tells: its deeds, none for a burned verb, or a row the C++ server skipped.
#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    Deeds(Vec<Deed>),
    Skipped(SkippedOp),
}

// What a tree_ops row becomes: an activity row, none for no deed the feed shows, or none as C++ skipped it.
#[derive(Clone, Debug, PartialEq)]
pub enum ReadOp {
    Told(ActivityRow),
    Untold,
    Skipped(SkippedOp),
}

// Why the C++ server skipped a tree_ops row, and the copy with it: a payload or a command it could not decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SkippedOp {
    UnreadablePayload,
    OffPaletteColour,
    OffPaletteHue,
}

impl SkippedOp {
    pub fn code(self) -> &'static str {
        match self {
            SkippedOp::UnreadablePayload => "unreadable-payload",
            SkippedOp::OffPaletteColour => "off-palette-colour",
            SkippedOp::OffPaletteHue => "off-palette-hue",
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    // A batch tells its members in order without burned verbs or an unset description; an unknown verb tells none.
    #[test]
    fn a_legacy_command_tells_the_deeds_the_feed_shows() {
        let batch = json!({"commands": [
            {"kind": "CreateNode", "payload": {"id": "tie-a-bowline", "label": "Tie a bowline", "icon": "", "color": "sky"}},
            {"kind": "ReorderKinds", "payload": {"order": ["skill", "theory"]}},
            {"kind": "RecolorKind", "payload": {"id": "safety", "hue": "plum"}},
            {"kind": "AddEdge", "payload": {"from": "rig-the-boat", "to": "tie-a-bowline"}},
            {"kind": "DescribeKind", "payload": {"id": "safety"}},
            {"kind": "SetNodeColor", "payload": {"id": "tie-a-bowline", "color": "gold"}}
        ]});

        let told = LegacyOp::deeds("Batch", &batch);
        let unknown = LegacyOp::deeds("TidyTree", &json!({}));
        let unreadable = LegacyOp::deeds("RenameNode", &json!({"label": "Rig the dinghy"}));

        let step = |id: &str| StepId::new(id).unwrap();
        assert_eq!(
            told,
            Some(Told::Deeds(vec![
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
            ]))
        );
        assert_eq!((unknown, unreadable), (None, None));
    }

    // As the C++ server read them: no JSON or an off-palette colour skips the row, a member's too; no label reads empty.
    #[test]
    fn a_row_the_cpp_server_skipped_is_skipped_and_a_missing_label_reads_empty() {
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
        let tree = TreeId::new("t_00000000000000a1").unwrap();

        let recolored = op(
            "SetNodeColor",
            r#"{"id": "rig-the-boat", "color": "mauve"}"#,
        );
        let batched = op(
            "Batch",
            r#"{"commands": [{"kind": "RenameNode", "payload": {"id": "rig-the-boat", "label": "Rig"}},
                {"kind": "AddKind", "payload": {"id": "safety", "hue": "teal"}}]}"#,
        );
        let unparsed = op("RenameNode", r#"{"id": "rig-the-boat", "label": "#);
        let burned = op("RepositionNode", "{}");
        let unlabelled = op("CreateNode", r#"{"id": "rig-the-boat"}"#);

        let read: Vec<ReadOp> = [recolored, batched, unparsed, burned, unlabelled]
            .iter()
            .map(|op| op.activity_row(tree).unwrap())
            .collect();

        let added = ActivityRow::new(
            tree,
            TreeSeq::new(7),
            Some(GestureId::new("john-rename")),
            AccountId::new("00000000-0000-4000-8000-00000000000a"),
            Deeds::new(vec![Deed::StepAdded {
                step: StepId::new("rig-the-boat").unwrap(),
                label: String::new(),
            }]),
            EpochMillis::new(1_000),
        );
        assert_eq!(
            read,
            [
                ReadOp::Skipped(SkippedOp::OffPaletteColour),
                ReadOp::Skipped(SkippedOp::OffPaletteHue),
                ReadOp::Skipped(SkippedOp::UnreadablePayload),
                ReadOp::Untold,
                ReadOp::Told(added),
            ]
        );
    }
}
