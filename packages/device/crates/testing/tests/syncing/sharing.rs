use std::thread;
use std::time::Duration;

use device_app::device::Device;
use device_app::turn::{End, Lane};
use device_gym::workout_link::WorkoutLink;
use device_kit::service_call::ServiceAnswer;
use gym_rest::workout_share::WorkoutShareOut;
use product_gym::addresses::AppOrigin as GymOrigin;
use product_gym::ids::WorkoutId;
use product_gym::share::{ShareToken, WorkoutShare};
use product_gym::time::EpochMillis;
use product_roadmap::addresses::AppOrigin;
use product_roadmap::records::Visibility;

use crate::pages::Folder;
use crate::whole_phone::{Services, WholePhone};

// A person who shares their one roadmap, with a phone of theirs.
struct Sharer<'s> {
    phone: WholePhone<'s>,
}

impl<'s> Sharer<'s> {
    fn signed_in(folder: &Folder, services: &'s Services) -> Sharer<'s> {
        Sharer {
            phone: WholePhone::signed_in(folder, services),
        }
    }

    fn set(&mut self, visibility: Visibility) {
        let set = self.phone.device.set_visibility(&self.phone.first_roadmap(), visibility);
        assert_eq!(set.end(), &End::Done(()));
        self.phone.follow(set.turn().clone());
        // The phones read the machine's clock, which may stand still between two writes.
        thread::sleep(Duration::from_millis(5));
    }

    // Whether it has a link, and whether the account was heard to hold it so.
    fn sharing(&self) -> (bool, bool) {
        let open = self.phone.first_roadmap();
        let link = open.shown().link(None, &AppOrigin::new(Device::APP_ORIGIN));

        (link.is_some(), open.shown().sharing().unwrap().is_heard())
    }
}

#[test]
fn a_link_opens_once_the_account_holds_it_and_so_says_every_phone() {
    let services = Services::new();
    let first_folder = Folder::new("shared_first");
    let second_folder = Folder::new("shared_second");
    let mut first = Sharer::signed_in(&first_folder, &services);
    let mut second = Sharer::signed_in(&second_folder, &services);
    first.phone.comes_to_the_front();
    first.phone.plants_roadmap("# Original roadmap\n\n- Big task\n");
    second.phone.comes_to_the_front();
    assert_eq!(second.sharing(), (false, true));

    first.phone.down = Some(Lane::Roadmap);
    first.set(Visibility::Public);
    second.phone.comes_to_the_front();
    assert_eq!(first.sharing(), (true, false));
    assert_eq!(second.sharing(), (false, true));

    first.phone.down = None;
    first.phone.comes_to_the_front();
    second.phone.comes_to_the_front();
    assert_eq!(first.sharing(), (true, true));
    assert_eq!(second.sharing(), (true, true));
}

// Of two answers the one given last stays, whichever phone comes back first.
#[test]
fn a_roadmap_shared_on_one_phone_and_closed_on_the_other_at_once_ends_as_the_later_left_it() {
    let services = Services::new();
    let first_folder = Folder::new("both_shared_first");
    let second_folder = Folder::new("both_shared_second");
    let mut first = Sharer::signed_in(&first_folder, &services);
    let mut second = Sharer::signed_in(&second_folder, &services);
    first.phone.comes_to_the_front();
    first.phone.plants_roadmap("# Original roadmap\n\n- Big task\n");
    first.set(Visibility::Public);
    second.phone.comes_to_the_front();
    assert_eq!(second.sharing(), (true, true));

    first.phone.down = Some(Lane::Roadmap);
    second.phone.down = Some(Lane::Roadmap);
    second.set(Visibility::Private);
    second.set(Visibility::Public);
    first.set(Visibility::Private);
    assert_eq!(first.sharing(), (false, false));

    first.phone.down = None;
    first.phone.comes_to_the_front();
    second.phone.down = None;
    second.phone.comes_to_the_front();
    first.phone.comes_to_the_front();

    assert_eq!(first.sharing(), (false, true));
    assert_eq!(second.sharing(), (false, true));
}

#[test]
fn a_phone_reads_a_workouts_link_as_the_gyms_service_says_it() {
    let workout = WorkoutId::new("workout-1").unwrap();
    let share = WorkoutShare::minted(workout, ShareToken::new("link-1"), EpochMillis::new(1000));
    let said = WorkoutShareOut::new(&share, &GymOrigin::new(Device::APP_ORIGIN));

    let body = serde_json::to_vec(&said).unwrap();
    let link = WorkoutLink::heard(ServiceAnswer::new(Some((200, &body)))).unwrap();

    assert_eq!(link.url(), "https://windmill.works/#/gym/shared/link-1");
    assert_eq!(link.ends_at(), share.expires_at());
}
