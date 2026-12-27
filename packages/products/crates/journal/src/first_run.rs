use crate::errors::{Breach, Field, Violation};

// Whether something a journal shows only at its beginning is still to be shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Invitation {
    #[default]
    Pending,
    Retired,
}

impl Invitation {
    pub fn new(field: Field, written: Option<&str>) -> Result<Invitation, Violation> {
        match written {
            None | Some("pending") => Ok(Invitation::Pending),
            Some("retired") => Ok(Invitation::Retired),
            Some(_) => Err(Violation::new(field, Breach::NotOneOf)),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Invitation::Pending => "pending",
            Invitation::Retired => "retired",
        }
    }
}

// The first run's fields as a store holds them, each absent where nothing was written.
#[derive(Clone, Debug, Default)]
pub struct WrittenFirstRun {
    pub placeholder: Option<String>,
    pub privacy_line: Option<String>,
    pub first_page: Option<String>,
    pub scales: Option<String>,
}

// How far a journal's first run has come, which follows the account from one device to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FirstRun {
    placeholder: Invitation,
    privacy_line: Invitation,
    first_page: Invitation,
    scales: Invitation,
}

impl FirstRun {
    pub fn new(written: &WrittenFirstRun) -> Result<FirstRun, Violation> {
        let placeholder = Invitation::new(Field::Placeholder, written.placeholder.as_deref())?;
        let privacy_line = Invitation::new(Field::PrivacyLine, written.privacy_line.as_deref())?;
        let first_page = Invitation::new(Field::FirstPage, written.first_page.as_deref())?;
        let scales = Invitation::new(Field::Scales, written.scales.as_deref())?;

        Ok(FirstRun {
            placeholder,
            privacy_line,
            first_page,
            scales,
        })
    }

    pub fn placeholder(self) -> Invitation {
        self.placeholder
    }

    pub fn privacy_line(self) -> Invitation {
        self.privacy_line
    }

    pub fn first_page(self) -> Invitation {
        self.first_page
    }

    pub fn scales(self) -> Invitation {
        self.scales
    }
}
