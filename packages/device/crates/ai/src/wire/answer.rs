use std::fmt;
use std::mem;

use sync_core::json::Json;

use crate::ids::CallId;
use crate::refusals::{CallFailure, CallRefusal};
use crate::service::{AnswerEnd, Said, ServiceEvent, ServiceHeard, Stop};
use crate::wire::allowance::Allowance;
use crate::wire::event_lines::{EventLines, NamedEvent, NoEvents};
use crate::wire::shapes::{Amount, is_class, is_message, is_tool_call, whole_object};
use crate::words::{WordedJson, Words};

// What a request is answered with, where it is not refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Awaited {
    // The events of this call, up to the one that ends it.
    Events(CallId),
    // That a picture is held, which its status alone says.
    Kept,
}

enum Reading {
    Events { call: CallId, lines: EventLines },
    Refusal { status: u16, body: Vec<u8> },
    // The status and the kind of the body have said it, and the body is not read.
    Settled(ServiceHeard),
    Over,
}

// One answer of the service as it comes: its status first, then its body in pieces cut anywhere. What it gives is heard in its order, and after the last of it nothing more.
pub struct CallAnswer {
    reading: Reading,
    allowance: Option<Allowance>,
}

impl CallAnswer {
    const LONGEST_REFUSAL: usize = 64 * 1024;

    pub fn new(awaited: &Awaited, status: u16, content_type: &str) -> CallAnswer {
        let kind = content_type.split(';').next().unwrap_or_default().trim();
        let is_kind = |awaited: &str| kind.eq_ignore_ascii_case(awaited);

        let reading = match (awaited, status) {
            (Awaited::Events(call), 200) if is_kind("text/event-stream") => Reading::Events {
                call: call.clone(),
                lines: EventLines::default(),
            },
            (Awaited::Kept, 204) => Reading::Settled(ServiceHeard::PictureKept),
            (Awaited::Events(_) | Awaited::Kept, 200..=299) => {
                Reading::Settled(ServiceHeard::Unreadable)
            }
            // Something between the phone and the service may answer in its place, and that proves nothing.
            (Awaited::Events(_) | Awaited::Kept, _) if is_kind("application/json") => {
                Reading::Refusal {
                    status,
                    body: Vec::new(),
                }
            }
            (Awaited::Events(_) | Awaited::Kept, _) => Reading::Settled(ServiceHeard::Lost),
        };
        CallAnswer {
            reading,
            allowance: None,
        }
    }

    // What the next bytes say.
    pub fn hear(&mut self, bytes: &[u8]) -> Vec<ServiceHeard> {
        match &mut self.reading {
            Reading::Events { call, lines } => {
                let events = lines.push(bytes);
                let call = call.clone();
                self.heard(&call, events)
            }
            Reading::Refusal { body, .. } => {
                if body.len() + bytes.len() > CallAnswer::LONGEST_REFUSAL {
                    self.reading = Reading::Over;
                    return vec![ServiceHeard::Lost];
                }
                body.extend_from_slice(bytes);
                Vec::new()
            }
            Reading::Settled(_) => self.end().into_iter().collect(),
            Reading::Over => Vec::new(),
        }
    }

    // The body has ended or broken off, which is the same: only its last event says that an answer is whole.
    pub fn end(&mut self) -> Option<ServiceHeard> {
        match mem::replace(&mut self.reading, Reading::Over) {
            Reading::Events { .. } => Some(ServiceHeard::Lost),
            Reading::Refusal { status, body } => {
                let refused = CallAnswer::refusal(status, &body);
                self.allowance = refused.and_then(|(_, allowance)| allowance);
                Some(refused.map_or(ServiceHeard::Lost, |(refusal, _)| {
                    ServiceHeard::Refused(refusal)
                }))
            }
            Reading::Settled(heard) => Some(heard),
            Reading::Over => None,
        }
    }

    // Nothing more of it is listened to, so its connection can be let go.
    pub fn is_over(&self) -> bool {
        matches!(self.reading, Reading::Over)
    }

    // What the service said is left, where this answer told it.
    pub fn allowance(&self) -> Option<Allowance> {
        self.allowance
    }

