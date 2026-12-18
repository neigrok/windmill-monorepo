use std::env;
use std::path::Path;
use std::process::ExitCode;

use sync_postgres::errors::{CommandError, ToolError};
use sync_postgres::tools::audit_digests::DigestAudit;
use sync_postgres::tools::database::ToolDatabase;
use sync_server::ports::store::Store;

const USAGE: &str = "usage: DATABASE_URL=<url> sync-digest audit --composition <directory>";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("sync-digest: {error}");
            error.exit_code()
        }
    }
}

fn run() -> Result<(), CommandError> {
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let ["audit", "--composition", composition] = arguments.as_slice() else {
        return Err(CommandError::Usage(USAGE));
    };
    let database = ToolDatabase::new()?;

    ToolDatabase::block_on(async {
        let store = database.store(Path::new(composition))?;
        let read = store.read().await.map_err(ToolError::Store)?;
        let mut audit = DigestAudit::new(read);
        let walked = loop {
            match audit.next().await {
                Ok(true) => {}
                Ok(false) => break Ok(()),
                Err(fault) => break Err(fault),
            }
        };

        // What the walk found is told even when a fault ends it, before the fault.
        let found = audit.findings().found();
        let audited = format!("audited {} scopes, {} rows", audit.scopes(), audit.rows());
        print!("{}", audit.findings());
        if let Err(fault) = walked {
            println!("{audited} before the fault: {found} findings");
            return Err(CommandError::Tool(ToolError::Store(fault)));
        }

        println!("{audited}: {found} findings");
        if found > 0 {
            return Err(CommandError::Tool(ToolError::Differs { found }));
        }
        Ok(())
    })
}
