use crate::errors::CorpusError;
use crate::names::CorpusPath;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    All,
    Server,
    Client,
}

impl Role {
    pub fn new(cell: &str) -> Option<Self> {
        match cell {
            "all" => Some(Self::All),
            "server" => Some(Self::Server),
            "client" => Some(Self::Client),
            _ => None,
        }
    }

    pub fn server_side() -> [Self; 2] {
        [Self::All, Self::Server]
    }
}

pub struct RoleTable {
    entries: Vec<(Role, String)>,
}

impl RoleTable {
    pub fn new(readme: &str) -> Result<Self, CorpusError> {
        let mut lines = readme
            .lines()
            .enumerate()
            .skip_while(|(_, line)| line.trim_end() != "| Role | Files |");
        let Some(_header) = lines.next() else {
            return Err(CorpusError::MalformedFile {
                path: CorpusPath::new("README.md"),
                reason: "holds no | Role | Files | table",
            });
        };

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
            let ["", role_cell, files, ""] = cells.as_slice() else {
                return Err(malformed());
            };

            let Some(role) = Role::new(role_cell) else {
                return Err(malformed());
            };

            for file in files.split(',') {
                let unquoted =
                    file.trim().strip_prefix('`').and_then(|file| file.strip_suffix('`'));
                let named = unquoted.ok_or_else(malformed)?;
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
| all | `shared.json`, `common/` |
| server | `served/one.json`, `devices/special.json` |
| client | `served/two.json`, `devices/` |

Text after the table.
";
        let table = RoleTable::new(readme).unwrap();

        let roles = [
            "shared.json",
            "common/one.json",
            "served/one.json",
            "served/two.json",
            "served/three.json",
            "devices/special.json",
            "commonplace.json",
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
        let unknown_role = "| Role | Files |\n|---|---|\n| both | `common/` |\n";
        let bare_file = "| Role | Files |\n|---|---|\n| all | `common/`, loose/ |\n";
        let no_table = "| Kind | Files |\n|---|---|\n| all | `common/` |\n";

        let refused =
            [unknown_role, bare_file, no_table].map(|readme| RoleTable::new(readme).err());

        assert_eq!(
            refused,
            [
                Some(CorpusError::MalformedRoleRow {
                    line: 3,
                    row: "| both | `common/` |".into(),
                }),
                Some(CorpusError::MalformedRoleRow {
                    line: 3,
                    row: "| all | `common/`, loose/ |".into(),
                }),
                Some(CorpusError::MalformedFile {
                    path: CorpusPath::new("README.md"),
                    reason: "holds no | Role | Files | table",
                }),
            ]
        );
    }
}
