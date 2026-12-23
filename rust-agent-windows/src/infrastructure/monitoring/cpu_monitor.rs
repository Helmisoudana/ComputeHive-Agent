use crate::application::ports::MonitorPort;
use crate::domain::*;
use async_trait::async_trait;
use std::{path::Path, sync::Mutex, time::Duration};
use sysinfo::{Disks, System};
use tokio::process::Command;

pub struct SysMonitor {
    sys: Mutex<System>,
}

impl SysMonitor {
    pub fn new() -> Self {
        let mut s = System::new_all();
        s.refresh_all();
        Self { sys: Mutex::new(s) }
    }
}

struct GpuRow {
    index: u32,
    name: String,
    mem_total: u64,
    mem_used: u64,
    util: f32,
    temp: i32,
    driver: String,
}

async fn nvidia_smi() -> Vec<GpuRow> {
    let fut = Command::new("nvidia-smi")
        .args([
            "--query-gpu=index,name,memory.total,memory.used,utilization.gpu,temperature.gpu,driver_version",
            "--format=csv,noheader,nounits",
        ])
        .output();
    let out = tokio::time::timeout(Duration::from_secs(5), fut).await;
    let Ok(Ok(o)) = out else {
        return vec![];
    };
    if !o.status.success() {
        return vec![];
    }
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter_map(|l| {
            let p: Vec<&str> = l.split(',').map(|x| x.trim()).collect();
            if p.len() < 7 {
                return None;
            }
            Some(GpuRow {
                index: p[0].parse().ok()?,
                name: p[1].to_string(),
                mem_total: p[2].parse::<u64>().ok()? * 1024 * 1024,
                mem_used: p[3].parse::<u64>().ok()? * 1024 * 1024,
                util: p[4].parse().unwrap_or(0.0),
                temp: p[5].parse().unwrap_or(0),
                driver: p[6].to_string(),
            })
        })
        .collect()
}

#[async_trait]
impl MonitorPort for SysMonitor {
    async fn info(&self) -> MachineInfo {
        let (hostname, os, cpu_model, cpu_cores, total_ram) = {
            let mut s = self.sys.lock().unwrap();
            s.refresh_memory();
            (
                System::host_name().unwrap_or_default(),
                format!(
                    "{} {}",
                    System::name().unwrap_or_default(),
                    System::os_version().unwrap_or_default()
                ),
                s.cpus()
                    .first()
                    .map(|c| c.brand().to_string())
                    .unwrap_or_default(),
                s.cpus().len() as u32,
                s.total_memory(),
            )
        };
        let gpus = nvidia_smi()
            .await
            .into_iter()
            .map(|g| GpuInfo {
                index: g.index,
                name: g.name,
                memory_total_bytes: g.mem_total,
                driver_version: g.driver,
            })
            .collect();
        MachineInfo {
            hostname,
            os,
            cpu_model,
            cpu_cores,
            total_ram_bytes: total_ram,
            gpus,
        }
    }

    async fn telemetry(&self) -> Telemetry {
        let (cpu, used, avail) = {
            let mut s = self.sys.lock().unwrap();
            s.refresh_cpu_usage();
            s.refresh_memory();
            (s.global_cpu_usage(), s.used_memory(), s.available_memory())
        };
        let gpus = nvidia_smi().await;
        Telemetry {
            cpu_usage: cpu,
            ram_used: used,
            ram_available: avail,
            gpu_usage: gpus.iter().map(|g| g.util).collect(),
            gpu_mem_used: gpus.iter().map(|g| g.mem_used).collect(),
            gpu_temp: gpus.iter().map(|g| g.temp).collect(),
        }
    }

    fn free_disk_bytes(&self, path: &Path) -> u64 {
        let disks = Disks::new_with_refreshed_list();
        // Windows : canonicalize() renvoie "\\?\C:\...", qui ne correspond à aucun point de montage.
        let p = if cfg!(windows) {
            std::path::absolute(path)
        } else {
            std::fs::canonicalize(path)
        }
        .unwrap_or_else(|_| path.to_path_buf());
        disks
            .list()
            .iter()
            .filter(|d| p.starts_with(d.mount_point()))
            .max_by_key(|d| d.mount_point().as_os_str().len())
            .map(|d| d.available_space())
            .unwrap_or(u64::MAX)
    }

    fn process_matches(&self, pid: u32, needle: &str) -> bool {
        let s = System::new_all();
        match s.process(sysinfo::Pid::from_u32(pid)) {
            Some(p) => {
                p.cwd()
                    .map_or(false, |c| c.to_string_lossy().contains(needle))
                    || p.cmd().iter().any(|a| a.to_string_lossy().contains(needle))
            }
            None => false,
        }
    }
}
