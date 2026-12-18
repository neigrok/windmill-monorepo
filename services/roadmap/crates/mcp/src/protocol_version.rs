// The protocol versions the endpoint speaks (§7.1); a session keeps the one its `initialize` agreed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtocolVersion {
    V2025_06_18,
    V2025_03_26,
    V2024_11_05,
}

impl ProtocolVersion {
    // Newest first.
    pub fn all() -> [ProtocolVersion; 3] {
        [
            ProtocolVersion::V2025_06_18,
            ProtocolVersion::V2025_03_26,
            ProtocolVersion::V2024_11_05,
        ]
    }

    pub fn named(name: &str) -> Option<ProtocolVersion> {
        ProtocolVersion::all().into_iter().find(|version| version.name() == name)
    }

    // The client's version where it is one of ours, else our newest.
    pub fn agreed(asked: Option<&str>) -> ProtocolVersion {
        asked.and_then(ProtocolVersion::named).unwrap_or(ProtocolVersion::V2025_06_18)
    }

    pub fn name(self) -> &'static str {
        match self {
            ProtocolVersion::V2025_06_18 => "2025-06-18",
            ProtocolVersion::V2025_03_26 => "2025-03-26",
            ProtocolVersion::V2024_11_05 => "2024-11-05",
        }
    }

    // 2025-03-26 alone has a client send JSON-RPC batches; 2025-06-18 took them out again.
    pub fn receives_batches(self) -> bool {
        match self {
            ProtocolVersion::V2025_03_26 => true,
            ProtocolVersion::V2025_06_18 | ProtocolVersion::V2024_11_05 => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_is_answered_in_its_own_version_where_the_server_speaks_it_else_in_the_newest() {
        let spoken: Vec<&str> = ProtocolVersion::all().map(ProtocolVersion::name).to_vec();
        let agreed = [
            ProtocolVersion::agreed(Some("2025-03-26")),
            ProtocolVersion::agreed(Some("2023-01-01")),
            ProtocolVersion::agreed(None),
        ];

        assert_eq!(spoken, ["2025-06-18", "2025-03-26", "2024-11-05"]);
        assert_eq!(
            agreed,
            [
                ProtocolVersion::V2025_03_26,
                ProtocolVersion::V2025_06_18,
                ProtocolVersion::V2025_06_18
            ]
        );
    }
}
