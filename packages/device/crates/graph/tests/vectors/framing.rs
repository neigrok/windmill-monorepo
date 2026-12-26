use device_graph::steps::StepId;
use device_graph::theme::{PHONE_WORKING_ZOOM, WORKING_ZOOM};

use crate::fixture::{CameraRow, Fixture, FocusRow};

#[test]
fn a_roadmap_is_framed_on_a_phone_and_in_a_browser() {
    for fixture in Fixture::all() {
        let picture = fixture.picture();
        for row in &fixture.canvases {
            let working_zoom = match row.name.as_str() {
                "phone" => PHONE_WORKING_ZOOM,
                "desktop" => WORKING_ZOOM,
                name => panic!("no canvas is named {name}"),
            };
            assert_eq!(row.working_zoom, working_zoom);

            let canvas = row.canvas();
            let focus: Vec<FocusRow> = row
                .focus
                .iter()
                .map(|focus| {
                    let camera = canvas.focus(&picture, &StepId::new(&focus.step)).unwrap();
                    FocusRow {
                        step: focus.step.clone(),
                        x: camera.centre().x(),
                        y: camera.centre().y(),
                        zoom: camera.zoom(),
                    }
                })
                .collect();

            let place = format!("{} on the {}", fixture.name, row.name);
            assert_eq!(CameraRow::new(&canvas.fit(&picture)), row.fit, "{place}");
            assert_eq!(canvas.floor(&picture), row.floor, "{place}");
            assert_eq!(focus, row.focus, "{place}");
        }
    }
}
