use std::error::Error;
use std::fmt;

use product_gym::errors::RecordRef;
use serde::Deserialize;
use serde_json::{Value, json};
use service_mcp::tools::DeclaredTool;

// Every tool the endpoint serves. What each is said to do, takes and needs is the contract's to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tool {
    ListRoutines,
    ListExercises,
    ListSessions,
    GetSession,
    GetSessions,
    LastTime,
    GetLastTimes,
    GetStats,
    ListNotes,
    ListBodyweight,
    CreateRoutine,
    CreateExercise,
    SaveNote,
    EditNote,
    ShareSession,
    ProposeRoutineChange,
    ProposeRoutineRemoval,
    RevokeShare,
    DeleteNote,
    StartSession,
    LogSet,
    LogSets,
    ImportSession,
    FinishSession,
    UpdateExercise,
    DiscardSession,
}

impl Tool {
    pub const PREFIX: &str = "gym_";

    // In the order tools/list lists them.
    pub fn all() -> [Tool; 26] {
        [
            Tool::ListRoutines,
            Tool::ListExercises,
            Tool::ListSessions,
            Tool::GetSession,
            Tool::GetSessions,
            Tool::LastTime,
            Tool::GetLastTimes,
            Tool::GetStats,
            Tool::ListNotes,
            Tool::ListBodyweight,
            Tool::CreateRoutine,
            Tool::CreateExercise,
            Tool::SaveNote,
            Tool::EditNote,
            Tool::ShareSession,
            Tool::ProposeRoutineChange,
            Tool::ProposeRoutineRemoval,
            Tool::RevokeShare,
            Tool::DeleteNote,
            Tool::StartSession,
            Tool::LogSet,
            Tool::LogSets,
            Tool::ImportSession,
            Tool::FinishSession,
            Tool::UpdateExercise,
            Tool::DiscardSession,
        ]
    }

    pub fn name(self) -> &'static str {
        match self {
            Tool::ListRoutines => "list_routines",
            Tool::ListExercises => "list_exercises",
            Tool::ListSessions => "list_sessions",
            Tool::GetSession => "get_session",
            Tool::GetSessions => "get_sessions",
            Tool::LastTime => "last_time",
            Tool::GetLastTimes => "get_last_times",
            Tool::GetStats => "get_stats",
            Tool::ListNotes => "list_notes",
            Tool::ListBodyweight => "list_bodyweight",
            Tool::CreateRoutine => "create_routine",
            Tool::CreateExercise => "create_exercise",
            Tool::SaveNote => "save_note",
            Tool::EditNote => "edit_note",
            Tool::ShareSession => "share_session",
            Tool::ProposeRoutineChange => "propose_routine_change",
            Tool::ProposeRoutineRemoval => "propose_routine_removal",
            Tool::RevokeShare => "revoke_share",
            Tool::DeleteNote => "delete_note",
            Tool::StartSession => "start_session",
            Tool::LogSet => "log_set",
            Tool::LogSets => "log_sets",
            Tool::ImportSession => "import_session",
            Tool::FinishSession => "finish_session",
            Tool::UpdateExercise => "update_exercise",
            Tool::DiscardSession => "discard_session",
        }
    }

    pub fn public_name(self) -> String {
        format!("{}{}", Tool::PREFIX, self.name())
    }

    // Whether the tool makes a record of this kind under an id its caller chose.
    pub fn mints(self, record: &RecordRef) -> bool {
        match record {
            RecordRef::Workout(_) => matches!(self, Tool::StartSession | Tool::ImportSession),
            RecordRef::Routine(_) => self == Tool::CreateRoutine,
            RecordRef::Movement(_) => self == Tool::CreateExercise,
            RecordRef::Set(_)
            | RecordRef::Note(_)
            | RecordRef::RoutineProposal(_)
            | RecordRef::WorkoutProposal(_)
            | RecordRef::LogShare(_) => false,
        }
    }

    // "Gym · Get session": the product's word first, so a client's search groups one product's tools.
    pub fn title(self) -> String {
        let words = self.name().replace('_', " ");
        let mut characters = words.chars();
        let capitalised: String = match characters.next() {
            Some(first) => first.to_uppercase().chain(characters).collect(),
            None => String::new(),
        };
        format!("Gym \u{b7} {capitalised}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grant {
    Read,
    Write,
    Delete,
}

impl Grant {
    pub fn all() -> [Grant; 3] {
        [Grant::Read, Grant::Write, Grant::Delete]
    }

    pub fn name(self) -> &'static str {
        match self {
            Grant::Read => "read",
            Grant::Write => "write",
            Grant::Delete => "delete",
        }
    }

    pub fn scope(self) -> &'static str {
        match self {
            Grant::Read => "gym:read",
            Grant::Write => "gym:write",
            Grant::Delete => "gym:delete",
        }
    }
}

