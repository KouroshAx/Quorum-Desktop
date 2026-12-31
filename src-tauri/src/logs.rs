//! A small in-memory log so problems can be read inside the app instead of a terminal.

use std::collections::VecDeque;
use std::fmt::{Debug, Write};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::{Context, SubscriberExt};
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::Layer;

const MAX_LINES: usize = 400;

static LOGS: OnceLock<Mutex<VecDeque<String>>> = OnceLock::new();

fn buffer() -> &'static Mutex<VecDeque<String>> {
    LOGS.get_or_init(|| Mutex::new(VecDeque::with_capacity(MAX_LINES)))
}

pub fn lines() -> Vec<String> {
    buffer().lock().map(|b| b.iter().cloned().collect()).unwrap_or_default()
}

pub fn clear() {
    if let Ok(mut b) = buffer().lock() {
        b.clear();
    }
}

struct Fields(String);

impl Visit for Fields {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        if field.name() == "message" {
            let _ = write!(self.0, "{value:?}");
        } else {
            let _ = write!(self.0, " {}={:?}", field.name(), value);
        }
    }
}

struct Capture;

impl<S: Subscriber> Layer<S> for Capture {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let meta = event.metadata();
        // Warnings and errors from anywhere, plus our own informational lines.
        let keep = *meta.level() <= Level::WARN || meta.target().starts_with("quorum");
        if !keep {
            return;
        }
        let mut fields = Fields(String::new());
        event.record(&mut fields);
        // Library chatter that says nothing useful and would bury everything else.
        if fields.0.contains("Sending audio while muted") || fields.0.contains("Unknown argument command=") {
            return;
        }
        let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() % 86400).unwrap_or(0);
        let line = format!(
            "{:02}:{:02}:{:02} {:<5} {}",
            secs / 3600,
            (secs / 60) % 60,
            secs % 60,
            meta.level(),
            fields.0
        );
        if let Ok(mut b) = buffer().lock() {
            if b.len() >= MAX_LINES {
                b.pop_front();
            }
            b.push_back(line);
        }
    }
}

pub fn init() {
    let _ = tracing_subscriber::registry().with(tracing_subscriber::fmt::layer()).with(Capture).try_init();
}
