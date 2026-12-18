use std::collections::BTreeMap;
use std::env;
use std::process::ExitCode;

use copy::command::CopyCommand;

// A failure is printed once, worded, to stderr, and the process exits 1; the report is written either way.
#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let variables: BTreeMap<String, String> = env::vars().collect();
    let command = match CopyCommand::new(&arguments, &variables) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("roadmap-copy: {error}");
            return ExitCode::FAILURE;
        }
    };

    let Err(error) = command.run().await else {
        return ExitCode::SUCCESS;
    };
    eprintln!("roadmap-copy: {error}");
    ExitCode::FAILURE
}
