use crate::{
    Service,
    admission::{self, ActiveCall, Admitted, AdmittedCall, Arrived},
    config::*,
    doors::{
        bearer,
        public::{authenticate_token, reject},
        query,
    },
    ledger::{database, dispatch, settle},
    pass::PassRefusal,
    results::ResultEntry,
    telemetry::{self, Failure, LedgerOperation, WentAway},
    wire::{AllowanceResponse, LiveStartedResponse, LiveTerminalResponse, LiveTranscriptResponse},
};
use ai_domain::*;
use ai_providers::{FailureKind, LiveEvent, LiveSession, ProviderFailure};
use ai_storage::{Cause, LedgerError};
use axum::{
    extract::{
        FromRequestParts, Path, Request, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::header,
    response::{IntoResponse, Response},
};
use futures_util::{
    SinkExt, StreamExt,
    stream::{SplitSink, SplitStream},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot};

const CALL_TRANSCRIPTION: &str = "call.transcription";
const CHECK_EVERY: Duration = Duration::from_millis(100);
const PROVIDER_CLOSE_WAIT: Duration = Duration::from_secs(2);

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase", deny_unknown_fields)]
enum Control {
    Context { keywords: Vec<String> },
    Commit,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum SessionEnd {
    Ended,
    Cut(StaticCode),
    Gone(WentAway),
    Failed(StaticCode),
}

impl SessionEnd {
    fn code(self) -> Option<StaticCode> {
        match self {
            Self::Ended => None,
            Self::Cut(code) | Self::Failed(code) => Some(code),
            Self::Gone(_) => Some(StaticCode::WentAway),
        }
    }
}

struct Turn {
    bytes: u64,
    text: String,
    final_text: Option<String>,
    committed: Option<Instant>,
}
struct Transcript {
    turns: Vec<Turn>,
    items: HashMap<String, usize>,
    commits: VecDeque<usize>,
    pending_commit: bool,
    bytes: u64,
    last_text_bytes: u64,
    failure_kind: Option<FailureKind>,
    key_account_fault: bool,
}

impl Transcript {
    fn new() -> Self {
        Self {
            turns: vec![Turn {
                bytes: 0,
                text: String::new(),
                final_text: None,
                committed: None,
            }],
            items: HashMap::new(),
            commits: VecDeque::new(),
            pending_commit: false,
            bytes: 0,
            last_text_bytes: 0,
            failure_kind: None,
            key_account_fault: false,
        }
    }
    fn seconds(&self) -> u64 {
        self.turns.iter().map(|turn| turn_seconds(turn.bytes)).sum()
    }
    fn candidate_seconds(&self, bytes: u64) -> u64 {
        let last = self.turns.last().unwrap().bytes;
        self.seconds() - turn_seconds(last) + turn_seconds(last + bytes)
    }
    fn text(&self) -> String {
        self.turns
            .iter()
            .map(|turn| turn.final_text.as_ref().unwrap_or(&turn.text).as_str())
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
    fn completed_turns(&self) -> u32 {
        self.turns.iter().filter(|turn| turn.bytes > 0).count() as u32
    }
    fn timed_out(&self) -> bool {
        self.turns.iter().any(|turn| {
            turn.final_text.is_none() && turn.committed.is_some_and(|at| at.elapsed() >= TURN_WAIT)
        })
    }
    fn outstanding(&self) -> bool {
        self.turns
            .iter()
            .any(|turn| turn.bytes > 0 && turn.final_text.is_none())
    }
    fn provider_error(&mut self, failure: ProviderFailure) -> StaticCode {
        self.failure_kind = Some(failure.kind);
        self.key_account_fault |= failure.key_account_fault;
        StaticCode::ProviderFailed
    }

    async fn forward(&mut self, provider: &mut LiveSession, pcm: &[u8]) -> Result<(), StaticCode> {
        self.bytes += pcm.len() as u64;
        self.turns.last_mut().unwrap().bytes += pcm.len() as u64;
        provider
            .send_audio(pcm)
            .await
            .map_err(|failure| self.provider_error(failure))
    }

    async fn commit(&mut self, provider: &mut LiveSession, force: bool) -> Result<(), StaticCode> {
        let index = self.turns.len() - 1;
        let bytes = self.turns[index].bytes;
        if bytes == 0 {
            return Ok(());
        }
        if !force && bytes < MIN_TURN {
            self.pending_commit = true;
            return Ok(());
        }
        provider
            .commit()
            .await
            .map_err(|failure| self.provider_error(failure))?;
        self.turns[index].committed = Some(Instant::now());
        self.commits.push_back(index);
        self.turns.push(Turn {
            bytes: 0,
            text: String::new(),
            final_text: None,
            committed: None,
        });
        self.pending_commit = false;
        Ok(())
    }
    fn event(&mut self, event: LiveEvent) -> Result<Option<LiveTranscriptResponse>, StaticCode> {
        match event {
            LiveEvent::Committed { item_id, .. } => {
                let index = self.commits.pop_front().ok_or(StaticCode::ProviderFailed)?;
                if self
                    .items
                    .get(&item_id)
                    .is_some_and(|known| *known != index)
                {
                    return Err(StaticCode::ProviderFailed);
                }
                self.items.insert(item_id, index);
                Ok(None)
            }
            LiveEvent::Text { item_id, delta } => {
                let next = self
                    .commits
                    .front()
                    .copied()
                    .unwrap_or(self.turns.len() - 1);
                if !self.items.contains_key(&item_id)
                    && self.items.values().any(|index| *index == next)
                {
                    return Err(StaticCode::ProviderFailed);
                }
                let index = *self.items.entry(item_id).or_insert(next);
                if self
                    .turns
                    .iter()
                    .map(|turn| turn.text.len() + turn.final_text.as_ref().map_or(0, String::len))
                    .sum::<usize>()
                    + delta.len()
                    > LINGER_PER_PRINCIPAL
                {
                    return Err(StaticCode::ProviderFailed);
                }
                self.turns[index].text.push_str(&delta);
                self.last_text_bytes = self.bytes;
                Ok(Some(LiveTranscriptResponse::text(index + 1, delta)))
            }
            LiveEvent::Completed { item_id, text } => {
                let index = *self.items.get(&item_id).ok_or(StaticCode::ProviderFailed)?;
                if self.turns[index].final_text.is_some() {
                    return Err(StaticCode::ProviderFailed);
                }
                if text.len() > LINGER_PER_PRINCIPAL
                    || self
                        .turns
                        .iter()
                        .map(|turn| {
                            turn.text.len() + turn.final_text.as_ref().map_or(0, String::len)
                        })
                        .sum::<usize>()
                        + text.len()
                        > LINGER_PER_PRINCIPAL
                {
                    return Err(StaticCode::ProviderFailed);
                }
                self.turns[index].text.clear();
                self.turns[index].final_text = Some(text.clone());
                self.last_text_bytes = self.bytes;
                Ok(Some(LiveTranscriptResponse::turn(index + 1, text)))
            }
            LiveEvent::Failed { failure, .. } => Err(self.provider_error(failure)),
            LiveEvent::Closed => Err(StaticCode::ProviderFailed),
        }
    }
}

fn frame(message: impl Serialize) -> Message {
    Message::Text(
        serde_json::to_string(&message)
            .expect("a live message is a JSON object with string keys")
            .into(),
    )
}

fn socket_error(error: axum::Error) -> SessionEnd {
    use tungstenite::{Error, error::ProtocolError};
    match error.into_inner().downcast::<Error>().map(|error| *error) {
        Ok(
            Error::Io(_)
            | Error::ConnectionClosed
            | Error::AlreadyClosed
            | Error::Protocol(ProtocolError::ResetWithoutClosingHandshake),
        ) => SessionEnd::Gone(WentAway::Closed),
        _ => SessionEnd::Failed(StaticCode::InvalidRequest),
    }
}

fn slice_refusal(error: LedgerError, call: i64, provider: Provider) -> SessionEnd {
    match error {
        LedgerError::Refused(
            code @ (StaticCode::FundingRequired | StaticCode::SubjectExhausted),
        ) => SessionEnd::Cut(code),
        LedgerError::Refused(StaticCode::Paused) => {
            telemetry::report_fuse(provider);
            SessionEnd::Cut(StaticCode::Paused)
        }
        LedgerError::Refused(code) => {
            telemetry::report_call_failure(LedgerOperation::ExtendLive, code.as_str(), None, call);
            SessionEnd::Failed(StaticCode::AccountingUnavailable)
        }
        LedgerError::Unavailable(cause) => {
            telemetry::report_call_failure(
                LedgerOperation::ExtendLive,
                StaticCode::AccountingUnavailable.as_str(),
                Some(cause.as_str()),
                call,
            );
            SessionEnd::Failed(StaticCode::AccountingUnavailable)
        }
    }
}

async fn write_while_active(
    service: &Service,
    deadline: tokio::time::Instant,
    write: impl std::future::Future<Output = Result<(), StaticCode>>,
) -> Result<(), SessionEnd> {
    tokio::select! {
        biased;
        _=service.drain.cancelled()=>Err(SessionEnd::Cut(StaticCode::Restarting)),
        _=tokio::time::sleep_until(deadline)=>Err(SessionEnd::Cut(StaticCode::SessionLimit)),
        result=write=>result.map_err(SessionEnd::Failed),
    }
}

fn still_answering(frame: Option<Result<Message, axum::Error>>, late_frames: &mut u64) -> bool {
    *late_frames += u64::from(matches!(
        frame,
        Some(Ok(Message::Binary(_) | Message::Text(_)))
    ));
    matches!(frame, Some(Ok(_)))
}

async fn hand_over(
    sender: &mpsc::Sender<Message>,
    gone: &mut oneshot::Receiver<WentAway>,
    message: Message,
    quiet_since: &mut Option<Instant>,
) -> Result<(), SessionEnd> {
    let from = Instant::now();
    if sender.send(message).await.is_err() {
        return Err(SessionEnd::Gone(
            gone.try_recv().unwrap_or(WentAway::Closed),
        ));
    }
    if let Some(since) = quiet_since {
        *since += from.elapsed();
    }
    Ok(())
}

pub async fn upgrade(
    State(service): State<Arc<Service>>,
    Path(id): Path<String>,
    request: Request,
) -> Response {
    let protocols = request
        .headers()
        .get_all(header::SEC_WEBSOCKET_PROTOCOL)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(',').map(str::trim))
        .collect::<Vec<_>>();
    let has_protocol = protocols
        .iter()
        .filter(|value| **value == "wm-live.v1")
        .count()
        == 1;
    let offered_passes = protocols
        .iter()
        .filter(|value| value.starts_with("wm-pass."))
        .copied()
        .collect::<Vec<_>>();
    let header_pass = match bearer(request.headers()) {
        Ok(token) => token,
        Err(refusal) => {
            service.refusal_counts.count(refusal, None);
            return refusal.into_response();
        }
    };
    if !has_protocol
        || offered_passes.len() > 1
        || (header_pass.is_some() && !offered_passes.is_empty())
        || protocols.len() > 1 + offered_passes.len()
    {
        service.refusal_counts.count(PassRefusal::Malformed, None);
        return PassRefusal::Malformed.into_response();
    }
    let token = header_pass.or(offered_passes.first().copied());
    let identity = match authenticate_token(&service, token) {
        Ok(identity) => identity,
        Err(refusal) => return refusal.into_response(),
    };
    let label = service
        .policy
        .tiers
        .label(&query(&request, "label").unwrap_or_default());
    let (mut parts, _) = request.into_parts();
    let socket = match WebSocketUpgrade::from_request_parts(&mut parts, &service).await {
        Ok(socket) => socket,
        Err(_) => {
            return reject(
                &service,
                &identity,
                StaticCode::InvalidRequest,
                CALL_TRANSCRIPTION,
            )
            .await;
        }
    };
    socket
        .protocols(["wm-live.v1"])
        .max_frame_size(MAX_AUDIO_FRAME)
        .max_message_size(MAX_AUDIO_FRAME)
        .on_upgrade(move |socket| session(service, identity, id, label, socket))
        .into_response()
}

async fn session(
    service: Arc<Service>,
    identity: Identity,
    id: String,
    label: String,
    mut socket: WebSocket,
) {
    let Some(AdmittedCall {
        call,
        active,
        entry,
        session: _session,
    }) = admit(&service, &identity, id, &label, &mut socket).await
    else {
        return;
    };
    let _producer = entry.producer();
    let Some(mut live) = open(service, identity, call, active, entry, &mut socket).await else {
        return;
    };
    let (sink, mut source) = socket.split();
    let (sender, mut gone, writer) = spawn_writer(sink);
    let end = live.run(&sender, &mut gone, &mut source).await;
    let (late_sender, late_receiver) = oneshot::channel::<u64>();
    let ending = async move {
        let end = live.close(end, &sender).await;
        live.finish(end, late_receiver, &sender).await;
        drop(sender);
    };
    let late_frames = discard_late_frames(&mut source, ending, writer).await;
    let _ = late_sender.send(late_frames);
}

fn spawn_writer(
    mut sink: SplitSink<WebSocket, Message>,
) -> (
    mpsc::Sender<Message>,
    oneshot::Receiver<WentAway>,
    tokio::task::JoinHandle<()>,
) {
    let (sender, mut receiver) = mpsc::channel::<Message>(LIVE_QUEUE);
    let (writer_gone, gone) = oneshot::channel::<WentAway>();
    let writer = tokio::spawn(async move {
        while let Some(message) = receiver.recv().await {
            match tokio::time::timeout(LIVE_WRITE_DEADLINE, sink.send(message)).await {
                Ok(Ok(())) => {}
                Ok(Err(_)) => {
                    let _ = writer_gone.send(WentAway::Closed);
                    break;
                }
                Err(_) => {
                    let _ = writer_gone.send(WentAway::Unread);
                    break;
                }
            }
        }
        drop(receiver);
        let _ = tokio::time::timeout(LIVE_WRITE_DEADLINE, sink.close()).await;
    });
    (sender, gone, writer)
}

async fn discard_late_frames(
    source: &mut SplitStream<WebSocket>,
    ending: impl Future<Output = ()>,
    mut writer: tokio::task::JoinHandle<()>,
) -> u64 {
    let mut late_frames = 0u64;
    let mut answering = true;
    let mut ending = std::pin::pin!(ending);
    loop {
        tokio::select! {
            biased;
            () = &mut ending => break,
            frame = source.next(), if answering => {
                answering = still_answering(frame, &mut late_frames);
            }
        }
    }
    let mut written = false;
    let closing = tokio::time::sleep(LIVE_LATE_WINDOW);
    tokio::pin!(closing);
    while !written || answering {
        tokio::select! {
            _ = &mut writer, if !written => written = true,
            frame = source.next(), if answering => {
                answering = still_answering(frame, &mut late_frames);
            }
            () = &mut closing => break,
        }
    }
    late_frames
}

async fn admit(
    service: &Arc<Service>,
    identity: &Identity,
    id: String,
    label: &str,
    socket: &mut WebSocket,
) -> Option<AdmittedCall> {
    let started = Instant::now();
    let admission = async {
        let candidate =
            match admission::arrive(service, identity, id, Capability::Transcription).await? {
                Arrived::New(candidate) => candidate,
                Arrived::Repeat(_) => return Err(StaticCode::Conflict),
            };
        let route = service.policy.tiers.transcription.route();
        admission::fuse(service, route.provider).await?;
        if service.live.is_none() {
            return Err(StaticCode::ProviderUnavailable);
        }
        match admission::admit(
            service,
            candidate,
            label.to_owned(),
            ModelClass::Small,
            route,
            Reservation::Transcription,
        )
        .await?
        {
            Admitted::New(admitted) => Ok(admitted),
            Admitted::Repeat(_) => Err(StaticCode::Conflict),
        }
    }
    .await;
    let code = match admission {
        Ok(admitted) => return Some(admitted),
        Err(code) => code,
    };
    let counted = service.refusal_counts.count_code(code);
    let allowance = if code.answers_allowance() {
        database(
            LedgerOperation::Allowance,
            service.ledger.allowance(identity, service.now()),
        )
        .await
        .ok()
    } else {
        None
    };
    if !counted {
        tracing::info!(
            operation = CALL_TRANSCRIPTION,
            product = "ai",
            door = "public",
            code = code.wire().as_str(),
            reason = code.reason(),
            ceiling = code.ceiling(),
            client = identity.client.as_str(),
            tier = allowance.as_ref().map(|value| value.tier.as_str()),
            label,
            environment = service.config.environment.label(),
            duration_ms = started.elapsed().as_millis() as u64,
            "refused"
        );
    }
    let message = LiveTerminalResponse::failed(
        code.wire(),
        String::new(),
        0,
        None,
        allowance.as_ref().and_then(AllowanceResponse::new),
    );
    let _ = tokio::time::timeout(LIVE_WRITE_DEADLINE, socket.send(frame(&message))).await;
    let _ = tokio::time::timeout(LIVE_WRITE_DEADLINE, socket.close()).await;
    None
}

async fn open(
    service: Arc<Service>,
    identity: Identity,
    call: Call,
    active: ActiveCall,
    entry: Arc<ResultEntry>,
    socket: &mut WebSocket,
) -> Option<Live> {
    let dispatched = Instant::now();
    if let Err(code) = dispatch(&service, call.id).await {
        service.refusal_counts.count_code(code);
        let charged = settle(
            service.clone(),
            call.clone(),
            Settlement {
                charge: Charge::Unconsumed,
                stop: None,
                code: Some(code.wire()),
                provider_request_id: None,
            },
            active,
            telemetry::CallSignal::new(CALL_TRANSCRIPTION, dispatched),
        )
        .await;
        let message = LiveTerminalResponse::failed(code.wire(), String::new(), 0, charged, None);
        service.results.push(&entry, message.kind(), &message, true);
        let _ = tokio::time::timeout(LIVE_WRITE_DEADLINE, socket.send(frame(&message))).await;
        return None;
    }
    let provider = match service.live.as_ref().unwrap().open().await {
        Ok(provider) => provider,
        Err(failure) => {
            service.provider_health.observe(
                call.route.provider,
                Some(StaticCode::ProviderUnavailable),
                service.now(),
            );
            let signal = telemetry::CallSignal {
                operation: CALL_TRANSCRIPTION,
                started: dispatched,
                http_status: failure.http_status,
                failure_kind: Some(failure.kind),
                refusal: failure.refusal,
                tool_fault: None,
                stream_fault: None,
                usage: None,
                went_away: None,
                late_frames: None,
                count_door: None,
            };
            if failure.key_account_fault {
                telemetry::report_failure(
                    Failure::ProviderTranscription,
                    "provider_credentials",
                    None,
                );
            }
            let charged = settle(
                service.clone(),
                call.clone(),
                Settlement {
                    charge: Charge::Unconsumed,
                    stop: None,
                    code: Some(StaticCode::ProviderUnavailable),
                    provider_request_id: failure.request_id,
                },
                active,
                signal,
            )
            .await;
            let allowance = database(
                LedgerOperation::Allowance,
                service.ledger.allowance(&identity, service.now()),
            )
            .await
            .ok()
            .and_then(|value| AllowanceResponse::new(&value));
            let message = LiveTerminalResponse::failed(
                StaticCode::ProviderUnavailable,
                String::new(),
                0,
                charged,
                allowance,
            );
            service.results.push(&entry, message.kind(), &message, true);
            let _ = tokio::time::timeout(LIVE_WRITE_DEADLINE, socket.send(frame(&message))).await;
            return None;
        }
    };
    let streaming = Instant::now();
    Some(Live {
        provider_request_id: provider.request_id.clone(),
        deadline: tokio::time::Instant::now() + MAX_SESSION,
        service,
        identity,
        call,
        active,
        entry,
        provider,
        transcript: Transcript::new(),
        dispatched,
        streaming,
        last_audio: streaming,
        quiet_since: None,
    })
}

struct Live {
    service: Arc<Service>,
    identity: Identity,
    call: Call,
    active: ActiveCall,
    entry: Arc<ResultEntry>,
    provider: LiveSession,
    provider_request_id: Option<String>,
    transcript: Transcript,
    dispatched: Instant,
    streaming: Instant,
    deadline: tokio::time::Instant,
    last_audio: Instant,
    quiet_since: Option<Instant>,
}

impl Live {
    async fn run(
        &mut self,
        sender: &mpsc::Sender<Message>,
        gone: &mut oneshot::Receiver<WentAway>,
        source: &mut SplitStream<WebSocket>,
    ) -> SessionEnd {
        let remaining = database(
            LedgerOperation::Allowance,
            self.service
                .ledger
                .allowance(&self.identity, self.service.now()),
        )
        .await
        .ok()
        .and_then(|allowance| {
            self.service
                .policy
                .prices
                .model(self.call.route.provider, &self.call.route.model)
                .ok()
                .and_then(|price| {
                    price
                        .audio_seconds(allowance.remaining.saturating_add(self.call.reservation))
                        .ok()
                })
        })
        .unwrap_or(LIVE_SLICE);
        let _ = sender
            .send(frame(LiveStartedResponse::new(&self.call, remaining)))
            .await;
        let mut tick = tokio::time::interval(CHECK_EVERY);
        let mut last_sent = self.streaming;
        let mut ping: Option<Instant> = None;
        loop {
            tokio::select! {
                _ = self.service.drain.cancelled() => break SessionEnd::Cut(StaticCode::Restarting),
                how = &mut *gone => break SessionEnd::Gone(how.unwrap_or(WentAway::Closed)),
                _ = tick.tick() => {
                    if self.streaming.elapsed() >= MAX_SESSION {
                        break SessionEnd::Cut(StaticCode::SessionLimit);
                    }
                    if self.last_audio.elapsed() >= LIVE_IDLE
                        || self.transcript.bytes.saturating_sub(self.transcript.last_text_bytes)
                            >= LIVE_SILENT * AUDIO_BYTES_PER_SECOND
                    {
                        break SessionEnd::Cut(StaticCode::Idle);
                    }
                    if self.transcript.timed_out() {
                        self.transcript.failure_kind = Some(FailureKind::Timeout);
                        break SessionEnd::Failed(StaticCode::ProviderFailed);
                    }
                    if ping.is_some_and(|at| at.elapsed() >= LIVE_PONG) {
                        break SessionEnd::Gone(WentAway::Unanswered);
                    }
                    if self.quiet_since.is_some_and(|at| at.elapsed() >= LIVE_QUIET) {
                        break SessionEnd::Gone(WentAway::Quiet);
                    }
                    if last_sent.elapsed() >= HEARTBEAT && ping.is_none() {
                        let ping_frame = Message::Ping(Vec::new().into());
                        if let Err(stopped) =
                            hand_over(sender, gone, ping_frame, &mut self.quiet_since).await
                        {
                            break stopped;
                        }
                        ping = Some(Instant::now());
                        last_sent = Instant::now();
                    }
                },
                event = self.provider.next_event() => {
                    let heard = event
                        .map_err(|failure| self.transcript.provider_error(failure))
                        .and_then(|event| self.transcript.event(event));
                    match heard {
                        Ok(Some(message)) => {
                            let message = frame(message);
                            if let Err(stopped) =
                                hand_over(sender, gone, message, &mut self.quiet_since).await
                            {
                                break stopped;
                            }
                            last_sent = Instant::now();
                        }
                        Ok(None) => {}
                        Err(code) => break SessionEnd::Failed(code),
                    }
                },
                frame = source.next() => match frame {
                    Some(Ok(Message::Binary(bytes))) => {
                        if let Err(stopped) = self.forward(&bytes).await {
                            break stopped;
                        }
                    }
                    Some(Ok(Message::Text(text))) => {
                        if let Err(stopped) = self.control(&text).await {
                            break stopped;
                        }
                    }
                    Some(Ok(Message::Pong(_))) => ping = None,
                    Some(Ok(Message::Close(_))) | None => break SessionEnd::Gone(WentAway::Closed),
                    Some(Ok(Message::Ping(_))) => {}
                    Some(Err(error)) => break socket_error(error),
                },
            }
        }
    }

    async fn forward(&mut self, bytes: &[u8]) -> Result<(), SessionEnd> {
        if bytes.is_empty() || !bytes.len().is_multiple_of(2) || bytes.len() > MAX_AUDIO_FRAME {
            return Err(SessionEnd::Failed(StaticCode::InvalidRequest));
        }
        self.last_audio = Instant::now();
        let duration = Duration::from_nanos(
            (self.transcript.bytes + bytes.len() as u64).saturating_mul(1_000_000_000)
                / AUDIO_BYTES_PER_SECOND,
        );
        if duration > self.streaming.elapsed() + Duration::from_secs(LIVE_BURST) {
            let wait =
                duration.saturating_sub(self.streaming.elapsed() + Duration::from_secs(LIVE_BURST));
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = self.service.drain.cancelled() => {
                    return Err(SessionEnd::Cut(StaticCode::Restarting));
                }
            }
        }
        let mut offset = 0;
        while offset < bytes.len() {
            let room = (MAX_TURN - self.transcript.turns.last().unwrap().bytes) as usize;
            let length = (bytes.len() - offset).min(room);
            if self.transcript.candidate_seconds(length as u64) > self.call.reserved_seconds() {
                let progress = LiveProgress {
                    slice: self.call.slices + 1,
                    audio_bytes: self.transcript.bytes,
                    audio_seconds: self.transcript.seconds(),
                    turns: self.transcript.completed_turns(),
                };
                let extended = tokio::time::timeout(
                    LIVE_EXTEND,
                    self.service
                        .ledger
                        .extend_live(self.call.id, progress, self.service.now()),
                )
                .await
                .unwrap_or(Err(Cause::Deadline.into()));
                self.call = extended.map_err(|error| {
                    slice_refusal(error, self.call.id, self.call.route.provider)
                })?;
            }
            write_while_active(
                &self.service,
                self.deadline,
                self.transcript
                    .forward(&mut self.provider, &bytes[offset..offset + length]),
            )
            .await?;
            offset += length;
            let turn = self.transcript.turns.last().unwrap().bytes;
            if turn == MAX_TURN || (self.transcript.pending_commit && turn >= MIN_TURN) {
                write_while_active(
                    &self.service,
                    self.deadline,
                    self.transcript.commit(&mut self.provider, false),
                )
                .await?;
            }
        }
        self.quiet_since = Some(Instant::now());
        Ok(())
    }

    async fn control(&mut self, text: &str) -> Result<(), SessionEnd> {
        let control = serde_json::from_str::<Control>(text)
            .map_err(|_| SessionEnd::Failed(StaticCode::InvalidRequest))?;
        match control {
            Control::Context { keywords } => {
                if self.transcript.bytes != 0
                    || keywords.len() > CONTEXT_KEYWORDS_MAX
                    || keywords
                        .iter()
                        .any(|word| word.is_empty() || word.len() > CONTEXT_KEYWORD_BYTES_MAX)
                {
                    return Err(SessionEnd::Failed(StaticCode::InvalidRequest));
                }
                let (provider, transcript) = (&mut self.provider, &mut self.transcript);
                let context = async move {
                    provider
                        .context(&keywords)
                        .await
                        .map_err(|failure| transcript.provider_error(failure))
                };
                write_while_active(&self.service, self.deadline, context).await?;
            }
            Control::Commit => {
                write_while_active(
                    &self.service,
                    self.deadline,
                    self.transcript.commit(&mut self.provider, false),
                )
                .await?;
            }
            Control::End => return Err(SessionEnd::Ended),
        }
        self.quiet_since = self.quiet_since.map(|_| Instant::now());
        Ok(())
    }

    async fn close(&mut self, mut end: SessionEnd, sender: &mpsc::Sender<Message>) -> SessionEnd {
        if !self.provider.is_closed()
            && self
                .transcript
                .commit(&mut self.provider, true)
                .await
                .is_err()
            && !matches!(end, SessionEnd::Failed(_))
        {
            end = SessionEnd::Failed(StaticCode::ProviderFailed);
        }
        let close_start = Instant::now();
        while !self.provider.is_closed()
            && self.transcript.outstanding()
            && close_start.elapsed() < LIVE_CLOSE_WAIT
        {
            match tokio::time::timeout(
                LIVE_CLOSE_WAIT.saturating_sub(close_start.elapsed()),
                self.provider.next_event(),
            )
            .await
            {
                Ok(Ok(event)) => match self.transcript.event(event) {
                    Ok(Some(message)) => {
                        let _ = sender.send(frame(message)).await;
                    }
                    Ok(None) => {}
                    Err(_) => {
                        end = SessionEnd::Failed(StaticCode::ProviderFailed);
                        break;
                    }
                },
                Ok(Err(failure)) => {
                    self.transcript.provider_error(failure);
                    end = SessionEnd::Failed(StaticCode::ProviderFailed);
                    break;
                }
                Err(_) => break,
            }
        }
        let _ = tokio::time::timeout(PROVIDER_CLOSE_WAIT, self.provider.close()).await;
        end
    }

    async fn finish(
        self,
        end: SessionEnd,
        late_frames: oneshot::Receiver<u64>,
        sender: &mpsc::Sender<Message>,
    ) {
        let code = end.code();
        self.service
            .provider_health
            .observe(self.call.route.provider, code, self.service.now());
        let stop = if code.is_none() {
            Stop::Completed
        } else {
            Stop::Cut
        };
        if self.transcript.key_account_fault {
            telemetry::report_failure(Failure::ProviderTranscription, "provider_credentials", None);
        }
        let charged = settle(
            self.service.clone(),
            self.call.clone(),
            Settlement {
                charge: Charge::Audio {
                    bytes: self.transcript.bytes,
                    seconds: self.transcript.seconds(),
                    turns: self.transcript.completed_turns(),
                },
                stop: Some(stop),
                code,
                provider_request_id: self.provider_request_id,
            },
            self.active,
            telemetry::CallSignal {
                operation: CALL_TRANSCRIPTION,
                started: self.dispatched,
                http_status: Some(101),
                failure_kind: self.transcript.failure_kind.or_else(|| {
                    (code == Some(StaticCode::ProviderFailed)).then_some(FailureKind::Protocol)
                }),
                refusal: None,
                tool_fault: None,
                stream_fault: None,
                usage: None,
                went_away: match end {
                    SessionEnd::Gone(how) => Some(how),
                    _ => None,
                },
                late_frames: (end == SessionEnd::Gone(WentAway::Quiet)).then_some(late_frames),
                count_door: None,
            },
        )
        .await;
        let allowance = database(
            LedgerOperation::Allowance,
            self.service
                .ledger
                .allowance(&self.identity, self.service.now()),
        )
        .await
        .ok()
        .and_then(|value| AllowanceResponse::new(&value));
        let message = match end {
            SessionEnd::Failed(code) => LiveTerminalResponse::failed(
                code,
                self.transcript.text(),
                self.transcript.seconds(),
                charged,
                allowance,
            ),
            _ => LiveTerminalResponse::ended(
                stop,
                code,
                self.transcript.text(),
                self.transcript.seconds(),
                charged,
                allowance,
            ),
        };
        self.service
            .results
            .push(&self.entry, message.kind(), &message, true);
        let _ = sender.send(frame(&message)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::Warning;
    use serde_json::{Value, json};
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn audio_timeout_counts_the_attempted_frame_and_drops_provider_socket() {
        use ai_providers::{LiveClient, LiveConfig, Secret};
        use tokio_tungstenite::tungstenite::Message as ProviderMessage;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let release = CancellationToken::new();
        let provider_release = release.clone();
        let task = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(socket).await.unwrap();
            let config: Value =
                serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap())
                    .unwrap();
            socket
                .send(ProviderMessage::Text(
                    json!({"type":"session.updated","session":config["session"]})
                        .to_string()
                        .into(),
                ))
                .await
                .unwrap();
            provider_release.cancelled().await;
        });
        let client = LiveClient::new(LiveConfig {
            url: format!("ws://{address}/realtime?intent=transcription"),
            key: Secret::new("fixture".to_owned()),
            model: "gpt-live-transcribe".to_owned(),
            delay: "low".to_owned(),
        })
        .unwrap();
        let mut provider = client.open().await.unwrap();
        let mut transcript = Transcript::new();
        let frame = vec![0; MAX_AUDIO_FRAME];
        let mut successful = 0;
        tokio::time::timeout(Duration::from_secs(15), async {
            while transcript.forward(&mut provider, &frame).await.is_ok() {
                successful += 1;
            }
        })
        .await
        .expect("stalled audio send exceeded its client deadline");
        assert_eq!(transcript.bytes, (successful + 1) * MAX_AUDIO_FRAME as u64);
        assert_eq!(transcript.turns[0].bytes, transcript.bytes);
        assert_eq!(
            transcript.seconds(),
            transcript.bytes.div_ceil(AUDIO_BYTES_PER_SECOND)
        );
        assert!(provider.is_closed());
        release.cancel();
        task.await.unwrap();
    }

    #[test]
    fn a_socket_that_drops_is_the_caller_going_away_and_a_frame_it_breaks_is_a_defect() {
        use tungstenite::{
            Error,
            error::{CapacityError, ProtocolError},
        };
        assert_eq!(
            [
                Error::Io(std::io::ErrorKind::ConnectionReset.into()),
                Error::Protocol(ProtocolError::ResetWithoutClosingHandshake),
                Error::ConnectionClosed,
                Error::Capacity(CapacityError::MessageTooLong {
                    size: MAX_AUDIO_FRAME + 2,
                    max_size: MAX_AUDIO_FRAME,
                }),
                Error::Protocol(ProtocolError::UnmaskedFrameFromClient),
                Error::Utf8(String::new()),
            ]
            .map(|error| socket_error(axum::Error::new(error))),
            [
                SessionEnd::Gone(WentAway::Closed),
                SessionEnd::Gone(WentAway::Closed),
                SessionEnd::Gone(WentAway::Closed),
                SessionEnd::Failed(StaticCode::InvalidRequest),
                SessionEnd::Failed(StaticCode::InvalidRequest),
                SessionEnd::Failed(StaticCode::InvalidRequest),
            ]
        );
    }

    #[test]
    fn a_slice_the_checks_refuse_cuts_the_session_and_any_other_refusal_fails_it_and_names_the_call_and_cause()
     {
        let mut ends = Vec::new();
        let events = sentry::test::with_captured_events(|| {
            ends = [
                LedgerError::Refused(StaticCode::FundingRequired),
                LedgerError::Refused(StaticCode::SubjectExhausted),
                LedgerError::Refused(StaticCode::Paused),
                LedgerError::Unavailable(Cause::Connection),
                LedgerError::Unavailable(Cause::Connection),
                LedgerError::Unavailable(Cause::Deadline),
                LedgerError::Refused(StaticCode::Conflict),
                LedgerError::Refused(StaticCode::Conflict),
                LedgerError::Refused(StaticCode::InvalidRequest),
                LedgerError::Refused(StaticCode::CallUnknown),
            ]
            .map(|error| slice_refusal(error, 42, Provider::OpenAi))
            .to_vec();
        });
        assert_eq!(
            ends,
            [
                SessionEnd::Cut(StaticCode::FundingRequired),
                SessionEnd::Cut(StaticCode::SubjectExhausted),
                SessionEnd::Cut(StaticCode::Paused),
                SessionEnd::Failed(StaticCode::AccountingUnavailable),
                SessionEnd::Failed(StaticCode::AccountingUnavailable),
                SessionEnd::Failed(StaticCode::AccountingUnavailable),
                SessionEnd::Failed(StaticCode::AccountingUnavailable),
                SessionEnd::Failed(StaticCode::AccountingUnavailable),
                SessionEnd::Failed(StaticCode::AccountingUnavailable),
                SessionEnd::Failed(StaticCode::AccountingUnavailable),
            ]
        );
        let call = |code: &str, cause: Option<&str>| {
            (
                Some(LedgerOperation::ExtendLive.as_str().to_owned()),
                sentry::Level::Error,
                [
                    ("code".to_owned(), code.to_owned()),
                    ("id".to_owned(), "42".to_owned()),
                    (
                        "operation".to_owned(),
                        LedgerOperation::ExtendLive.as_str().to_owned(),
                    ),
                ]
                .into_iter()
                .chain(cause.map(|cause| ("cause".to_owned(), cause.to_owned())))
                .collect::<std::collections::BTreeMap<_, _>>(),
            )
        };
        assert_eq!(
            events
                .iter()
                .map(|event| (
                    event.message.clone(),
                    event.level,
                    event
                        .tags
                        .iter()
                        .map(|(key, value)| (key.clone(), value.clone()))
                        .collect::<std::collections::BTreeMap<_, _>>()
                ))
                .collect::<Vec<_>>(),
            vec![
                (
                    Some(Warning::ProviderFuse.as_str().to_owned()),
                    sentry::Level::Warning,
                    std::collections::BTreeMap::from([(
                        "provider".to_owned(),
                        "openai".to_owned()
                    )])
                ),
                call("accounting_unavailable", Some("connection")),
                call("accounting_unavailable", Some("deadline")),
                call("conflict", None),
                call("invalid_request", None),
                call("call_unknown", None),
            ]
        );
    }

    #[test]
    fn slice_ceiling_counts_each_turn_rounding_before_forward() {
        let mut transcript = Transcript::new();
        transcript.turns.clear();
        for _ in 0..30 {
            transcript.turns.push(Turn {
                bytes: 48_002,
                text: String::new(),
                final_text: None,
                committed: Some(Instant::now()),
            });
        }
        transcript.turns.push(Turn {
            bytes: 0,
            text: String::new(),
            final_text: None,
            committed: None,
        });
        assert_eq!(transcript.seconds(), 60);
        assert_eq!(transcript.candidate_seconds(2), 61);
        assert_eq!(transcript.completed_turns(), 30);
    }

    #[test]
    fn final_transcript_keeps_commit_order_when_finals_arrive_out_of_order() {
        let mut transcript = Transcript::new();
        transcript.turns = vec![
            Turn {
                bytes: 48_000,
                text: String::new(),
                final_text: None,
                committed: Some(Instant::now()),
            },
            Turn {
                bytes: 48_000,
                text: String::new(),
                final_text: None,
                committed: Some(Instant::now()),
            },
            Turn {
                bytes: 0,
                text: String::new(),
                final_text: None,
                committed: None,
            },
        ];
        transcript.commits = VecDeque::from([0, 1]);
        transcript
            .event(LiveEvent::Committed {
                item_id: "first".to_owned(),
                previous_item_id: None,
            })
            .unwrap();
        transcript
            .event(LiveEvent::Committed {
                item_id: "second".to_owned(),
                previous_item_id: Some("first".to_owned()),
            })
            .unwrap();
        assert_eq!(
            transcript
                .event(LiveEvent::Completed {
                    item_id: "second".to_owned(),
                    text: "world".to_owned()
                })
                .unwrap()
                .map(|message| serde_json::to_value(message).unwrap()),
            Some(json!({"type":"turn","turn":2,"text":"world"}))
        );
        assert_eq!(
            transcript
                .event(LiveEvent::Text {
                    item_id: "first".to_owned(),
                    delta: "Hello".to_owned()
                })
                .unwrap()
                .map(|message| serde_json::to_value(message).unwrap()),
            Some(json!({"type":"text","turn":1,"delta":"Hello"}))
        );
        assert_eq!(transcript.text(), "Hello world");
        assert_eq!(transcript.seconds(), 2);
    }
}
