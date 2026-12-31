use std::io::{self, Lines, StdinLock};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, process};

use device_account::account_call::{AccountCall, OpenedSession, hear_report};
use device_account::apple_walk::{AppleEnd, AppleStep, AppleWalk, AppleWish};
use device_account::closing::Closing;
use device_account::google_door::{GoogleDoor, GoogleEnd, GoogleStep, GoogleWish, SheetAnswer};
use device_account::plan::Plan;
use device_account::sign_in_methods::{Provider, SignInMethods, hear_removal};
use device_coach::answer_report::AnswerReport;
use device_kit::day::EpochMillis;
use device_kit::service_call::{CallMethod, Secret, ServiceAnswer, ServiceCall};
use device_roadmap::roadmap_report::RoadmapReport;
use product_roadmap::ids::TreeId;
use sync_core::id::AccountId;
use sync_replica_sqlite::entropy::SystemEntropy;

// The account's doors as the phone's library walks them, for a program that carries what it asks to a real server. It writes a line for each call, for Google's sheet, for Apple's page and for the question whose account it is; reads the answer of each, a call's as its status and its body on two lines; and writes how it ended last.
fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let mut heard = io::stdin().lines();

    let end = match arguments.as_slice() {
        ["google-sign-in"] => walk_google(GoogleWish::SignIn, &mut heard),
        ["google-add"] => walk_google(GoogleWish::Add, &mut heard),
        ["apple-sign-in"] => walk_apple(AppleWish::PickUp, None, &mut heard),
        ["apple-add", account] => {
            let seat = AccountId::new(account).unwrap();
            walk_apple(AppleWish::Add, Some(&seat), &mut heard)
        }
        ["methods"] => {
            let (status, body) = carry(&AccountCall::ReadMethods.request(), &mut heard);
            let methods = SignInMethods::heard(ServiceAnswer::new(Some((status, &body)))).unwrap();
            format!(
                "{} {:?} {:?}",
                methods.email(),
                methods.google(),
                methods.apple()
            )
        }
        ["subscription"] => {
            let (status, body) = carry(&AccountCall::ReadSubscription.request(), &mut heard);
            let plan = Plan::heard(ServiceAnswer::new(Some((status, &body))));
            let read = plan.map(|plan| (plan.standing(EpochMillis::new(0)), plan.charge()));
            format!("{read:?}")
        }
        ["google-remove"] => remove(Provider::Google, &mut heard),
        ["apple-remove"] => remove(Provider::Apple, &mut heard),
        ["close", account] => close(Closing::new(AccountId::new(account).unwrap()), &mut heard),
        ["close-found", account] => {
            close(Closing::found(AccountId::new(account).unwrap()), &mut heard)
        }
        ["report"] => {
            let long = "é".repeat(20_000);
            let report = AnswerReport::new("It adds up wrong.", "Big question", true, &long);
            let call = AccountCall::ReportAnswer(Secret::new(&report.text()));
            let (status, body) = carry(&call.request(), &mut heard);
            format!(
                "{:?}",
                hear_report(ServiceAnswer::new(Some((status, &body))))
            )
        }
        ["report-roadmap"] => {
            let tree = TreeId::new("t_0000000000000001").unwrap();
            let longest = "খ".repeat(RoadmapReport::MOST_LETTERS as usize);
            let report = RoadmapReport::new(tree, &longest).unwrap();
            let (status, body) = carry(&report.request(), &mut heard);
            format!(
                "{:?}",
                hear_report(ServiceAnswer::new(Some((status, &body))))
            )
        }
        _ => {
            eprintln!(
                "account_doors google-sign-in | google-add | google-remove | apple-sign-in | apple-add <account> | apple-remove | methods | subscription | report | report-roadmap | close <account> | close-found <account>"
            );
            process::exit(64);
        }
    };
    println!("over {end}");
}

