use ai_server::telemetry;
use sentry::integrations::tracing::LogLayer;
use serde_json::Value;
use std::{
    cell::RefCell,
    io,
    sync::{Arc, LazyLock, Mutex, Once},
};
use tracing::Metadata;
use tracing_subscriber::{
    filter::{LevelFilter, Targets, dynamic_filter_fn},
    fmt::MakeWriter,
    prelude::*,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    EveryLine,
    ServiceLines,
    ServiceLinesAndSentryLogs,
}

#[derive(Clone)]
pub struct Captured {
    text: Arc<Mutex<Vec<u8>>>,
    keep: Keep,
}

pub struct Capturing {
    previous: Option<Captured>,
}

struct Route;

struct Sink(Option<Arc<Mutex<Vec<u8>>>>);

thread_local! {
    static CURRENT: RefCell<Option<Captured>> = const { RefCell::new(None) };
}

static SERVICE: LazyLock<Targets> = LazyLock::new(|| {
    Targets::new()
        .with_default(LevelFilter::OFF)
        .with_targets(telemetry::SERVICE_CRATES.map(|name| (name, LevelFilter::TRACE)))
});

impl Captured {
    pub fn new(keep: Keep) -> Self {
        Self {
            text: Arc::default(),
            keep,
        }
    }

    pub fn start(&self) -> Capturing {
        static SUBSCRIBER: Once = Once::new();
        SUBSCRIBER.call_once(|| {
            tracing::subscriber::set_global_default(
                tracing_subscriber::registry()
                    .with(telemetry::json_lines(Route).with_filter(dynamic_filter_fn(
                        |metadata, _| Self::current(|captured| captured.keeps_line(metadata)),
                    )))
                    .with(
                        LogLayer::new().with_filter(dynamic_filter_fn(|metadata, _| {
                            Self::current(|captured| captured.sends_to_sentry(metadata))
                        })),
                    ),
            )
            .expect("the test binary's subscriber is installed once");
        });
        tracing::callsite::rebuild_interest_cache();
        Capturing {
            previous: CURRENT.replace(Some(self.clone())),
        }
    }

    pub fn during<T>(&self, run: impl FnOnce() -> T) -> T {
        let _capturing = self.start();
        run()
    }

    pub fn text(&self) -> String {
        String::from_utf8(self.text.lock().unwrap().clone()).unwrap()
    }

    pub fn lines(&self, operation: &str) -> Vec<Value> {
        self.text()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|line| line["operation"] == operation)
            .collect()
    }

    pub fn calls(&self, operation: &str) -> Vec<Value> {
        self.lines(operation)
            .into_iter()
            .map(|mut line| {
                let fields = line.as_object_mut().unwrap();
                fields.remove("timestamp");
                assert!(fields.remove("duration_ms").unwrap().is_u64());
                line
            })
            .collect()
    }

    fn current(read: impl FnOnce(&Captured) -> bool) -> bool {
        CURRENT
            .try_with(|current| current.borrow().as_ref().is_some_and(read))
            .unwrap_or(false)
    }

    fn keeps_line(&self, metadata: &Metadata<'_>) -> bool {
        self.keep == Keep::EveryLine || SERVICE.would_enable(metadata.target(), metadata.level())
    }

    fn sends_to_sentry(&self, metadata: &Metadata<'_>) -> bool {
        self.keep == Keep::ServiceLinesAndSentryLogs
            && SERVICE.would_enable(metadata.target(), metadata.level())
    }
}

impl Drop for Capturing {
    fn drop(&mut self) {
        CURRENT.set(self.previous.take());
    }
}

impl<'a> MakeWriter<'a> for Route {
    type Writer = Sink;

    fn make_writer(&'a self) -> Sink {
        Sink(
            CURRENT
                .try_with(|current| {
                    current
                        .borrow()
                        .as_ref()
                        .map(|captured| captured.text.clone())
                })
                .ok()
                .flatten(),
        )
    }
}

impl io::Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Some(text) = &self.0 {
            text.lock().unwrap().extend_from_slice(bytes);
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
