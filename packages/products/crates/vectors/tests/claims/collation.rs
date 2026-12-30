use std::fs;
use std::path::Path;

use product_gym::collation::CollationKey;
use serde_json::Value;

#[test]
fn names_stand_in_the_order_every_client_lists_them_in() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../api-contract/gym/rules/collation.json");
    let cases: Vec<Value> = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();

    for case in &cases {
        let mut names = case["input"]["names"].as_array().unwrap().clone();
        names.sort_by_key(|name| CollationKey::new(name.as_str().unwrap()));

        assert_eq!(
            Value::Array(names),
            case["expect"]["result"]["order"],
            "{}",
            case["name"]
        );
    }
    assert_eq!(cases.len(), 19);
}

#[test]
fn the_catalogue_stands_in_the_order_of_its_letters() {
    let file =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../api-contract/gym/movements.json");
    let listed: Vec<Value> = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();

    let mut names: Vec<&str> =
        listed.iter().map(|movement| movement["name"].as_str().unwrap()).collect();
    names.sort_by_key(|name| CollationKey::new(name));
    assert_eq!(
        names,
        [
            "Ab Wheel Rollout",
            "Back Extension",
            "Back Squat",
            "Barbell Curl",
            "Barbell Row",
            "Barbell Shrug",
            "Bench Press",
            "Bulgarian Split Squat",
            "Cable Crunch",
            "Cable Fly",
            "Chest Supported Row",
            "Chin Up",
            "Close Grip Bench Press",
            "Deadlift",
            "Dip",
            "Dumbbell Bench Press",
            "Dumbbell Curl",
            "Dumbbell Fly",
            "Dumbbell Row",
            "Dumbbell Shoulder Press",
            "Face Pull",
            "Farmers Carry",
            "Front Squat",
            "Goblet Squat",
            "Good Morning",
            "Hack Squat",
            "Hammer Curl",
            "Hanging Leg Raise",
            "Hip Abduction",
            "Hip Thrust",
            "Incline Bench Press",
            "Incline Dumbbell Press",
            "Inverted Row",
            "Kettlebell Swing",
            "Lat Pulldown",
            "Lateral Raise",
            "Leg Extension",
            "Leg Press",
            "Lying Leg Curl",
            "Machine Chest Press",
            "Machine Shoulder Press",
            "Muscle Up",
            "Overhead Carry",
            "Overhead Press",
            "Overhead Triceps Extension",
            "Pallof Press",
            "Plank",
            "Pull Up",
            "Push Press",
            "Push Up",
            "Rear Delt Fly",
            "Romanian Deadlift",
            "Seated Cable Row",
            "Seated Calf Raise",
            "Skull Crusher",
            "Standing Calf Raise",
            "Step Up",
            "Suitcase Carry",
            "Sumo Deadlift",
            "Trap Bar Deadlift",
            "Triceps Pushdown",
            "Walking Lunge",
            "Weighted Sit Up",
            "Wrist Curl",
        ]
    );
}