fn walk_google(wish: GoogleWish, heard: &mut Lines<StdinLock<'static>>) -> String {
    let mut door = GoogleDoor::new(wish);

    loop {
        let call = match door.step().clone() {
            GoogleStep::AsksNonce => AccountCall::MintGoogleNonce,
            GoogleStep::SendsStatement(statement) => AccountCall::SendGoogleStatement(statement),
            GoogleStep::ShowsSheet { nonce } => {
                println!("sheet {nonce}");
                let statement = heard.next().unwrap().unwrap();
                door.hear_sheet(SheetAnswer::Statement(Secret::new(&statement)));
                continue;
            }
            GoogleStep::Over(GoogleEnd::SignedIn(session)) => return signed_in(&session),
            GoogleStep::Over(end) => return format!("{end:?}"),
        };

        let (status, body) = carry(&call.request(), heard);
        door.hear_call(ServiceAnswer::new(Some((status, &body))));
    }
}

// The process that went to Apple's page is dead when the link comes, as it often is on a small phone: another goes on from the attempt that was written.
fn walk_apple(
    wish: AppleWish,
    seat: Option<&AccountId>,
    heard: &mut Lines<StdinLock<'static>>,
) -> String {
    let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let now = since_epoch.as_millis() as u64;
    let mut walk = AppleWalk::new(wish, seat.cloned(), &SystemEntropy, now).unwrap();
    let mut written = walk.attempt();

    loop {
        match walk.step().clone() {
            AppleStep::KeepsAttempt => {
                written = walk.attempt();
                walk.hear_kept(true);
            }
            AppleStep::OpensBrowser { path } => {
                println!("page {path}");
                let link = heard.next().unwrap().unwrap();
                walk = AppleWalk::resumed(&written, seat, Some(&link), now).unwrap();
            }
            AppleStep::Calls(call) => {
                let (status, body) = carry(&call.request(), heard);
                walk.hear_call(ServiceAnswer::new(Some((status, &body))));
            }
            AppleStep::AsksWhose { refusal } => {
                println!("whose {refusal:?}");
                let answer = heard.next().unwrap().unwrap();
                match answer.split_once(' ') {
                    Some((email, code)) => walk.prove_account(email, code),
                    None => walk.create_account(),
                }
            }
            AppleStep::Over(AppleEnd::SignedIn(session)) => return signed_in(&session),
            AppleStep::Over(end) => return format!("{end:?}"),
            step @ (AppleStep::AwaitsLink { .. } | AppleStep::Rests(_)) => {
                return format!("{step:?}");
            }
        }
    }
}

fn remove(provider: Provider, heard: &mut Lines<StdinLock<'static>>) -> String {
    let (status, body) = carry(&AccountCall::RemoveMethod(provider).request(), heard);
    let removal = hear_removal(ServiceAnswer::new(Some((status, &body))));
    format!("{removal:?}")
}

fn close(mut closing: Closing, heard: &mut Lines<StdinLock<'static>>) -> String {
    while let Some(call) = closing.call() {
        let (status, body) = carry(&call.request(), heard);
        closing.hear(ServiceAnswer::new(Some((status, &body))));
    }

    format!("{:?}", closing.step())
}

fn signed_in(session: &OpenedSession) -> String {
    let account = session.person.account().as_str();
    let credential = session.credential.as_str();
    format!("signed in {account} {credential}")
}

fn carry(call: &ServiceCall, heard: &mut Lines<StdinLock<'static>>) -> (u16, Vec<u8>) {
    let method = match call.method() {
        CallMethod::Get => "GET",
        CallMethod::Post => "POST",
        CallMethod::Put => "PUT",
        CallMethod::Delete => "DELETE",
    };
    println!(
        "call {method} {} {}",
        call.path(),
        call.body().unwrap_or_default()
    );

    let status = heard.next().unwrap().unwrap().parse().unwrap();
    let body = heard.next().unwrap().unwrap();
    (status, body.into_bytes())
}
