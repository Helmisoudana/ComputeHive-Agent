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
            step: m.get("step")?.parse().ok()?,
            loss: m.get("loss").and_then(|v| v.parse().ok()),
        });
    }
    if let Some(rest) = line.strip_prefix("CHECKPOINT ") {
        let m = kv(rest);
        return Some(ProcessEvent::Checkpoint {
            epoch: m.get("epoch")?.parse().ok()?,
            step: m.get("step")?.parse().ok()?,
            path: m.get("path")?.to_string(),
        });
    }
    if line == "DONE" || line.starts_with("DONE ") {
        let m = kv(line.trim_start_matches("DONE"));
        return Some(ProcessEvent::Done {
            result: m.get("result").map(|s| s.to_string()),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_checkpoint_done() {
        assert_eq!(
            parse_line("PROGRESS epoch=1 step=50 loss=0.0196"),
            Some(ProcessEvent::Progress {
                epoch: 1,
                step: 50,
                loss: Some(0.0196)
            })
        );
        assert_eq!(
            parse_line("CHECKPOINT epoch=0 step=500 path=checkpoints/ckpt_500.json"),
            Some(ProcessEvent::Checkpoint {
                epoch: 0,
                step: 500,
                path: "checkpoints/ckpt_500.json".into()
            })
        );
        assert_eq!(
            parse_line("DONE accuracy=0.95 result=results/result.json"),
            Some(ProcessEvent::Done {
                result: Some("results/result.json".into())
            })
        );
        assert_eq!(
            parse_line("DONE"),
            Some(ProcessEvent::Done { result: None })
        );
    }

    #[test]
    fn ignores_noise_and_incomplete() {
        assert_eq!(parse_line("TRAINING_STARTED"), None);
        assert_eq!(parse_line("PROGRESS epoch=1"), None);
        assert_eq!(parse_line("DONEX"), None);
    }
}
