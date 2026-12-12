use crate::corpus::CorpusError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    All,
    Server,
    Client,
}

pub struct RoleTable {
    entries: Vec<(Role, String)>,
}

impl RoleTable {
    pub fn parse(readme: &str) -> Result<Self, CorpusError> {
        let mut lines = readme.lines().enumerate();
        if !lines.any(|(_, line)| line.trim_end() == "| Role | Files |") {
            return Err(CorpusError::MalformedFile {
                path: "README.md".into(),
                reason: "holds no | Role | Files | table",
            });
        }

        let mut entries = Vec::new();
        let rows = lines.take_while(|(_, line)| line.starts_with('|'));
        for (index, line) in rows {
            let separator =
                line.chars().all(|character| matches!(character, '|' | '-' | ':' | ' '));
            if separator {
                continue;
            }

            let malformed = || CorpusError::MalformedRoleRow {
                line: index + 1,
                row: line.into(),
            };
            let cells: Vec<&str> = line.split('|').map(str::trim).collect();
            let ["", role, files, ""] = cells.as_slice() else {
                return Err(malformed());
            };
            let role = match *role {
                "all" => Role::All,
                "server" => Role::Server,
                "client" => Role::Client,
                _ => return Err(malformed()),
            };

            for file in files.split(',') {
                let named = file.trim().strip_prefix('`').and_then(|file| file.strip_suffix('`'));
                let named = named.ok_or_else(malformed)?;
                entries.push((role, named.into()));
            }
        }

        Ok(Self { entries })
    }

    pub fn roles(&self, path: &str) -> Vec<Role> {
        self.entries
            .iter()
            .filter(|(_, named)| named == path || (named.ends_with('/') && path.starts_with(named)))
            .map(|(role, _)| *role)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_takes_the_roles_of_the_rows_naming_it_or_its_directory() {
        let readme = "\
# Corpus

| Role | Files |
|---|---|
| all | `constants.json`, `stamp/` |
| server | `pull/serve.json`, `undo/redo.json` |
| client | `pull/pages.json`, `undo/` |

Text after the table.
";
        let table = RoleTable::parse(readme).unwrap();

        let roles = [
            "constants.json",
            "stamp/order.json",
            "pull/serve.json",
            "pull/pages.json",
            "pull/hello.json",
            "undo/redo.json",
            "stampede.json",
        ]
        .map(|path| table.roles(path));

        assert_eq!(
            roles,
            [
                vec![Role::All],
                vec![Role::All],
                vec![Role::Server],
                vec![Role::Client],
                vec![],
                vec![Role::Server, Role::Client],
                vec![],
            ]
        );
    }

    #[test]
    fn a_row_names_one_known_role_and_files_in_backticks() {
        let unknown_role = "| Role | Files |\n|---|---|\n| both | `stamp/` |\n";
        let bare_file = "| Role | Files |\n|---|---|\n| all | `stamp/`, hlc/ |\n";
        let no_table = "| Kind | Files |\n|---|---|\n| all | `stamp/` |\n";

        let parsed =
            [unknown_role, bare_file, no_table].map(|readme| RoleTable::parse(readme).err());

        assert_eq!(
            parsed,
            [
                Some(CorpusError::MalformedRoleRow {
                    line: 3,
                    row: "| both | `stamp/` |".into(),
                }),
                Some(CorpusError::MalformedRoleRow {
                    line: 3,
                    row: "| all | `stamp/`, hlc/ |".into(),
                }),
                Some(CorpusError::MalformedFile {
                    path: "README.md".into(),
                    reason: "holds no | Role | Files | table",
                }),
            ]
        );
    }
}
