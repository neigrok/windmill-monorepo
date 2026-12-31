# years.py <unsent_workouts.rs>: for this run only, one test that leaves years of training in $LEFT and one that times a set over a copy of them
import sys
p=sys.argv[1]; s=open(p).read()
s=s.replace("use device_gym::gym::Gym;\n","use device_gym::gym::Gym;\nuse device_gym::workout::sets::NewSet;\n",1)
s+='''
fn copies(from: &str, to: &str) {
    std::fs::create_dir_all(to).unwrap();
    let copied = std::process::Command::new("cp").arg("-R").arg(format!("{from}/stores")).arg(to).status();
    assert!(copied.unwrap().success());
}

#[test]
#[ignore = "it fills what the other one times"]
fn years_are_left() {
    let left = std::env::var("LEFT").unwrap();
    let services = Services::new();
    for account in ["out", "in"] {
        let folder = Folder::new("years_left");
        let mut phone = match account {
            "out" => WholePhone::new(&folder, &services),
            _ => WholePhone::signed_in(&folder, &services),
        };
        phone.comes_to_the_front();
        phone.makes_routine("Big day");

        for years in [1, 3, 6] {
            while phone.gym().shown().logbook().unwrap().workouts().len() < years * 100 {
                phone.starts_workout("Big day");
                (0..20).for_each(|_| phone.logs_set());
                phone.finishes_workout();
            }

            phone.starts_workout("Big day");
            copies(folder.path().to_str().unwrap(), &format!("{left}/{account}-{years}"));
            phone.finishes_workout();
            println!("LEFT {account} {years}");
        }
    }
}

#[test]
#[ignore = "it measures"]
fn a_set_after_years_is_timed() {
    let left = std::env::var("LEFT").unwrap();
    let services = Services::new();
    for account in ["out", "in"] {
        for years in [1, 3, 6] {
            let folder = Folder::new("years_timed");
            copies(&format!("{left}/{account}-{years}"), folder.path().to_str().unwrap());
            let mut phone = WholePhone::new(&folder, &services);
            phone.down = Some(Lane::Gym);
            phone.comes_to_the_front();

            let mut written = vec![];
            let mut drawn = vec![];
            let mut told = vec![];
            for _ in 0..40 {
                let gym = phone.gym();
                let open = gym.shown().workout().unwrap().unwrap();
                let id = open.id().clone();
                let set = NewSet::new(open.movements()[0].next_set());

                let started = Instant::now();
                let answer = phone.device.log_set(&gym, id.clone(), Ok(set));
                written.push(started.elapsed().as_micros());

                let started = Instant::now();
                phone.gym();
                drawn.push(started.elapsed().as_micros());

                let started = Instant::now();
                let _ = phone.device.receipt(&id);
                told.push(started.elapsed().as_micros());
                phone.follow(answer.turn().clone());
            }
            for took in [&mut written, &mut drawn, &mut told] {
                took.sort();
            }
            println!("TOOK {account} {years} {} {} {}", written[20], drawn[20], told[20]);
        }
    }
}
'''
open(p,'w').write(s)
