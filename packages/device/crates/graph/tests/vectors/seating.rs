use device_graph::picture::{LinkKind, Tier};

use crate::fixture::{BoundsRow, Fixture, LinkRow};

#[test]
fn every_step_sits_where_the_web_seats_it() {
    for fixture in Fixture::all() {
        let picture = fixture.picture();
        let seats: Vec<[f64; 2]> =
            picture.seats().iter().map(|seat| [seat.x(), seat.y()]).collect();

        assert_eq!(seats, fixture.seats, "{}", fixture.name);
    }
}

#[test]
fn every_step_is_drawn_in_its_tier() {
    for fixture in Fixture::all() {
        let picture = fixture.picture();
        let tiers: Vec<u8> = picture
            .tiers()
            .iter()
            .map(|tier| match tier {
                Tier::Locked => 0,
                Tier::Available => 1,
                Tier::Complete => 2,
            })
            .collect();

        assert_eq!(tiers, fixture.tiers, "{}", fixture.name);
    }
}

#[test]
fn every_link_is_of_the_kind_and_the_bow_the_web_draws() {
    for fixture in Fixture::all() {
        let picture = fixture.picture();
        let ids: Vec<&str> =
            picture.roadmap().steps().iter().map(|step| step.id().as_str()).collect();
        let links: Vec<LinkRow> = picture
            .links()
            .iter()
            .map(|link| LinkRow {
                from: ids[link.from().index()].to_owned(),
                to: ids[link.to().index()].to_owned(),
                kind: match link.kind() {
                    LinkKind::Trunk => "trunk".to_owned(),
                    LinkKind::InBranch => "in-branch".to_owned(),
                    LinkKind::CrossBranch => "cross-branch".to_owned(),
                },
                sway: link.sway().value(),
                cx: link.curve().control().x(),
                cy: link.curve().control().y(),
            })
            .collect();

        assert_eq!(links, fixture.links, "{}", fixture.name);
    }
}

#[test]
fn the_bounds_hold_every_seat() {
    for fixture in Fixture::all() {
        let picture = fixture.picture();
        let bounds = BoundsRow {
            min_x: picture.bounds().left(),
            min_y: picture.bounds().top(),
            max_x: picture.bounds().right(),
            max_y: picture.bounds().bottom(),
        };

        assert_eq!(bounds, fixture.bounds, "{}", fixture.name);
    }
}
