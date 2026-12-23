use crate::passages::Atoms;
use crate::rules::SelectionRules;
use crate::verdicts::{Curation, CuratorQuestion};

// The model and the effort both of Echoes' calls run at. Named by hand, since the AI service serves a class, not a model.
const SERVED_MODEL: &str = "claude-sonnet-5";
const EFFORT: &str = "low";

// What cut a page's passages. A page is cut again when it moves.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SegmentVersion(String);

impl SegmentVersion {
    pub fn new(text: &str) -> SegmentVersion {
        SegmentVersion(text.to_owned())
    }

    pub fn served() -> SegmentVersion {
        let grammar = Atoms::GRAMMAR_VERSION;
        let prompt = digest(Atoms::PROMPT.as_bytes());
        SegmentVersion(format!("{SERVED_MODEL}/{EFFORT}/{grammar}/{prompt}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// What placed the passages, as the embedder names itself. Vectors of two versions are never compared.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct EmbedVersion(String);

impl EmbedVersion {
    pub fn new(text: &str) -> EmbedVersion {
        EmbedVersion(text.to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// Which curator judged an echo: its model, its prompt, and its floor in thousandths.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CuratorVersion(String);

impl CuratorVersion {
    pub fn new(text: &str) -> CuratorVersion {
        CuratorVersion(text.to_owned())
    }

    pub fn served() -> CuratorVersion {
        let prompt = digest(CuratorQuestion::PROMPT.as_bytes());
        let floor = (Curation::RELATION_FLOOR * 1_000.0).round();
        CuratorVersion(format!("{SERVED_MODEL}/{EFFORT}/{prompt}/f{floor}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// What judged a page: the curator, and every number selection runs by.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct JudgeVersion(String);

impl JudgeVersion {
    pub fn new(text: &str) -> JudgeVersion {
        JudgeVersion(text.to_owned())
    }

    pub fn served(rules: &SelectionRules) -> JudgeVersion {
        let curator = CuratorVersion::served();
        let knobs: Vec<u8> = rules.knobs().iter().flat_map(|knob| knob.to_le_bytes()).collect();
        JudgeVersion(format!("{}/{}", curator.as_str(), digest(&knobs)))
    }

    // Its curator is all but the digest at its end.
    pub fn curator(&self) -> CuratorVersion {
        let curator = self.0.rsplit_once('/').map_or(self.as_str(), |(curator, _)| curator);

        CuratorVersion::new(curator)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

// Everything a derivation is made with. A settled page is due again where any of the three differs from what is served.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PipelineVersions {
    segment: SegmentVersion,
    embed: EmbedVersion,
    judge: JudgeVersion,
}

impl PipelineVersions {
    pub fn new(
        segment: SegmentVersion,
        embed: EmbedVersion,
        judge: JudgeVersion,
    ) -> PipelineVersions {
        PipelineVersions {
            segment,
            embed,
            judge,
        }
    }

    // What this build makes echoes with, beside the embedder it is given.
    pub fn served(embed: EmbedVersion, rules: &SelectionRules) -> PipelineVersions {
        PipelineVersions::new(SegmentVersion::served(), embed, JudgeVersion::served(rules))
    }

    pub fn segment(&self) -> &SegmentVersion {
        &self.segment
    }

    pub fn embed(&self) -> &EmbedVersion {
        &self.embed
    }

    pub fn judge(&self) -> &JudgeVersion {
        &self.judge
    }
}

// FNV-1a over 32 bits: it tells a change, and is written into rows that must go on matching.
fn digest(bytes: &[u8]) -> String {
    let hash = bytes.iter().fold(2_166_136_261_u32, |hash, byte| {
        (hash ^ u32::from(*byte)).wrapping_mul(16_777_619)
    });

    format!("{hash:08x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    // Written by the C++ server's own code for its models, prompts and knobs.
    #[test]
    fn the_versions_are_those_the_stored_rows_carry() {
        let served = PipelineVersions::served(EmbedVersion::new("any"), &SelectionRules::SHIPPED);

        assert_eq!(
            served.segment().as_str(),
            "claude-sonnet-5/low/atoms.v3/9b1bc905"
        );
        assert_eq!(
            served.judge().as_str(),
            "claude-sonnet-5/low/7e7dea1d/f600/43703d48"
        );
        assert_eq!(
            served.judge().curator().as_str(),
            "claude-sonnet-5/low/7e7dea1d/f600"
        );
    }

    // The embedder names its own version, so its source is where that string can move.
    #[test]
    fn the_embedder_reports_the_version_the_stored_vectors_carry() {
        let embedder = include_str!("../../../../embedder/embedder.js");

        let reported: Vec<&str> = embedder
            .lines()
            .filter_map(|line| line.strip_prefix("export const VERSION = '")?.strip_suffix("';"))
            .collect();

        assert_eq!(
            reported,
            ["paraphrase-multilingual-MiniLM-L12-v2.q8.mean.l2"]
        );
    }
}
