use std::collections::VecDeque;
use tokio::io::{AsyncBufRead, AsyncBufReadExt};

const MAX_BYTES: usize = 32 * 1024;
const MAX_LINE_CHARS: usize = 2000;

#[derive(Default)]
pub struct LogTail {
    lines: VecDeque<String>,
    bytes: usize,
}

impl LogTail {
    pub fn push(&mut self, line: &str) {
        let line = redact(line);
        self.bytes += line.len() + 1;
        self.lines.push_back(line);
        while self.bytes > MAX_BYTES {
            let Some(old) = self.lines.pop_front() else {
                break;
            };
            self.bytes -= old.len() + 1;
        }
    }

    pub fn last(&self, n: usize) -> String {
        let skip = self.lines.len().saturating_sub(n);
        self.lines
            .iter()
            .skip(skip)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn redact(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    if let Some(i) = lower.find("bearer ") {
        return format!("{}***", &line[..i + 7]);
    }
    for key in [
        "password",
        "passwd",
        "secret",
        "secret_key",
        "access_key",
        "token",
        "api_key",
        "apikey",
    ] {
        for (i, _) in lower.match_indices(key) {
            let rest = lower[i + key.len()..].trim_start_matches(['"', '\'', ' ']);
            if rest.starts_with(['=', ':']) {
                return format!("{}***", &line[..line.len() - rest.len() + 1]);
            }
        }
    }
    line.to_string()
}

/// Tolère les octets non UTF-8 (fréquents sous Windows) et les barres de progression (\r).
pub async fn next_line<R: AsyncBufRead + Unpin>(r: &mut R) -> Option<String> {
    let mut buf = Vec::new();
    if r.read_until(b'\n', &mut buf).await.ok()? == 0 {
        return None;
    }
    let text = String::from_utf8_lossy(&buf);
    let line = text
        .trim_end_matches(['\r', '\n'])
        .rsplit('\r')
        .next()
        .unwrap_or("");
    Some(line.chars().take(MAX_LINE_CHARS).collect())
}
