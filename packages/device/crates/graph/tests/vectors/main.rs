#![cfg(test)]

mod arithmetic;
mod captions;
mod fixture;
mod framing;
mod seating;

use std::fs;

use crate::fixture::Fixture;

#[test]
fn every_file_of_the_layout_s_vectors_is_run() {
    let mut files: Vec<String> = fs::read_dir(Fixture::directory())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|file| file != "README.md")
        .collect();
    files.sort();

    let mut run: Vec<String> =
        Fixture::NAMES.iter().chain(&["arithmetic"]).map(|name| format!("{name}.json")).collect();
    run.sort();

    assert_eq!(files, run);
}