// What an ability does to the log, as the contract classes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AbilityClass {
    Read,
    Add,
    Change,
    Remove,
}

impl AbilityClass {
    pub fn grant(self) -> Grant {
        match self {
            AbilityClass::Read => Grant::Read,
            AbilityClass::Add | AbilityClass::Change => Grant::Write,
            AbilityClass::Remove => Grant::Delete,
        }
    }
}

// Whether an agent's call does the thing, or puts it in front of the person to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentReach {
    Runs,
    Proposes,
    Withheld,
}

// One ability as the contract lists it: a device's Coach offers it under its own name, this server under `gym_`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Ability {
    name: String,
    description: String,
    input: Value,
    result: Value,
    class: AbilityClass,
    agent: AgentReach,
}

impl Ability {
    // The ability's tools/list entry. Every tool here repeats safely: what it writes goes by the ids it is sent.
    pub fn entry(&self, tool: Tool) -> Value {
        let grant = self.class.grant();
        let is_destructive = grant == Grant::Delete && self.agent != AgentReach::Proposes;

        json!({
            "name": tool.public_name(),
            "title": tool.title(),
            "description": Ability::public_text(&self.description),
            "inputSchema": Ability::public_schema(&self.input),
            "outputSchema": Ability::public_schema(&self.result),
            "annotations": {
                "title": tool.title(),
                "readOnlyHint": grant == Grant::Read,
                "destructiveHint": is_destructive,
                "idempotentHint": true,
                "openWorldHint": false,
            },
            "_meta": {"product": "gym", "access": grant.name()},
        })
    }

    // The schema with each tool its descriptions name called as an agent calls it.
    pub fn public_schema(schema: &Value) -> Value {
        match schema {
            Value::Object(members) => {
                let members = members.iter().map(|(key, held)| match (key.as_str(), held) {
                    ("description", Value::String(text)) => {
                        (key.clone(), Value::String(Ability::public_text(text)))
                    }
                    (_, held) => (key.clone(), Ability::public_schema(held)),
                });
                Value::Object(members.collect())
            }
            Value::Array(items) => Value::Array(items.iter().map(Ability::public_schema).collect()),
            Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => schema.clone(),
        }
    }

    // The contract names abilities bare, as Coach calls them: each whole word that names a tool here takes the prefix.
    pub fn public_text(text: &str) -> String {
        let is_apart = |letter: char| !letter.is_ascii_alphanumeric() && letter != '_';
        let pieces = text.split_inclusive(is_apart).map(|piece| {
            let word = piece.trim_end_matches(is_apart);
            match Tool::all().iter().any(|tool| tool.name() == word) {
                true => format!("{}{piece}", Tool::PREFIX),
                false => piece.to_owned(),
            }
        });
        pieces.collect()
    }
}

// The file every product surface of gym's abilities is held to.
#[derive(Deserialize)]
struct ContractFile {
    abilities: Vec<Ability>,
}

// Gym's tools as the contract declares them, each beside its ability.
#[derive(Clone, Debug, PartialEq)]
pub struct Contract(Vec<(Tool, Ability)>);

impl Contract {
    pub const FILE: &[u8] =
        include_bytes!("../../../../../packages/api-contract/gym/catalog-3.json");

    pub fn new() -> Result<Contract, ContractError> {
        let file: ContractFile =
            serde_json::from_slice(Contract::FILE).map_err(ContractError::Unread)?;

        let mut declared = Vec::new();
        for tool in Tool::all() {
            let ability = file.abilities.iter().find(|ability| ability.name == tool.name());
            let ability = ability.ok_or(ContractError::Undeclared(tool))?;
            declared.push((tool, ability.clone()));
        }
        Ok(Contract(declared))
    }

    pub fn declared_tools(&self) -> Vec<DeclaredTool<Tool>> {
        let declared = self.0.iter().map(|(tool, ability)| {
            let grant = ability.class.grant();
            DeclaredTool::new(*tool, tool.name(), grant.scope(), ability.entry(*tool))
        });
        declared.collect()
    }
}

