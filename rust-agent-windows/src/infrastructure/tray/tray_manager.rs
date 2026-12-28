use crate::infrastructure::tray::{tray_menu, tray_state::TrayState};

use anyhow::{anyhow, Result};
use ksni::{menu::StandardItem, MenuItem, Tray, TrayMethods};

pub struct TrayHandle(ksni::Handle<ComputeHiveTray>);

impl TrayHandle {
    pub async fn start(state: TrayState) -> Result<Self> {
        let handle = ComputeHiveTray { state }
            .spawn()
            .await
            .map_err(|e| anyhow!("Impossible de démarrer la System Tray: {e}"))?;
        Ok(Self(handle))
    }

    /// `false` : le service s'est arrêté.
    pub async fn update(&self, state: TrayState) -> bool {
        self.0.update(|tray| tray.state = state).await.is_some()
    }
}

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
        tray_menu::labels(&self.state)
            .into_iter()
            .map(|label| {
                MenuItem::Standard(StandardItem {
                    label,
                    enabled: false,
                    ..Default::default()
                })
            })
            .collect()
    }
}
