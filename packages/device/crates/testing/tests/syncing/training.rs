use device_app::turn::Lane;
use device_gym::routines::LastTrained;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

fn names(listed: &[(String, LastTrained)]) -> Vec<(&str, bool)> {
    let listed = listed.iter();
    listed
        .map(|(name, last_trained)| (name.as_str(), matches!(last_trained, LastTrained::At(_))))
        .collect()
}

#[test]
fn a_routine_goes_to_the_front_on_every_phone_once_its_workout_is_finished_on_one() {
    let services = Services::new();
    let first_folder = Folder::new("trained_first");
    let second_folder = Folder::new("trained_second");
    let mut first = WholePhone::signed_in(&first_folder, &services);
    let mut second = WholePhone::signed_in(&second_folder, &services);
    first.comes_to_the_front();
    first.makes_routine("Small day");
    first.makes_routine("Big day");
    second.comes_to_the_front();
    let never = ["Small day", "Big day"].map(|name| (name.to_owned(), LastTrained::Never));
    assert_eq!(second.listed_routines(), never);

    first.starts_workout("Big day");
    second.comes_to_the_front();
    assert_eq!(second.listed_routines(), never);

    first.finishes_workout();
    second.comes_to_the_front();

    assert_eq!(
        names(&second.listed_routines()),
        [("Big day", true), ("Small day", false)]
    );
    assert_eq!(second.listed_routines(), first.listed_routines());
}

// Each phone knows only its own workout until it hears of the other.
#[test]
fn routines_trained_on_both_phones_at_once_end_in_one_order() {
    let services = Services::new();
    let first_folder = Folder::new("both_trained_first");
    let second_folder = Folder::new("both_trained_second");
    let mut first = WholePhone::signed_in(&first_folder, &services);
    let mut second = WholePhone::signed_in(&second_folder, &services);
    first.comes_to_the_front();
    first.makes_routine("Small day");
    first.makes_routine("Middle day");
    first.makes_routine("Big day");
    second.comes_to_the_front();

    for (phone, routine) in [(&mut first, "Middle day"), (&mut second, "Big day")] {
        phone.down = Some(Lane::Gym);
        phone.starts_workout(routine);
        phone.finishes_workout();
    }
    assert_eq!(names(&first.listed_routines()[..1]), [("Middle day", true)]);
    assert_eq!(names(&second.listed_routines()[..1]), [("Big day", true)]);

    for phone in [&mut first, &mut second] {
        phone.down = None;
        phone.comes_to_the_front();
    }
    first.comes_to_the_front();

    assert_eq!(
        names(&second.listed_routines()),
        [
            ("Big day", true),
            ("Middle day", true),
            ("Small day", false)
        ]
    );
    assert_eq!(first.listed_routines(), second.listed_routines());
}
