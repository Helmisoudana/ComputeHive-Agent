use super::tray_state::TrayState;

/// Entrées du menu, dans l'ordre, communes à Linux et Windows.
pub fn labels(state: &TrayState) -> [String; 6] {
    [
        format!("ComputeHive: {}", state.connection_label()),
        format!("CPU: {:.1}%", state.cpu_usage),
        format!("RAM: {} / {} MB", state.ram_used_mb(), state.ram_total_mb()),
        if state.gpu_available {
            format!("GPU: {:.1}%", state.gpu_usage)
        } else {
            "GPU: Not available".into()
        },
        format!("Active jobs: {}", state.active_jobs),
        format!("Server: {}", state.server_url),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_same_six_entries_as_on_linux() {
        let state = TrayState {
            connected: true,
            registered: true,
            cpu_usage: 12.34,
            ram_used: 2 * 1024 * 1024,
            ram_total: 8 * 1024 * 1024,
            active_jobs: 1,
            server_url: "http://serveur:9090".into(),
            ..Default::default()
        };
        assert_eq!(
            labels(&state),
            [
                "ComputeHive: Connected",
                "CPU: 12.3%",
                "RAM: 2 / 8 MB",
                "GPU: Not available",
                "Active jobs: 1",
                "Server: http://serveur:9090",
            ]
        );
    }
}
