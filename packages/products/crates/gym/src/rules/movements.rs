use crate::changes::{Change, Changes};
use crate::errors::{RecordRef, Refusal};
use crate::intent::Write;
use crate::movement::{MovementOverride, Movements, OwnMovement};

pub fn name_own_movement(write: &Write<OwnMovement>, is_renamed: bool) -> Result<Changes, Refusal> {
    let (stored, joined) = match write {
        Write::Created(joined) => (None, joined),
        Write::Changed { stored, joined } => (Some(stored), joined),
        Write::Ended(movement) => return Err(Refusal::MovementEnded(movement.id().clone())),
    };
    if stored.is_none() || is_renamed {
        joined.name().refuse_blank(RecordRef::Movement(joined.id().clone()))?;
    }

    let Some(before) = stored.map(OwnMovement::name).filter(|name| *name != joined.name()) else {
        return Ok(Changes::default());
    };
    Ok(Changes::new(vec![Change::MovementRenamed {
        movement: joined.id().clone(),
        aliases: joined.aliases().renamed(before, joined.name()),
    }]))
}

// A seed's override may name it; an own movement's says only what it is loaded with, its name being its own.
pub fn override_movement(
    stored: Option<&MovementOverride>,
    joined: &MovementOverride,
    is_renamed: bool,
    movements: &Movements,
) -> Result<Changes, Refusal> {
    let movement = joined.movement();
    let Some(seed) = movements.seed(movement) else {
        if movements.own(movement).is_none() {
            return Err(Refusal::OverrideOfNothing(movement.clone()));
        }
        if joined.name().is_some() {
            return Err(Refusal::OverrideNamesOwn(movement.clone()));
        }

        return Ok(Changes::default());
    };

    if let Some(name) = joined.name().filter(|_| stored.is_none() || is_renamed) {
        name.refuse_blank(RecordRef::Movement(movement.clone()))?;
    }

    let before = stored.and_then(MovementOverride::name).unwrap_or(seed.name());
    let after = joined.name().unwrap_or(seed.name());
    if before == after {
        return Ok(Changes::default());
    }

    Ok(Changes::new(vec![Change::SeedRenamed {
        movement: movement.clone(),
        aliases: joined.aliases().renamed(before, after),
    }]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::MovementId;
    use crate::movement::{Aliases, Equipment, Pattern, SeedMovement, Seeds, Step};
    use crate::values::Name;

    fn own(name: &str) -> OwnMovement {
        OwnMovement::new(
            MovementId::new("own-carry").unwrap(),
            Name::new(name),
            Pattern::Carry,
            Equipment::Dumbbell,
            Step::new(1.0).unwrap(),
            Aliases::default(),
        )
    }

    fn override_named(movement: &str, name: Option<&str>) -> MovementOverride {
        MovementOverride::new(
            MovementId::new(movement).unwrap(),
            name.map(Name::new),
            None,
            None,
            Aliases::default(),
        )
    }

    #[test]
    fn a_renamed_movement_is_still_found_by_the_name_it_had() {
        let renamed = Write::Changed {
            stored: own("Carry"),
            joined: own("Farmer walk"),
        };

        assert_eq!(
            name_own_movement(&renamed, true),
            Ok(Changes::new(vec![Change::MovementRenamed {
                movement: MovementId::new("own-carry").unwrap(),
                aliases: Aliases::new(vec![Name::new("Carry")]),
            }]))
        );
        assert_eq!(
            name_own_movement(&Write::Created(own("Carry")), false),
            Ok(Changes::default())
        );
    }

    #[test]
    fn a_movement_takes_no_blank_name_keeps_an_old_one_and_is_never_deleted() {
        let blank_kept = Write::Changed {
            stored: own(" "),
            joined: own(" "),
        };
        assert_eq!(
            name_own_movement(&blank_kept, false),
            Ok(Changes::default())
        );

        let blank_created = name_own_movement(&Write::Created(own(" ")), false).unwrap_err();
        let blank_again = name_own_movement(&blank_kept, true).unwrap_err();
        let ended = name_own_movement(&Write::Ended(own("Carry")), false).unwrap_err();
        assert_eq!(
            [&blank_created, &blank_again, &ended].map(Refusal::code),
            ["invalid", "invalid", "invalid"]
        );
        assert_eq!(
            [blank_created, blank_again, ended].map(|refusal| refusal.to_string()),
            [
                "the new name of movement own-carry shows nothing",
                "the new name of movement own-carry shows nothing",
                "movement own-carry cannot be deleted",
            ]
        );
    }

    #[test]
    fn a_seed_s_new_name_leads_its_aliases_with_the_one_it_replaces() {
        let seeds = Seeds::new(vec![SeedMovement::new(
            MovementId::new("squat").unwrap(),
            Name::new("Squat"),
            Pattern::Squat,
            Equipment::Barbell,
            Step::new(2.5).unwrap(),
            None,
        )]);
        let movements = Movements::new(&seeds, vec![], vec![]);
        let named = override_named("squat", Some("Low bar"));
        let aliased = |name: &str| {
            Ok(Changes::new(vec![Change::SeedRenamed {
                movement: MovementId::new("squat").unwrap(),
                aliases: Aliases::new(vec![Name::new(name)]),
            }]))
        };

        assert_eq!(
            override_movement(None, &named, false, &movements),
            aliased("Squat")
        );
        assert_eq!(
            override_movement(
                Some(&named),
                &override_named("squat", Some("High bar")),
                true,
                &movements
            ),
            aliased("Low bar")
        );
        assert_eq!(
            override_movement(Some(&named), &named, false, &movements),
            Ok(Changes::default())
        );

        let blank = override_named("squat", Some(" "));
        assert_eq!(
            override_movement(None, &blank, false, &movements).unwrap_err().to_string(),
            "the new name of movement squat shows nothing"
        );
    }

    #[test]
    fn an_override_lies_over_a_seed_or_an_own_movement_whose_name_it_leaves() {
        let seeds = Seeds::new(vec![]);
        let movements = Movements::new(&seeds, vec![own("Carry")], vec![]);
        let laid = |movement: &str, name: Option<&str>| {
            override_movement(None, &override_named(movement, name), false, &movements)
        };

        assert_eq!(laid("own-carry", None), Ok(Changes::default()));

        let refusals = [
            laid("own-carry", Some("Farmer walk")).unwrap_err(),
            laid("unheard-of", None).unwrap_err(),
        ];
        assert_eq!(
            refusals.each_ref().map(Refusal::code),
            ["invalid", "invalid"]
        );
        assert_eq!(
            refusals.map(|refusal| refusal.to_string()),
            [
                "movement own-carry is the account's own, which holds its name itself",
                "movement unheard-of is neither a seed nor the account's own, so nothing is laid over it",
            ]
        );
    }
}
