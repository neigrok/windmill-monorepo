use device_account::shell;

use crate::device::Device;
use crate::turn::TurnOut;

#[uniffi::export]
impl Device {
    pub fn shell(&self) -> ShellOut {
        let (shell, turn) = self.0.shell();

        ShellOut {
            opening: Opening::from(shell.opening()),
            appearance: Appearance::from(shell.appearance()),
            is_copied: shell.is_copied(),
            turn: TurnOut::from(&turn),
        }
    }

    pub fn keep_introduction_seen(&self) -> TurnOut {
        TurnOut::from(&self.0.keep_introduction_seen())
    }

    pub fn keep_appearance(&self, appearance: Appearance) -> TurnOut {
        TurnOut::from(&self.0.keep_appearance(appearance.into()))
    }

    pub fn keep_last_room(&self, room: Room) -> TurnOut {
        TurnOut::from(&self.0.keep_last_room(room.into()))
    }
}

// What the app remembers of itself, whoever is signed in.
#[derive(uniffi::Record)]
#[uniffi(name = "Shell")]
pub struct ShellOut {
    // Where it begins when Android kept no pages of it.
    pub opening: Opening,
    pub appearance: Appearance,
    // The phone was set up from another one, and this is the first start on it.
    pub is_copied: bool,
    pub turn: TurnOut,
}

#[derive(uniffi::Enum)]
pub enum Opening {
    Introduction,
    WhereToStart,
    InRoom { room: Room },
}

impl From<shell::Opening> for Opening {
    fn from(opening: shell::Opening) -> Self {
        match opening {
            shell::Opening::Introduction => Opening::Introduction,
            shell::Opening::WhereToStart => Opening::WhereToStart,
            shell::Opening::InRoom(room) => Opening::InRoom { room: room.into() },
        }
    }
}

#[derive(uniffi::Enum)]
pub enum Room {
    Journal,
    Gym,
    Roadmap,
}

impl From<shell::Room> for Room {
    fn from(room: shell::Room) -> Self {
        match room {
            shell::Room::Journal => Room::Journal,
            shell::Room::Gym => Room::Gym,
            shell::Room::Roadmap => Room::Roadmap,
        }
    }
}

impl From<Room> for shell::Room {
    fn from(room: Room) -> Self {
        match room {
            Room::Journal => shell::Room::Journal,
            Room::Gym => shell::Room::Gym,
            Room::Roadmap => shell::Room::Roadmap,
        }
    }
}

#[derive(uniffi::Enum)]
pub enum Appearance {
    System,
    Light,
    Dark,
}

impl From<shell::Appearance> for Appearance {
    fn from(appearance: shell::Appearance) -> Self {
        match appearance {
            shell::Appearance::System => Appearance::System,
            shell::Appearance::Light => Appearance::Light,
            shell::Appearance::Dark => Appearance::Dark,
        }
    }
}

impl From<Appearance> for shell::Appearance {
    fn from(appearance: Appearance) -> Self {
        match appearance {
            Appearance::System => shell::Appearance::System,
            Appearance::Light => shell::Appearance::Light,
            Appearance::Dark => shell::Appearance::Dark,
        }
    }
}
