// One of the three products, as a place the app can open in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    Journal,
    Gym,
    Roadmap,
}

impl Room {
    pub fn all() -> [Room; 3] {
        [Room::Journal, Room::Gym, Room::Roadmap]
    }

    pub fn name(self) -> &'static str {
        match self {
            Room::Journal => "journal",
            Room::Gym => "gym",
            Room::Roadmap => "roadmap",
        }
    }
}

// How light a person wants the app.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Appearance {
    pub fn all() -> [Appearance; 3] {
        [Appearance::System, Appearance::Light, Appearance::Dark]
    }

    pub fn name(self) -> &'static str {
        match self {
            Appearance::System => "system",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }
}

// Where the app begins when Android kept no pages of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opening {
    Introduction,
    WhereToStart,
    InRoom(Room),
}

// What the app remembers of itself on this phone, whoever is signed in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shell {
    introduction_seen: bool,
    appearance: Appearance,
    last_room: Option<Room>,
    is_copied: bool,
}

impl Shell {
    pub fn new(
        introduction_seen: bool,
        appearance: Appearance,
        last_room: Option<Room>,
        is_copied: bool,
    ) -> Shell {
        Shell {
            introduction_seen,
            appearance,
            last_room,
            is_copied,
        }
    }

    // This phone was set up from another one, and this is the app's first start on it.
    pub fn is_copied(self) -> bool {
        self.is_copied
    }

    pub fn appearance(self) -> Appearance {
        self.appearance
    }

    // Whoever has been in a room is past the way in.
    pub fn opening(self) -> Opening {
        match self.last_room {
            Some(room) => Opening::InRoom(room),
            None if self.introduction_seen => Opening::WhereToStart,
            None => Opening::Introduction,
        }
    }
}