    fn heard(
        &mut self,
        call: &CallId,
        events: Vec<Result<NamedEvent, NoEvents>>,
    ) -> Vec<ServiceHeard> {
        let mut heard = Vec::new();
        for event in events {
            let said = event.ok().and_then(|event| CallAnswer::said(call, &event));
            let Some((id, said, allowance)) = said else {
                self.reading = Reading::Over;
                heard.push(ServiceHeard::Unreadable);
                return heard;
            };

            let is_last = match said {
                Said::Ended(_) | Said::Failed(_) => true,
                Said::Started | Said::Text(_) | Said::Calling => false,
            };
            heard.push(ServiceHeard::Event(ServiceEvent::new(id, said)));
            if is_last {
                self.allowance = allowance;
                self.reading = Reading::Over;
                return heard;
            }
        }
        heard
    }

    // An event's number, what it says, and what it tells of the allowance. None where it breaks the wire's rules.
    fn said(call: &CallId, event: &NamedEvent) -> Option<(u64, Said, Option<Allowance>)> {
        let data = &event.data;
        let (said, allowance) = match event.name.as_str() {
            "started" => {
                let started = whole_object(data, &["callId", "served", "maxTokens"])?;
                let is_this = started.get("callId")?.as_str()? == call.as_str();
                let has_room = started.get("maxTokens")?.as_number()?.safe_count()? > 0;
                let is_started = is_this && has_room && is_class(started.get("served")?);
                is_started.then_some((Said::Started, None))?
            }
            "text" => {
                let delta = whole_object(data, &["delta"])?.get("delta")?.as_str()?;
                (Said::Text(Words::new(delta.to_owned())), None)
            }
            "toolCall" => is_tool_call(data).then_some((Said::Calling, None))?,
            "ended" => {
                let ended = whole_object(data, &["stop", "message", "charged", "allowance"])?;
                let stop = Stop::new(ended.get("stop")?.as_str()?)?;
                let message = ended.get("message").filter(|message| is_message(message))?;
                let allowance = CallAnswer::settled(data)?;

                let end = AnswerEnd::new(stop, WordedJson::new(message.clone()));
                (Said::Ended(end), allowance)
            }
            "failed" => {
                let failed = whole_object(data, &["code", "charged", "allowance"])?;
                let failure = CallFailure::new(failed.get("code")?.as_str()?)?;
                (Said::Failed(failure), CallAnswer::settled(data)?)
            }
            _ => return None,
        };

        Some((event.id, said, allowance))
    }

    // What the last event tells of the money. Either may be null, where the service could not say it in time.
    fn settled(data: &Json) -> Option<Option<Allowance>> {
        let charged = data.get("charged")?;
        let is_told = *charged == Json::Null || Amount::parse(charged).is_some();

        Allowance::told(data).filter(|_| is_told)
    }

    // A refusal of the service's own, by a code that goes with its status.
    fn refusal(status: u16, body: &[u8]) -> Option<(CallRefusal, Option<Allowance>)> {
        let body = Json::parse(body).ok()?;
        let refused = whole_object(&body, &["code", "allowance"])?;
        let refusal = CallRefusal::new(refused.get("code")?.as_str()?)?;
        let allowance = Allowance::told(&body)?;

        (refusal.status() == status).then_some((refusal, allowance))
    }
}

