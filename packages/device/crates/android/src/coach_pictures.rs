use device_app::turn::Turn;
use device_coach::asked::TypedQuestion;
use device_coach::picture::{ChosenPicture, PictureBytes, TypedPicture};

use crate::turn::TurnOut;

// The picture beside a question that is not sent. It is the person's, so it is never printed.
#[derive(PartialEq, uniffi::Record)]
#[uniffi(name = "KeptPicture")]
pub struct KeptPictureOut {
    pub id: String,
    // As the person chose it. None where this phone has it no more.
    pub bytes: Option<Vec<u8>>,
}

impl KeptPictureOut {
    // None where words stand there alone.
    pub fn new(typed: &TypedQuestion) -> Option<KeptPictureOut> {
        Some(KeptPictureOut {
            id: typed.draft().picture()?.to_owned(),
            bytes: typed.picture().map(PictureBytes::bytes).map(<[u8]>::to_vec),
        })
    }
}

// The picture that stands beside a question as it is kept.
#[derive(uniffi::Enum)]
#[uniffi(name = "QuestionPicture")]
pub enum QuestionPictureIn {
    // The one that was kept before, by its id.
    Kept {
        id: String,
    },
    // One just chosen, under an id of 22 to 64 letters, digits, - and _, which a random UUID is. The model reads the smaller copy, a JPEG.
    Chosen {
        id: String,
        media_type: String,
        original: Vec<u8>,
        model: Vec<u8>,
    },
}

impl QuestionPictureIn {
    // None for one that could not be sent.
    pub fn typed(self) -> Option<TypedPicture> {
        Some(match self {
            QuestionPictureIn::Kept { id } => TypedPicture::Kept(id),
            QuestionPictureIn::Chosen {
                id,
                media_type,
                original,
                model,
            } => TypedPicture::Chosen(ChosenPicture::new(&id, &media_type, original, model)?),
        })
    }
}

#[derive(uniffi::Record)]
#[uniffi(name = "SentPictureRead")]
pub struct SentPictureReadOut {
    pub picture: SentPictureOut,
    pub turn: TurnOut,
}

impl SentPictureReadOut {
    pub fn new(sent: Option<Option<PictureBytes>>, turn: &Turn) -> SentPictureReadOut {
        SentPictureReadOut {
            picture: match sent {
                Some(Some(picture)) => SentPictureOut::Here {
                    bytes: picture.bytes().to_vec(),
                },
                Some(None) => SentPictureOut::Elsewhere,
                None => SentPictureOut::NotRead,
            },
            turn: TurnOut::from(turn),
        }
    }
}

// A picture of a message. It is the person's, so it is never printed.
#[derive(PartialEq, uniffi::Enum)]
#[uniffi(name = "SentPicture")]
pub enum SentPictureOut {
    // As the person chose it.
    Here { bytes: Vec<u8> },
    // Its bytes stay on the phone that sent it.
    Elsewhere,
    NotRead,
}