// Why the contract cannot say what the tools are, so the server does not start.
#[derive(Debug)]
pub enum ContractError {
    Unread(serde_json::Error),
    Undeclared(Tool),
}

impl fmt::Display for ContractError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ContractError::Unread(error) => {
                write!(formatter, "gym's catalogue of abilities is unread: {error}")
            }
            ContractError::Undeclared(tool) => write!(
                formatter,
                "gym's catalogue of abilities declares no {}",
                tool.name()
            ),
        }
    }
}

impl Error for ContractError {}

#[cfg(test)]
mod tests {
    use service_mcp::wire::WireText;

    use super::*;

    #[test]
    fn the_list_fits_what_the_agents_gateway_counts_for_it() {
        let declared = Contract::new().unwrap().declared_tools();
        let entries: Vec<_> = declared.iter().map(DeclaredTool::entry).collect();

        let bytes = WireText::length(&entries);

        assert!(
            bytes <= 64 * 1024,
            "gym's list of tools is {bytes} bytes, and the agents' gateway counts 64 KiB for it: raise its \
             EXCHANGE_HELD and the sum in services/agents-gateway/ARCHITECTURE.md, and cut nothing from the list"
        );
    }

    #[test]
    fn a_tool_is_listed_as_the_contract_declares_it_and_named_as_an_agent_calls_it() {
        let declared = Contract::new().unwrap().declared_tools();

        let revoke = declared.iter().find(|tool| tool.tool() == Tool::RevokeShare).unwrap();
        assert_eq!(
            Value::Object(revoke.entry().clone()),
            json!({
                "name": "gym_revoke_share",
                "title": "Gym \u{b7} Revoke share",
                "description": "End a workout's link now: its url stops working at once.",
                "inputSchema": {
                    "type": "object",
                    "properties": {"sessionId": {
                        "type": "string",
                        "description": "From gym_list_sessions.",
                    }},
                    "required": ["sessionId"],
                    "additionalProperties": false,
                },
                "outputSchema": {
                    "type": "object",
                    "properties": {
                        "revoked": {"type": "boolean", "const": true},
                        "sessionId": {"type": "string"},
                    },
                    "required": ["revoked", "sessionId"],
                    "additionalProperties": false,
                },
                "annotations": {
                    "title": "Gym \u{b7} Revoke share",
                    "readOnlyHint": false,
                    "destructiveHint": true,
                    "idempotentHint": true,
                    "openWorldHint": false,
                },
                "_meta": {"product": "gym", "access": "delete"},
            })
        );

        let rows: Vec<String> = declared
            .iter()
            .map(|tool| {
                let hints = &tool.entry()["annotations"];
                format!(
                    "{},{},{}",
                    tool.public_name(),
                    tool.grant(),
                    hints["destructiveHint"]
                )
            })
            .collect();
        assert_eq!(
            rows.join("\n"),
            "gym_list_routines,gym:read,false\n\
             gym_list_exercises,gym:read,false\n\
             gym_list_sessions,gym:read,false\n\
             gym_get_session,gym:read,false\n\
             gym_get_sessions,gym:read,false\n\
             gym_last_time,gym:read,false\n\
             gym_get_last_times,gym:read,false\n\
             gym_get_stats,gym:read,false\n\
             gym_list_notes,gym:read,false\n\
             gym_list_bodyweight,gym:read,false\n\
             gym_create_routine,gym:write,false\n\
             gym_create_exercise,gym:write,false\n\
             gym_save_note,gym:write,false\n\
             gym_edit_note,gym:write,false\n\
             gym_share_session,gym:write,false\n\
             gym_propose_routine_change,gym:write,false\n\
             gym_propose_routine_removal,gym:delete,false\n\
             gym_revoke_share,gym:delete,true\n\
             gym_delete_note,gym:delete,true\n\
             gym_start_session,gym:write,false\n\
             gym_log_set,gym:write,false\n\
             gym_log_sets,gym:write,false\n\
             gym_import_session,gym:write,false\n\
             gym_finish_session,gym:write,false\n\
             gym_update_exercise,gym:write,false\n\
             gym_discard_session,gym:delete,true"
        );
    }

    #[test]
    fn only_a_whole_word_that_names_a_tool_takes_the_prefix() {
        let told = Ability::public_text(
            "Call `get_session`, or list_sessions; get_sessions_later and propose_workout_change stay.",
        );

        assert_eq!(
            told,
            "Call `gym_get_session`, or gym_list_sessions; get_sessions_later and propose_workout_change stay."
        );
    }
}
