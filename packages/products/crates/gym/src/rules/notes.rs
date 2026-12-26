use crate::changes::{Change, Changes};
use crate::errors::{RecordRef, Refusal};
use crate::note::Note;
use crate::time::EpochMillis;

// A note is dated by what it says: a move among the others leaves its date.
pub fn date_note(
    stored: Option<&Note>,
    joined: &Note,
    is_retitled: bool,
    now: EpochMillis,
) -> Result<Changes, Refusal> {
    if stored.is_none() || is_retitled {
        joined.title().refuse_blank(RecordRef::Note(joined.id().clone()))?;
    }
    if stored.is_some_and(|stored| stored.says_the_same_as(joined)) {
        return Ok(Changes::default());
    }

    Ok(Changes::new(vec![Change::NoteDated {
        note: joined.id().clone(),
        at: now,
    }]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::NoteId;
    use crate::values::Name;

    #[test]
    fn a_note_is_dated_by_what_it_says_and_takes_no_blank_title() {
        let now = EpochMillis::new(1_800_000_000_000);
        let id = NoteId::new("note-0001").unwrap();
        let note = |title: &str, body: &str| {
            Note::new(
                id.clone(),
                Name::new(title),
                body.to_owned(),
                "a0".to_owned(),
            )
        };
        let dated = Ok(Changes::new(vec![Change::NoteDated {
            note: id.clone(),
            at: now,
        }]));

        let stored = note("Knee", "Warm up longer");
        let moved = Note::new(
            id.clone(),
            Name::new("Knee"),
            "Warm up longer".to_owned(),
            "a1".to_owned(),
        );
        assert_eq!(date_note(None, &stored, false, now), dated);
        assert_eq!(
            date_note(Some(&stored), &note("Knee", "Fine"), false, now),
            dated
        );
        assert_eq!(
            date_note(Some(&stored), &moved, false, now),
            Ok(Changes::default())
        );

        let old = note(" ", "Warm up longer");
        assert_eq!(date_note(Some(&old), &note(" ", "Fine"), false, now), dated);

        let refusal = date_note(Some(&stored), &old, true, now).unwrap_err();
        assert_eq!(refusal.code(), "invalid");
        assert_eq!(
            refusal.to_string(),
            "the new name of note note-0001 shows nothing"
        );
    }
}
