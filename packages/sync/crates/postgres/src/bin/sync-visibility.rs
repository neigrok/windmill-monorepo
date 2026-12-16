use std::env;
use std::path::Path;
use std::process::ExitCode;

use sync_postgres::errors::{CommandError, ToolError};
use sync_postgres::tools::database::ToolDatabase;
use sync_postgres::tools::rebuild_visibility::{RebuildVisibility, RebuiltVisibility};

const USAGE: &str = "usage: DATABASE_URL=<url> sync-visibility rebuild --composition <directory>";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("sync-visibility: {error}");
            error.exit_code()
        }
    }
}

fn run() -> Result<(), CommandError> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let ["rebuild", "--composition", composition] = arguments.as_slice() else {
        return Err(CommandError::Usage(USAGE));
    };
    let database = ToolDatabase::new()?;

    ToolDatabase::block_on(async {
        let store = database.store(Path::new(composition))?;
        let rebuild = RebuildVisibility::new(&store).await?;
        let mut rebuilt = RebuiltVisibility::new();
        let ran = rebuild.run(&mut rebuilt).await;

        // What the rebuild came to is told even when a fault ends it, before the fault.
        let counted = format!(
            "read {} rows, changed {} flags",
            rebuilt.rows(),
            rebuilt.changed()
        );
        for stale in rebuilt.stale() {
            println!("{stale}");
        }
        print!("{}", rebuilt.unreadable());
        if let Err(error) = ran {
            println!("{counted} before the fault");
            return Err(CommandError::Tool(error));
        }

        println!("{counted}");
        let found = rebuilt.unreadable().found();
        if found > 0 {
            return Err(CommandError::Tool(ToolError::Unreadable { found }));
        }
        Ok(())
    })
}
