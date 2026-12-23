use std::collections::BTreeMap;
use std::env;
use std::process::ExitCode;

use copy::command::CopyCommand;

// The report goes to stdout however the copy ended; a failure is told once more, worded, on stderr.
#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let variables: BTreeMap<String, String> = env::vars().collect();
    let command = match CopyCommand::new(&arguments, &variables) {
        Ok(command) => command,
        Err(error) => {
            eprintln!("journal-copy: {error}");
            return ExitCode::FAILURE;
        }
    };

    let Err(error) = command.run().await else {
        return ExitCode::SUCCESS;
    };
    eprintln!("journal-copy: {error}");
    ExitCode::FAILURE
}
