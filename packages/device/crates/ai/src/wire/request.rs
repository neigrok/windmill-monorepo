use std::fmt;

use crate::ids::CallId;
use crate::service::{LeavingPicture, LeavingWords};
use crate::wire::answer::Awaited;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Put,
}

// What one request sends, and of which kind it is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Body<'a> {
    content_type: &'static str,
    bytes: &'a [u8],
}

impl<'a> Body<'a> {
    pub fn content_type(&self) -> &'static str {
        self.content_type
    }

    pub fn bytes(&self) -> &'a [u8] {
        self.bytes
    }
}

// One request to the AI service, but for the pass it goes under. Those that carry what a person wrote are made of a sending the person let go, and of nothing else.
#[derive(Clone, PartialEq, Eq)]
pub struct CallRequest<'a> {
    method: Method,
    path: String,
    body: Option<Body<'a>>,
    awaited: Awaited,
}

impl<'a> CallRequest<'a> {
    // The label tells the service what the caller is doing, for its own figures.
    pub fn words(words: LeavingWords<'a>, label: &str) -> CallRequest<'a> {
        let call = words.call();
        let label: String = label
            .bytes()
            .map(|byte| match byte {
                b'-' | b'.' | b'_' | b'~' => char::from(byte).to_string(),
                _ if byte.is_ascii_alphanumeric() => char::from(byte).to_string(),
                _ => format!("%{byte:02X}"),
            })
            .collect();

        CallRequest {
            method: Method::Put,
            path: format!("/v1/calls/{}/text?label={label}", call.as_str()),
            body: Some(Body {
                content_type: "application/json",
                bytes: words.body().as_str().as_bytes(),
            }),
            awaited: Awaited::Events(call.clone()),
        }
    }

    pub fn picture(picture: LeavingPicture<'a>) -> CallRequest<'a> {
        let picture = picture.picture();

        CallRequest {
            method: Method::Put,
            path: format!("/v1/pictures/{}", picture.id().as_str()),
            body: Some(Body {
                content_type: picture.media_type().name(),
                bytes: picture.bytes(),
            }),
            awaited: Awaited::Kept,
        }
    }

    // The answer of a call that was made, from after an event on.
    pub fn answer(call: &CallId, after: Option<u64>) -> CallRequest<'static> {
        let after = after.map_or(String::new(), |after| format!("?after={after}"));

        CallRequest {
            method: Method::Get,
            path: format!("/v1/calls/{}/result{after}", call.as_str()),
            body: None,
            awaited: Awaited::Events(call.clone()),
        }
    }

    pub fn method(&self) -> Method {
        self.method
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn body(&self) -> Option<Body<'a>> {
        self.body
    }

    pub fn awaited(&self) -> &Awaited {
        &self.awaited
    }
}

impl fmt::Debug for CallRequest<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let length = self.body.map_or(0, |body| body.bytes.len());
        write!(formatter, "CallRequest({:?}, {length} bytes)", self.method)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use sync_core::jcs::Canonical;
    use sync_core::json::Json;

    use super::*;
    use crate::ids::PictureId;
    use crate::service::{MediaType, Picture};
    use crate::words::Words;

    fn wire() -> Json {
        let wire = include_str!("../../../../../api-contract/ai/wire/fixtures.json");
        Json::parse(wire.as_bytes()).unwrap()
    }

    #[test]
    fn the_words_of_the_shared_requests_leave_as_they_were_written() {
        let wire = wire();
        let call = CallId::new("abcdefghijklmnopqrstuv").unwrap();

        for name in ["textRequest", "textPictureRequest"] {
            let written = Canonical::new(wire.get(name).unwrap()).into_string();
            let words = Words::new(written.clone());
            let request = CallRequest::words(LeavingWords::new(&call, &words), "gym coach&more=1");

            assert_eq!(request.method(), Method::Put);
            assert_eq!(
                request.path(),
                "/v1/calls/abcdefghijklmnopqrstuv/text?label=gym%20coach%26more%3D1"
            );
            let body = request.body().unwrap();
            assert_eq!(body.content_type(), "application/json");
            assert_eq!(body.bytes(), written.as_bytes());
            assert_eq!(*request.awaited(), Awaited::Events(call.clone()));
        }
    }

    #[test]
    fn a_picture_of_the_shared_wire_goes_to_its_own_place_as_what_it_is() {
        let wire = wire();
        let uploads = wire.get("pictureUploads").unwrap().as_array().unwrap().iter();
        let sent: Vec<String> = uploads
            .map(|upload| {
                let text = |name: &str| upload.get(name).unwrap().as_str().unwrap();
                let kinds = [MediaType::Jpeg, MediaType::Png];
                let kind = kinds.into_iter().find(|kind| kind.name() == text("mediaType"));
                let id = PictureId::new(text("pictureId")).unwrap();
                let bytes: Arc<[u8]> = text("data").as_bytes().into();
                let picture = Picture::new(id, kind.unwrap(), bytes);

                let request = CallRequest::picture(LeavingPicture::new(&picture));
                assert_eq!(
                    (request.method(), request.awaited()),
                    (Method::Put, &Awaited::Kept)
                );
                let body = request.body().unwrap();
                assert_eq!(body.bytes(), text("data").as_bytes());
                format!("{} {}", request.path(), body.content_type())
            })
            .collect();

        assert_eq!(
            sent,
            [
                "/v1/pictures/pictureabcdefghijklmn0 image/png",
                "/v1/pictures/pictureabcdefghijklmn1 image/jpeg",
            ]
        );
    }

    #[test]
    fn an_answer_is_asked_for_from_after_the_last_event_and_without_a_word() {
        let call = CallId::new("abcdefghijklmnopqrstuv").unwrap();
        let whole = CallRequest::answer(&call, None);
        let rest = CallRequest::answer(&call, Some(7));

        assert_eq!(whole.path(), "/v1/calls/abcdefghijklmnopqrstuv/result");
        assert_eq!(
            rest.path(),
            "/v1/calls/abcdefghijklmnopqrstuv/result?after=7"
        );
        assert_eq!(rest.method(), Method::Get);
        assert!(rest.body().is_none());
        assert_eq!(*rest.awaited(), Awaited::Events(call));
    }

    #[test]
    fn a_request_prints_neither_its_words_nor_its_call() {
        let call = CallId::new("abcdefghijklmnopqrstuv").unwrap();
        let words = Words::new("Big task".to_owned());
        let request = CallRequest::words(LeavingWords::new(&call, &words), "gym");

        assert_eq!(format!("{request:?}"), "CallRequest(Put, 8 bytes)");
    }
}
