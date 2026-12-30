use std::io::{self, Lines, StdinLock};
use std::{env, process};

use device_account::account_call::{AccountAnswer, AccountCall, CallMethod, Secret, hear_report};
use device_account::google_door::{GoogleDoor, GoogleEnd, GoogleStep, GoogleWish, SheetAnswer};
use device_account::sign_in_methods::{Provider, SignInMethods, hear_removal};
use device_coach::answer_report::AnswerReport;

// The account's doors as the phone's library walks them, for a program that carries what it asks to a real server: account_doors sign-in | add | methods | remove | report. It writes a line for each call and for Google's sheet, reads the answer of each, a call's as its status and its body on two lines, and writes how it ended last.
fn main() {
    let wish = env::args().nth(1).unwrap_or_default();
    let mut heard = io::stdin().lines();

    let end = match wish.as_str() {
        "sign-in" => walk(GoogleWish::SignIn, &mut heard),
        "add" => walk(GoogleWish::Add, &mut heard),
        "methods" => {
            let (status, body) = carry(&AccountCall::ReadMethods, &mut heard);
            let methods = SignInMethods::heard(AccountAnswer::new(Some((status, &body)))).unwrap();
            format!(
                "{} {:?} {:?}",
                methods.email(),
                methods.google(),
                methods.apple()
            )
        }
        "remove" => {
            let call = AccountCall::RemoveMethod(Provider::Google);
            let (status, body) = carry(&call, &mut heard);
            format!(
                "{:?}",
                hear_removal(AccountAnswer::new(Some((status, &body))))
            )
        }
        "report" => {
            let long = "é".repeat(20_000);
            let report = AnswerReport::new("It adds up wrong.", "Big question", true, &long);
            let call = AccountCall::ReportAnswer(Secret::new(&report.text()));
            let (status, body) = carry(&call, &mut heard);
            format!(
                "{:?}",
                hear_report(AccountAnswer::new(Some((status, &body))))
            )
        }
        _ => {
            eprintln!("account_doors sign-in | add | methods | remove | report");
            process::exit(64);
        }
    };
    println!("over {end}");
}

fn walk(wish: GoogleWish, heard: &mut Lines<StdinLock<'static>>) -> String {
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
            GoogleStep::Over(GoogleEnd::SignedIn(session)) => {
                return format!(
                    "signed in {} {}",
                    session.account.as_str(),
                    session.credential.as_str()
                );
            }
            GoogleStep::Over(end) => return format!("{end:?}"),
        };

        let (status, body) = carry(&call, heard);
        door.hear_call(AccountAnswer::new(Some((status, &body))));
    }
}

fn carry(call: &AccountCall, heard: &mut Lines<StdinLock<'static>>) -> (u16, Vec<u8>) {
    let method = match call.method() {
        CallMethod::Get => "GET",
        CallMethod::Post => "POST",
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
