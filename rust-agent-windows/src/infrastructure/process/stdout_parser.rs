//! Protocole stdout Python -> agent : PROGRESS / CHECKPOINT / DONE.
use crate::application::ports::ProcessEvent;
use std::collections::HashMap;

fn kv(s: &str) -> HashMap<&str, &str> {
    s.split_whitespace()
        .filter_map(|t| t.split_once('='))
        .collect()
}

pub fn parse_line(line: &str) -> Option<ProcessEvent> {
    let line = line.trim();
    if let Some(rest) = line.strip_prefix("PROGRESS ") {
        let m = kv(rest);
        return Some(ProcessEvent::Progress {
            epoch: m.get("epoch")?.parse().ok()?,
            total: m.get("total").and_then(|v| v.parse().ok()),
            loss: m.get("loss").and_then(|v| v.parse().ok()),
        });
    }
    if let Some(rest) = line.strip_prefix("CHECKPOINT ") {
        let m = kv(rest);
        return Some(ProcessEvent::Checkpoint {
            epoch: m.get("epoch")?.parse().ok()?,
            path: m.get("path")?.to_string(),
        });
    }
    if line == "DONE" || line.starts_with("DONE ") {
        let m = kv(line.trim_start_matches("DONE"));
        return Some(ProcessEvent::Done {
            accuracy: m.get("accuracy").and_then(|v| v.parse().ok()),
            result: m.get("result").map(|s| s.to_string()),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_contract_lines() {
        assert_eq!(
            parse_line("PROGRESS epoch=3 total=10 loss=1.5"),
            Some(ProcessEvent::Progress {
                epoch: 3,
                total: Some(10),
                loss: Some(1.5)
            })
        );
        assert_eq!(
            parse_line("CHECKPOINT epoch=4 path=checkpoints/e4.pth"),
            Some(ProcessEvent::Checkpoint {
                epoch: 4,
                path: "checkpoints/e4.pth".into()
            })
        );
        assert_eq!(
            parse_line("DONE accuracy=0.95"),
            Some(ProcessEvent::Done {
                accuracy: Some(0.95),
                result: None
            })
        );
        assert_eq!(
            parse_line("DONE accuracy=0.95 result=checkpoints/epoch_8.pth"),
            Some(ProcessEvent::Done {
                accuracy: Some(0.95),
                result: Some("checkpoints/epoch_8.pth".into())
            })
        );
    }

    #[test]
    fn ignores_noise_and_incomplete() {
        assert_eq!(parse_line("TRAINING_STARTED"), None);
        assert_eq!(parse_line("PROGRESS loss=1"), None);
        assert_eq!(parse_line("DONEX"), None);
    }
}
