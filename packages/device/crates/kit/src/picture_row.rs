use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use sync_core::json::{Json, ObjectBuilder};

// A picture a person sent to a Coach, as a row of the phone's keeps it: the original, and beside it the smaller copy a model reads.
pub struct PictureRow {
    model: Arc<[u8]>,
}

// A picture's bytes for a screen. It is the person's, so it is never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct PictureBytes(Arc<[u8]>);

impl PictureBytes {
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl PictureRow {
    pub const KIND: &'static str = "picture";

    pub fn key(picture: &str) -> String {
        format!("{}:{picture}", PictureRow::KIND)
    }

    // The picture a row of this kind is of.
    pub fn picture(key: &str) -> Option<&str> {
        key.strip_prefix(PictureRow::KIND)?.strip_prefix(':')
    }

    // The row of a picture that was just chosen.
    pub fn row(media_type: &str, original: &[u8], model: &[u8]) -> Json {
        ObjectBuilder::new()
            .str("mediaType", media_type)
            .str("original", &STANDARD.encode(original))
            .str("model", &STANDARD.encode(model))
            .object()
    }

    // None of a row that holds no copy that can be read, which is a picture that is missing.
    pub fn from_row(row: &Json) -> Option<PictureRow> {
        let model = PictureRow::copy(row, "model")?;

        Some(PictureRow { model })
    }

    // The picture as the person chose it, for a screen.
    pub fn original(row: &Json) -> Option<PictureBytes> {
        PictureRow::copy(row, "original").map(PictureBytes)
    }

    pub fn into_model(self) -> Arc<[u8]> {
        self.model
    }

    fn copy(row: &Json, member: &str) -> Option<Arc<[u8]>> {
        let copy = row.get(member).and_then(Json::as_str)?;
        let copy = STANDARD.decode(copy).ok().filter(|copy| !copy.is_empty())?;

        Some(copy.into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chosen_picture_is_kept_whole_beside_the_copy_a_model_reads() {
        let row = PictureRow::row("image/png", &[1, 2, 3], &[255, 216, 255]);

        let expected = br#"{"mediaType":"image/png","original":"AQID","model":"/9j/"}"#;
        assert_eq!(row, Json::parse(expected).unwrap());
    }

    #[test]
    fn a_picture_is_read_from_its_row_only_where_its_copy_is_whole() {
        let model = |row: &str| {
            let row = Json::parse(row.as_bytes()).unwrap();
            PictureRow::from_row(&row).map(|row| row.into_model().to_vec())
        };

        assert_eq!(
            model(r#"{"model":"/9j/4AAQ"}"#),
            Some(vec![255, 216, 255, 224, 0, 16])
        );
        assert_eq!(
            model(r#"{"model":"/9j/4A=="}"#),
            Some(vec![255, 216, 255, 224])
        );

        let unreadable = [
            r#"{"original":"/9j/4AAQ"}"#,
            r#"{"model":""}"#,
            r#"{"model":"/9j/4AA"}"#,
            r#"{"model":"/9j/4AAQ\n"}"#,
            r#"{"model":"_9j_4AAQ"}"#,
            r#"{"model":7}"#,
            r#""/9j/4AAQ""#,
        ];
        assert_eq!(unreadable.map(model), [const { None::<Vec<u8>> }; 7]);
    }
}
