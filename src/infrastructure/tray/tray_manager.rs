use crate::infrastructure::tray::tray_state::TrayState;

use ksni::{menu::StandardItem, MenuItem, Tray};

#[derive(Clone, Default)]
pub struct ComputeHiveTray {
    pub state: TrayState,
}

impl Tray for ComputeHiveTray {
    fn id(&self) -> String {
        "computehive-agent".into()
    }

    fn title(&self) -> String {
        "ComputeHive Agent".into()
    }

    fn icon_name(&self) -> String {
        if self.state.registered {
            "network-server".into()
        } else if self.state.connected {
            "network-idle".into()
        } else {
            "network-offline".into()
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let state = &self.state;

        let mut items = Vec::new();

        items.push(MenuItem::Standard(StandardItem {
            label: format!("ComputeHive: {}", state.connection_label()),
            enabled: false,
            ..Default::default()
        }));

        items.push(MenuItem::Standard(StandardItem {
            label: format!("CPU: {:.1}%", state.cpu_usage),
            enabled: false,
            ..Default::default()
        }));

        items.push(MenuItem::Standard(StandardItem {
            label: format!("RAM: {} / {} MB", state.ram_used_mb(), state.ram_total_mb()),
            enabled: false,
            ..Default::default()
        }));

        let gpu_label = if state.gpu_available {
            format!("GPU: {:.1}%", state.gpu_usage)
        } else {
            "GPU: Not available".into()
        };

        items.push(MenuItem::Standard(StandardItem {
            label: gpu_label,
            enabled: false,
            ..Default::default()
        }));

        items.push(MenuItem::Standard(StandardItem {
            label: format!("Active jobs: {}", state.active_jobs),
            enabled: false,
            ..Default::default()
        }));

        items.push(MenuItem::Standard(StandardItem {
            label: format!("Server: {}", state.server_url),
            enabled: false,
            ..Default::default()
        }));

        items
    }
}
