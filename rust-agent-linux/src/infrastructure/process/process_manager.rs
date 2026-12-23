/// Tue tout l'arbre de processus.
pub fn kill_tree(pid: u32) {
    #[cfg(unix)]
    {
        use nix::sys::signal::{kill, killpg, Signal};
        use nix::unistd::Pid;
        let p = Pid::from_raw(pid as i32);
        if killpg(p, Signal::SIGKILL).is_err() {
            let _ = kill(p, Signal::SIGKILL);
        }
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", pid.to_string().as_str(), "/T", "/F"])
            .output();
    }
}