// Its bytes may be of an answer.
impl fmt::Debug for CallAnswer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "CallAnswer(over: {})", self.is_over())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wire() -> Json {
        let wire = include_str!("../../../../../api-contract/ai/wire/fixtures.json");
        Json::parse(wire.as_bytes()).unwrap()
    }

    fn call() -> CallId {
        CallId::new("abcdefghijklmnopqrstuv").unwrap()
    }

    fn events() -> Awaited {
        Awaited::Events(call())
    }

    fn event(id: u64, name: &str, data: &Json) -> String {
        let data = sync_core::jcs::Canonical::new(data).into_string();
        format!("id: {id}\nevent: {name}\ndata: {data}\n\n")
    }

    // All that is heard of one answer whose body came in these pieces.
    fn heard(
        awaited: &Awaited,
        status: u16,
        kind: &str,
        pieces: &[&[u8]],
    ) -> (Vec<ServiceHeard>, Option<Allowance>) {
        let mut answer = CallAnswer::new(awaited, status, kind);
        let mut heard: Vec<ServiceHeard> =
            pieces.iter().flat_map(|piece| answer.hear(piece)).collect();
        heard.extend(answer.end());

        assert!(answer.is_over());
        (heard, answer.allowance())
    }

    fn stream(body: &str) -> Vec<ServiceHeard> {
        heard(&events(), 200, "text/event-stream", &[body.as_bytes()]).0
    }

    fn text(id: u64, words: &str) -> ServiceHeard {
        let words = Words::new(words.to_owned());
        ServiceHeard::Event(ServiceEvent::new(id, Said::Text(words)))
    }

    // Each is claimed here or in the request's tests, but for what a phone's text call never meets: the doors for operators, a call's status, which nobody asks, and live transcription, which comes with Talk.
    #[test]
    fn every_part_of_the_shared_wire_is_claimed_or_left_out_by_name() {
        let wire = wire();
        let parts = wire.as_object().unwrap().members().iter();
        let parts: Vec<&str> = parts.map(|(name, _)| &**name).collect();

        let mut known = vec![
            "allowance",
            "allowances",
            "pictureUploads",
            "prestreamRefusals",
            "refusals",
            "textEvents",
            "textPictureRequest",
            "textRequest",
            "textTerminals",
        ];
        let of_operators = [
            "corrections",
            "grantOutcomes",
            "internalCalls",
            "internalPages",
            "internalPrincipal",
            "internalRequests",
            "shared",
        ];
        let of_a_status = ["calls"];
        let of_talk = [
            "liveDispatchFailures",
            "liveEvents",
            "liveFirstFailures",
            "liveFrames",
            "liveTerminals",
        ];
        known.extend(of_operators);
        known.extend(of_a_status);
        known.extend(of_talk);
        known.sort_unstable();
        assert_eq!(parts, known);
    }

    #[test]
    fn every_event_of_the_shared_wire_is_heard_as_what_it_says() {
        let wire = wire();
        let mut told = Vec::new();

        let events = wire.get("textEvents").unwrap().as_array().unwrap().iter();
        let ends = wire.get("textTerminals").unwrap().as_object().unwrap().members().iter();
        for played in events.chain(ends.map(|(_, end)| end)) {
            let name = played.get("event").unwrap().as_str().unwrap();
            let body = event(7, name, played.get("data").unwrap());
            let heard = stream(&body);
            let Some(ServiceHeard::Event(event)) = heard.first() else {
                panic!("{name} is not heard");
            };

            let (id, said) = event.clone().into_parts();
            assert_eq!(id, 7);
            told.push(match said {
                Said::Started => "started".to_owned(),
                Said::Text(words) => words.as_str().to_owned(),
                Said::Calling => "calling".to_owned(),
                Said::Ended(end) => {
                    let stop = end.stop();
                    let message = end.into_message().into_json();
                    assert_eq!(Some(&message), played.get("data").unwrap().get("message"));
                    format!("{stop:?}")
                }
                Said::Failed(failure) => failure.code().to_owned(),
            });
        }

        assert_eq!(
            told,
            [
                "started",
                "Hello",
                "calling",
                "Completed",
                "provider_failed",
                "Completed",
                "Declined",
                "Completed",
                "provider_failed",
                "provider_rejected",
                "provider_unavailable",
                "ToolCalls",
                "Truncated",
            ]
        );
    }

    #[test]
    fn every_refusal_of_the_shared_wire_is_told_under_its_own_status_alone() {
        let wire = wire();
        let refusals = wire.get("refusals").unwrap().as_array().unwrap().iter();
        let before = wire.get("prestreamRefusals").unwrap().as_object().unwrap().members().iter();

        for refused in refusals.chain(before.map(|(_, refused)| refused)) {
            let status = refused.get("status").unwrap().as_number().unwrap().safe_count().unwrap();
            let status = u16::try_from(status).unwrap();
            let body = refused.get("body").unwrap();
            let refusal = CallRefusal::new(body.get("code").unwrap().as_str().unwrap());
            let body = sync_core::jcs::Canonical::new(body).into_string();
            let told = |status: u16, body: &str| {
                let kind = "application/json; charset=utf-8";
                heard(&events(), status, kind, &[body.as_bytes()]).0
            };

            // The one that background work alone is told has no name here.
            let expected = refusal.map_or(ServiceHeard::Lost, ServiceHeard::Refused);
            assert_eq!(told(status, &body), [expected]);
            assert_eq!(told(418, &body), [ServiceHeard::Lost]);

            for cut in 0..body.len() {
                assert_eq!(told(status, &body[..cut]), [ServiceHeard::Lost]);
            }
        }
    }

    #[test]
    fn an_answer_is_the_same_wherever_its_bytes_are_cut_and_whole_only_with_its_last_event() {
        let wire = wire();
        let end = wire.get("textTerminals").unwrap().get("completed").unwrap().get("data").unwrap();
        let begun = "id: 1\r\nevent: text\r\ndata: {\"delta\":\"Größer 日本\"}\r\n\r\n: awake\n\nid: 2\nevent: text\ndata: {\"delta\":\ndata: \"\u{1f3cb} up\"}\n\n";
        let body = format!("{begun}{}", event(3, "ended", end));
        let body = body.as_bytes();
        let second_starts = begun.find(": awake").unwrap();

        let (whole, allowance) = heard(&events(), 200, "text/event-stream", &[body]);
        assert_eq!(
            whole[..2],
            [text(1, "Größer 日本"), text(2, "\u{1f3cb} up")]
        );
        assert_eq!(whole.len(), 3);
        assert!(allowance.is_some());

        let single: Vec<&[u8]> = body.chunks(1).collect();
        assert_eq!(
            heard(&events(), 200, "text/event-stream", &single),
            (whole.clone(), allowance)
        );

        for cut in 0..body.len() {
            let (first, second) = body.split_at(cut);
            let halves = heard(&events(), 200, "text/event-stream", &[first, second]);
            assert_eq!(halves, (whole.clone(), allowance));

            let came = match cut {
                _ if cut >= begun.len() => 2,
                _ if cut >= second_starts => 1,
                _ => 0,
            };
            let mut broken = whole[..came].to_vec();
            broken.push(ServiceHeard::Lost);
            assert_eq!(
                heard(&events(), 200, "text/event-stream", &[first]),
                (broken, None)
            );
        }
    }

    #[test]
    fn nothing_is_heard_after_the_last_event() {
        let wire = wire();
        let failed = wire.get("textTerminals").unwrap().get("provider_failed").unwrap();
        let end = event(1, "failed", failed.get("data").unwrap());
        let more = event(2, "text", &Json::parse(b"{\"delta\":\"More\"}").unwrap());

        let failed = Said::Failed(CallFailure::ProviderFailed);
        let last = ServiceHeard::Event(ServiceEvent::new(1, failed));
        assert_eq!(stream(&format!("{end}{more}")), std::slice::from_ref(&last));

        let pieces = [end.as_bytes(), more.as_bytes()];
        assert_eq!(
            heard(&events(), 200, "text/event-stream", &pieces).0,
            [last]
        );
    }

    #[test]
    fn a_line_and_an_event_that_never_end_are_given_up_at_two_million_bytes() {
        let piece = [b'a'; 1000];
        let mut line = CallAnswer::new(&events(), 200, "text/event-stream");
        let taken = (0..2_100).take_while(|_| line.hear(&piece).is_empty()).count();
        assert_eq!((taken, line.is_over()), (2000, true));

        let mut lines = CallAnswer::new(&events(), 200, "text/event-stream");
        let piece = format!("data:{}\n", "a".repeat(994));
        let taken = (0..2_100).take_while(|_| lines.hear(piece.as_bytes()).is_empty()).count();
        assert_eq!((taken, lines.is_over()), (2010, true));

        let mut refusal = CallAnswer::new(&events(), 503, "application/json");
        let heard: Vec<ServiceHeard> = (0..70).flat_map(|_| refusal.hear(&[b' '; 1000])).collect();
        assert_eq!(heard, [ServiceHeard::Lost]);
    }

    #[test]
    fn a_stream_that_breaks_the_wire_is_unreadable_and_what_came_before_stands() {
        let good = "id: 1\nevent: text\ndata: {\"delta\":\"One\"}\n\n";
        let broken = [
            "event: text\ndata: {\"delta\":\"Two\"}\n\n",
            "id: 0\nevent: text\ndata: {\"delta\":\"Two\"}\n\n",
            "id: 2\ndata: {\"delta\":\"Two\"}\n\n",
            "id: 2\nevent: sung\ndata: {\"delta\":\"Two\"}\n\n",
            "id: 2\nevent: text\ndata: {\"delta\":\"Two\n\n",
            "id: 2\nevent: text\ndata: {\"delta\":2}\n\n",
            "id: 2\nevent: text\ndata: {\"delta\":\"Two\",\"more\":1}\n\n",
            "id: 2\nevent: started\ndata: {\"callId\":\"another-call-of-22-char\",\"maxTokens\":1,\"served\":\"large\"}\n\n",
            "id: 2\nevent: toolCall\ndata: {\"id\":\"\",\"input\":{},\"name\":\"read\"}\n\n",
            "id: 2\nevent: toolCall\ndata: {\"id\":\"tool-1\",\"input\":{},\"name\":\"read it\"}\n\n",
            "id: 2\nevent: ended\ndata: {\"allowance\":null,\"charged\":null,\"message\":{\"carry\":\"\",\"parts\":[],\"role\":\"user\"},\"stop\":\"completed\"}\n\n",
            "id: 2\nevent: ended\ndata: {\"allowance\":null,\"charged\":\"01\",\"message\":{\"carry\":\"\",\"parts\":[],\"role\":\"assistant\"},\"stop\":\"completed\"}\n\n",
            "id: 2\nevent: ended\ndata: {\"allowance\":{},\"charged\":null,\"message\":{\"carry\":\"\",\"parts\":[],\"role\":\"assistant\"},\"stop\":\"completed\"}\n\n",
        ];

        for broken in broken {
            let heard = stream(&format!("{good}{broken}{good}"));
            assert_eq!(
                heard,
                [text(1, "One"), ServiceHeard::Unreadable],
                "{broken}"
            );
        }

        let kind = "text/event-stream";
        let letter = [good.as_bytes(), b"data: \xff\n"];
        let expected = [text(1, "One"), ServiceHeard::Unreadable];
        assert_eq!(heard(&events(), 200, kind, &letter).0, expected);
    }

    #[test]
    fn a_status_says_what_a_body_is_read_as() {
        let page = b"<html>Bad gateway</html>".as_slice();
        let told =
            |awaited: &Awaited, status: u16, kind: &str| heard(awaited, status, kind, &[page]).0;

        assert_eq!(told(&events(), 502, "text/html"), [ServiceHeard::Lost]);
        assert_eq!(
            told(&events(), 502, "application/json"),
            [ServiceHeard::Lost]
        );
        assert_eq!(told(&events(), 307, ""), [ServiceHeard::Lost]);
        assert_eq!(
            told(&events(), 200, "text/html"),
            [ServiceHeard::Unreadable]
        );
        assert_eq!(
            told(&events(), 204, "text/event-stream"),
            [ServiceHeard::Unreadable]
        );

        assert_eq!(
            heard(&Awaited::Kept, 204, "", &[]).0,
            [ServiceHeard::PictureKept]
        );
        assert_eq!(
            told(&Awaited::Kept, 200, "text/html"),
            [ServiceHeard::Unreadable]
        );
        assert_eq!(told(&Awaited::Kept, 502, "text/html"), [ServiceHeard::Lost]);
    }

    #[test]
    fn an_answer_prints_none_of_what_it_holds() {
        let mut answer = CallAnswer::new(&events(), 200, "text/event-stream");
        answer.hear(b"id: 1\ndata: Big task");

        assert_eq!(format!("{answer:?}"), "CallAnswer(over: false)");
        assert_eq!(format!("{:?}", events()), "Events(CallId)");
    }
}
