//! Logging layer: one flat JSON object per line, in daily-rotated files written by a background
//! thread (non-blocking), plus human-readable output on stdout.
//!
//! Line format (Datadog reserved attributes; also parsed as-is by Loki, Elastic, Vector):
//! `{"timestamp", "level", "message", "logger.name", "service", "version", "env", ...fields}`
//! Event fields and the fields of every enclosing span are merged at the top level.

use serde_json::{Map, Value};
use std::fmt::Debug;
use std::io::Write;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Subscriber};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::{Context, SubscriberExt};
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer};

const SERVICE: &str = "chatice";

#[cfg(test)]
mod tests;

/// Installs the global subscriber. Keep the returned guard alive in `main` so buffered
/// lines are flushed on exit.
pub fn init(dir: &str, env: &str) -> WorkerGuard {
    let (writer, guard) = tracing_appender::non_blocking(appender(dir));
    tracing_subscriber::registry()
        .with(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .with(json_layer(writer, env))
        .with(tracing_subscriber::fmt::layer().compact())
        .init();
    guard
}

/// One file per day; files past a week are deleted when the appender starts and on each
/// daily rotation.
fn appender(dir: &str) -> RollingFileAppender {
    // The appender complains if the directory is missing.
    let _ = std::fs::create_dir_all(dir);
    RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix(SERVICE)
        .filename_suffix("jsonl")
        .max_log_files(7)
        .build(dir)
        .expect("cannot create the log directory")
}

/// The JSON file layer, generic over the writer so tests can capture it.
/// One INFO line per HTTP request and response (method, uri, status, latency).
pub fn http() -> tower_http::trace::TraceLayer<
    tower_http::classify::SharedClassifier<tower_http::classify::ServerErrorsAsFailures>,
> {
    use tower_http::trace::{DefaultOnRequest, DefaultOnResponse, TraceLayer};
    TraceLayer::new_for_http()
        .on_request(DefaultOnRequest::new().level(tracing::Level::INFO))
        .on_response(DefaultOnResponse::new().level(tracing::Level::INFO))
}

pub fn json_layer<S, W>(writer: W, env: &str) -> impl Layer<S>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    W: for<'w> MakeWriter<'w> + Send + Sync + 'static,
{
    JsonLayer {
        writer,
        env: env.to_string(),
    }
}

struct JsonLayer<W> {
    writer: W,
    env: String,
}

/// Fields recorded on a span, merged into every event inside it.
struct SpanFields(Map<String, Value>);

struct Fields<'a>(&'a mut Map<String, Value>);

impl Visit for Fields<'_> {
    fn record_str(&mut self, f: &Field, v: &str) {
        self.0.insert(f.name().into(), v.into());
    }
    fn record_i64(&mut self, f: &Field, v: i64) {
        self.0.insert(f.name().into(), v.into());
    }
    fn record_u64(&mut self, f: &Field, v: u64) {
        self.0.insert(f.name().into(), v.into());
    }
    fn record_f64(&mut self, f: &Field, v: f64) {
        self.0.insert(f.name().into(), v.into());
    }
    fn record_bool(&mut self, f: &Field, v: bool) {
        self.0.insert(f.name().into(), v.into());
    }
    fn record_debug(&mut self, f: &Field, v: &dyn Debug) {
        self.0.insert(f.name().into(), format!("{v:?}").into());
    }
}

impl<S, W> Layer<S> for JsonLayer<W>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    W: for<'w> MakeWriter<'w> + 'static,
{
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        let mut fields = Map::new();
        attrs.record(&mut Fields(&mut fields));
        if let Some(span) = ctx.span(id) {
            span.extensions_mut().insert(SpanFields(fields));
        }
    }

    fn on_record(&self, id: &Id, values: &Record<'_>, ctx: Context<'_, S>) {
        if let Some(span) = ctx.span(id)
            && let Some(SpanFields(fields)) = span.extensions_mut().get_mut::<SpanFields>()
        {
            values.record(&mut Fields(fields));
        }
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let mut line = Map::new();
        if let Some(scope) = ctx.event_scope(event) {
            for span in scope.from_root() {
                if let Some(SpanFields(fields)) = span.extensions().get::<SpanFields>() {
                    line.extend(fields.clone());
                }
            }
        }
        event.record(&mut Fields(&mut line));
        let meta = event.metadata();
        let timestamp = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        line.insert("timestamp".into(), timestamp.into());
        line.insert("level".into(), meta.level().as_str().into());
        line.insert("logger.name".into(), meta.target().into());
        line.insert("service".into(), SERVICE.into());
        line.insert("version".into(), env!("CARGO_PKG_VERSION").into());
        line.insert("env".into(), self.env.clone().into());
        let mut text = Value::Object(line).to_string();
        text.push('\n');
        // A failed log write must never take the app down.
        let _ = self.writer.make_writer().write_all(text.as_bytes());
    }
}

#[cfg(test)]
pub mod capture {
    //! Test helper: collects JSON log lines emitted on the current thread.

    use std::io::Write;
    use std::sync::{Arc, Mutex};
    use tracing::subscriber::DefaultGuard;
    use tracing_subscriber::layer::SubscriberExt;

    #[derive(Clone, Default)]
    pub struct Buf(Arc<Mutex<Vec<u8>>>);

    impl Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Buf {
        pub fn lines(&self) -> Vec<serde_json::Value> {
            let bytes = self.0.lock().unwrap().clone();
            String::from_utf8(bytes)
                .unwrap()
                .lines()
                .map(|l| serde_json::from_str(l).unwrap())
                .collect()
        }

        /// Lines whose `fields.message` equals `message`.
        pub fn events(&self, message: &str) -> Vec<serde_json::Value> {
            self.lines()
                .into_iter()
                .filter(|l| l["message"] == message)
                .collect()
        }
    }

    pub fn start() -> (DefaultGuard, Buf) {
        // tracing caches per-callsite interest globally. A callsite first hit by a parallel
        // test with no subscriber would be cached as disabled; a global no-op registry keeps
        // every callsite enabled so the thread-local capture below always sees events.
        static GLOBAL: std::sync::Once = std::sync::Once::new();
        GLOBAL.call_once(|| {
            let _ = tracing::subscriber::set_global_default(tracing_subscriber::registry());
        });
        let buf = Buf::default();
        let writer = buf.clone();
        let subscriber =
            tracing_subscriber::registry().with(super::json_layer(move || writer.clone(), "test"));
        (tracing::subscriber::set_default(subscriber), buf)
    }
}
