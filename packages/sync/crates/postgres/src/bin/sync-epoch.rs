use std::env;
use std::process::ExitCode;

use sync_postgres::errors::CommandError;
use sync_postgres::tools::database::ToolDatabase;
use sync_postgres::tools::rotate_epoch::RotateEpoch;
use sync_server::ports::store::Epoch;

const USAGE: &str = "usage: DATABASE_URL=<url> sync-epoch rotate --expect <epoch>";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("sync-epoch: {error}");
            error.exit_code()
        }
    }
}

fn run() -> Result<(), CommandError> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let ["rotate", "--expect", expected] = arguments.as_slice() else {
        return Err(CommandError::Usage(USAGE));
    };
    let expected = Epoch::new(expected).map_err(CommandError::Epoch)?;
    let database = ToolDatabase::new()?;

    ToolDatabase::block_on(async {
        let epoch = RotateEpoch::new(&database.pool()).run(&expected).await?;
        println!("rotated the epoch to {}", epoch.as_str());
        Ok(())
    })
}
