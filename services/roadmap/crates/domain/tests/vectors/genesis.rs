use std::fs;
use std::path::Path;

use domain::plans::planned::BornLegend;
use domain::values::{KindDescription, KindLabel};

#[test]
fn the_legend_a_roadmap_is_born_with_is_the_shared_contracts_default_kinds() {
    let genesis =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../packages/api-contract/genesis.js");
    let text = fs::read_to_string(genesis).unwrap();

    let block_start = text.find("export const DEFAULT_KINDS = [\n").unwrap();
    let block_length = text[block_start..].find("];\n").unwrap() + "];\n".len();
    let shared = &text[block_start..block_start + block_length];

    let rows: String = BornLegend::genesis()
        .kinds()
        .iter()
        .map(|kind| {
            format!(
                "  {{ id: '{}', hue: '{}', label: '{}', description: '{}' }},\n",
                kind.kind().as_str(),
                kind.hue().name(),
                kind.label().map_or("", KindLabel::as_str),
                kind.description().map_or("", KindDescription::as_str),
            )
        })
        .collect();
    let born = format!("export const DEFAULT_KINDS = [\n{rows}];\n");

    assert_eq!(shared, born);
}
