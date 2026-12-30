//! Bounded thread-safe ring buffer for live console/terminal output streamed into the UI.

use chrono::Local;
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

const MAX_LOG_ENTRIES: usize = 2000;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    pub seq: u64,
    pub time: String,
    pub source: String,
    pub level: String,
    pub line: String,
}

#[derive(Default)]
struct Inner {
    next_seq: u64,
    entries: VecDeque<LogEntry>,
}

#[derive(Clone, Default)]
pub struct LogBuffer {
    inner: Arc<Mutex<Inner>>,
}

/// Strips ANSI CSI escape sequences (e.g. `\x1b[2m`, `\x1b[0;33m`) so Terminal logs render cleanly
/// without literal box glyphs in the WebView console drawer.
pub fn strip_ansi(input: &str) -> String {
    if !input.contains('\x1b') {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            if matches!(chars.peek(), Some('[')) {
                chars.next();
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            continue;
        }
        out.push(ch);
    }
    out
}

impl LogBuffer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&self, source: impl Into<String>, level: impl Into<String>, line: impl Into<String>) -> u64 {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.next_seq += 1;
        let seq = guard.next_seq;
        let clean_line = strip_ansi(&line.into());
        let entry = LogEntry {
            seq,
            time: Local::now().format("%H:%M:%S").to_string(),
            source: source.into(),
            level: level.into(),
            line: clean_line,
        };
        if guard.entries.len() >= MAX_LOG_ENTRIES {
            guard.entries.pop_front();
        }
        guard.entries.push_back(entry);
        seq
    }

    pub fn info(&self, source: &str, line: impl Into<String>) {
        self.push(source, "info", line);
    }

    pub fn warn(&self, source: &str, line: impl Into<String>) {
        self.push(source, "warn", line);
    }

    pub fn error(&self, source: &str, line: impl Into<String>) {
        self.push(source, "error", line);
    }

    pub fn since(&self, after_seq: u64) -> (u64, Vec<LogEntry>) {
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let items: Vec<LogEntry> = guard
            .entries
            .iter()
            .filter(|e| e.seq > after_seq)
            .cloned()
            .collect();
        (guard.next_seq, items)
    }

    pub fn latest_seq(&self) -> u64 {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).next_seq
    }

    pub fn clear(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_tracks_sequence_numbers_and_caps_capacity() {
        let buf = LogBuffer::new();
        assert_eq!(buf.latest_seq(), 0);

        let s1 = buf.push("server", "info", "started");
        let s2 = buf.push("build", "warn", "warning line");
        assert_eq!(s1, 1);
        assert_eq!(s2, 2);

        let (head, all) = buf.since(0);
        assert_eq!(head, 2);
        assert_eq!(all.len(), 2);

        let (head2, delta) = buf.since(1);
        assert_eq!(head2, 2);
        assert_eq!(delta.len(), 1);
        assert_eq!(delta[0].line, "warning line");

        for i in 0..2100 {
            buf.info("test", format!("line-{i}"));
        }
        let (_, remaining) = buf.since(0);
        assert_eq!(remaining.len(), MAX_LOG_ENTRIES);
        assert_eq!(remaining.last().unwrap().line, "line-2099");

        buf.clear();
        assert!(buf.since(0).1.is_empty());
    }

    #[test]
    fn strip_ansi_removes_csi_color_sequences_and_preserves_plain_text() {
        let raw = "\x1b[2m2026-12-30T00:00:00Z\x1b[0m \x1b[32mINFO\x1b[0m server ready";
        assert_eq!(strip_ansi(raw), "2026-12-30T00:00:00Z INFO server ready");
        assert_eq!(strip_ansi("plain text line"), "plain text line");

        let buf = LogBuffer::new();
        buf.info("server", "\x1b[33mWARN\x1b[0m test");
        assert_eq!(buf.since(0).1[0].line, "WARN test");
    }
}
