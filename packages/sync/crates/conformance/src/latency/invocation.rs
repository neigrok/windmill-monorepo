use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::errors::LatencyError;
use crate::latency::rounds::Role;
use crate::latency::worker::Build;

// What `latencies` is asked to do: serve one scenario as a worker, hold the budgets, or compare with the builds named.
#[derive(Debug, PartialEq)]
pub enum Invocation {
    Worker(String),
    Reference,
    Compare(BTreeMap<Role, Build>),
}

impl Invocation {
    // `--worker <scenario>`, `--reference`, or each rival as `--<role> <commit> <latencies>`, in any order, none twice.
    pub fn new(arguments: &[&str]) -> Result<Self, LatencyError> {
        match arguments {
            ["--worker", scenario] => Ok(Self::Worker(scenario.to_string())),
            ["--reference"] => Ok(Self::Reference),
            named => {
                let mut rivals = BTreeMap::new();
                for rival in named.chunks(3) {
                    let [flag, commit, binary] = *rival else {
                        return Err(LatencyError::Usage(arguments.join(" ")));
                    };
                    let named_role = Role::all()
                        .into_iter()
                        .find(|role| flag.strip_prefix("--") == Some(role.name()));
                    let Some(role) = named_role else {
                        return Err(LatencyError::Usage(arguments.join(" ")));
                    };

                    let build = Build::new(commit.to_string(), PathBuf::from(binary));
                    if rivals.insert(role, build).is_some() {
                        return Err(LatencyError::Usage(arguments.join(" ")));
                    }
                }

                Ok(Self::Compare(rivals))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use super::Invocation;
    use crate::latency::rounds::Role;
    use crate::latency::worker::Build;

    #[test]
    fn latencies_serves_holds_the_budgets_or_compares_with_rivals_named_in_either_order() {
        let asked = [
            Invocation::new(&["--worker", "decision-stages"]),
            Invocation::new(&["--reference"]),
            Invocation::new(&[]),
            Invocation::new(&["--base", "1111111", "/builds/base"]),
            Invocation::new(&[
                "--base",
                "1111111",
                "/builds/base",
                "--anchor",
                "2222222",
                "/builds/anchor",
            ]),
            Invocation::new(&[
                "--anchor",
                "2222222",
                "/builds/anchor",
                "--base",
                "1111111",
                "/builds/base",
            ]),
        ]
        .map(|invocation| invocation.map_err(|error| error.to_string()));

        let base = || Build::new("1111111".to_string(), PathBuf::from("/builds/base"));
        let anchor = || Build::new("2222222".to_string(), PathBuf::from("/builds/anchor"));
        assert_eq!(
            asked,
            [
                Ok(Invocation::Worker("decision-stages".to_string())),
                Ok(Invocation::Reference),
                Ok(Invocation::Compare(BTreeMap::new())),
                Ok(Invocation::Compare(BTreeMap::from([(Role::Base, base())]))),
                Ok(Invocation::Compare(BTreeMap::from([
                    (Role::Base, base()),
                    (Role::Anchor, anchor()),
                ]))),
                Ok(Invocation::Compare(BTreeMap::from([
                    (Role::Base, base()),
                    (Role::Anchor, anchor()),
                ]))),
            ]
        );
    }

    #[test]
    fn a_rival_cut_short_named_twice_or_beside_another_mode_is_told_the_usage() {
        let refused = [
            Invocation::new(&["--base", "1111111"]),
            Invocation::new(&[
                "--base",
                "1111111",
                "/builds/base",
                "--base",
                "3333333",
                "/builds/other",
            ]),
            Invocation::new(&["--reference", "--anchor", "2222222", "/builds/anchor"]),
        ]
        .map(|invocation| invocation.map_err(|error| error.to_string()));

        assert_eq!(
            refused,
            [
                Err("latencies takes `--reference`; `--base <commit> <latencies>` and `--anchor <commit> <latencies>`, either or both or neither; or `--worker <scenario>`; not `--base 1111111`".to_string()),
                Err("latencies takes `--reference`; `--base <commit> <latencies>` and `--anchor <commit> <latencies>`, either or both or neither; or `--worker <scenario>`; not `--base 1111111 /builds/base --base 3333333 /builds/other`".to_string()),
                Err("latencies takes `--reference`; `--base <commit> <latencies>` and `--anchor <commit> <latencies>`, either or both or neither; or `--worker <scenario>`; not `--reference --anchor 2222222 /builds/anchor`".to_string()),
            ]
        );
    }
}
