use device_graph::captions::caption::{Anchor, Caption, CaptionRecords, Rank};
use device_graph::captions::placer::{CaptionPlacer, Moment};
use device_graph::captions::wrapping::{CaptionSize, CaptionTexts, Wrapping};
use device_graph::roadmap::Roadmap;
use device_graph::steps::StepId;

use crate::fixture::{CaptionRow, Fixture, PassRow};

#[test]
fn every_pass_leaves_the_captions_the_web_leaves() {
    for fixture in Fixture::all() {
        let picture = fixture.picture();
        let texts = wrapped_by_the_fixtures_ruler(picture.roadmap());
        for row in &fixture.canvases {
            let canvas = row.canvas();
            let placer = CaptionPlacer::new(&picture, &texts, &canvas);

            let mut records = CaptionRecords::empty();
            for pass in &row.passes {
                let selected = pass.selected.as_deref().map(StepId::new);
                let hovered = pass.hovered.as_deref().map(StepId::new);
                let moment = Moment::new(pass.camera.camera(), pass.now, selected, hovered);

                let placed = placer.place(&moment, &records);
                let captions: Vec<CaptionRow> = placed
                    .captions()
                    .iter()
                    .map(|caption| CaptionRow::new(picture.roadmap(), caption))
                    .collect();

                let place = format!("{} on the {} at {} ms", fixture.name, row.name, pass.now);
                assert_eq!(rank_number(pass), pass.rank_limit, "{place}");
                assert_eq!(captions, pass.captions, "{place}");
                assert_eq!(
                    placed.records().next_deadline(),
                    pass.next_deadline,
                    "{place}"
                );
                records = placed.into_records();
            }
        }
    }
}

// The host's part: it measures each text it is asked for, and here every code point is 6.65 px wide.
fn wrapped_by_the_fixtures_ruler(roadmap: &Roadmap) -> CaptionTexts {
    let mut wrapping = CaptionTexts::empty(CaptionSize::USUAL).wrap(roadmap);
    for _ in 0..300 {
        let lacks = match wrapping {
            Wrapping::Wrapped(texts) => return texts,
            Wrapping::Lacks(lacks) => lacks,
        };
        let widths: Vec<f64> =
            lacks.texts().iter().map(|text| 6.65 * text.chars().count() as f64).collect();
        wrapping = lacks.measured(&widths).unwrap();
    }
    panic!("the wrapping still asks after 300 rounds")
}

fn rank_number(pass: &PassRow) -> u8 {
    match Rank::last_named(pass.camera.zoom) {
        Rank::Selected => 0,
        Rank::Hovered => 1,
        Rank::Family => 2,
        Rank::Landmark => 3,
        Rank::Frontier => 4,
        Rank::Rest => 5,
    }
}

impl CaptionRow {
    fn new(roadmap: &Roadmap, caption: &Caption<'_>) -> CaptionRow {
        CaptionRow {
            id: roadmap.steps()[caption.step().index()].id().as_str().to_owned(),
            anchor: match caption.anchor() {
                Anchor::Below => 0,
                Anchor::Above => 1,
                Anchor::Right => 2,
                Anchor::Left => 3,
            },
            left: caption.left(),
            top: caption.top(),
            width: caption.width(),
            height: caption.height(),
            lines: caption.lines().to_vec(),
            shown: caption.shown(),
        }
    }
}
