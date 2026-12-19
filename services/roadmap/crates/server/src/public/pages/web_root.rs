use std::path::{Path, PathBuf};

use crate::errors::ShellError;
use crate::public::pages::shell::{Shell, ShellFile};

// The deployed web, mounted read-only: a page reads its shell as it is asked, since the web deploys on its own.
pub struct WebRoot {
    path: PathBuf,
}

impl WebRoot {
    // Refused unless every shell is there, readable, and holds its markers in order.
    pub async fn new(path: &Path) -> Result<WebRoot, ShellError> {
        let web_root = WebRoot {
            path: path.to_owned(),
        };
        for file in ShellFile::all() {
            web_root.shell(file).await?;
        }

        Ok(web_root)
    }

    pub async fn shell(&self, file: ShellFile) -> Result<Shell, ShellError> {
        let path = self.path.join(file.name());
        let text = tokio::fs::read_to_string(&path).await;
        let text = text.map_err(|error| ShellError::Unread { file, path, error })?;

        Shell::new(file, text)
    }
}
