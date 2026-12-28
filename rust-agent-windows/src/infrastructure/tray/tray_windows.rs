//! Icône de la zone de notification Windows. L'icône et son menu appartiennent à un thread dédié,
//! car Windows leur envoie ses messages dans la file du thread qui les a créés.
use super::{tray_menu, tray_state::TrayState};
use anyhow::{anyhow, Context, Result};
use std::{
    sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender},
    time::Duration,
};
use tokio::sync::oneshot;
use tray_icon::{
    menu::{Menu, MenuItem},
    Icon, TrayIcon, TrayIconBuilder,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE,
};

const PUMP_INTERVAL: Duration = Duration::from_millis(50);
const ICON_SIZE: u32 = 32;

/// Le thread se termine, et l'icône disparaît, quand ce handle est libéré.
pub struct TrayHandle(Sender<TrayState>);

impl TrayHandle {
    pub async fn start(state: TrayState) -> Result<Self> {
        let (tx, rx) = channel();
        let (ready_tx, ready_rx) = oneshot::channel();
        std::thread::Builder::new()
            .name("system-tray".into())
            .spawn(move || match View::new(&state) {
                Ok(view) => {
                    let _ = ready_tx.send(Ok(()));
                    view.run(rx);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            })?;
        ready_rx
            .await
            .map_err(|_| anyhow!("le thread de la System Tray s'est arrêté"))?
            .context("Impossible de démarrer la System Tray")?;
        Ok(Self(tx))
    }

    /// `false` : le thread s'est arrêté.
    pub async fn update(&self, state: TrayState) -> bool {
        self.0.send(state).is_ok()
    }
}

struct View {
    tray: TrayIcon,
    items: Vec<MenuItem>,
}

impl View {
    fn new(state: &TrayState) -> Result<Self> {
        let menu = Menu::new();
        let mut items = Vec::new();
        for label in tray_menu::labels(state) {
            let item = MenuItem::new(label, false, None);
            menu.append(&item)?;
            items.push(item);
        }
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip(tooltip(state))
            .with_icon(icon(state)?)
            .build()?;
        Ok(Self { tray, items })
    }

    fn run(self, states: Receiver<TrayState>) {
        loop {
            pump_messages();
            match states.recv_timeout(PUMP_INTERVAL) {
                Ok(state) => self.show(&state),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn show(&self, state: &TrayState) {
        for (item, label) in self.items.iter().zip(tray_menu::labels(state)) {
            item.set_text(label);
        }
        let _ = self.tray.set_tooltip(Some(tooltip(state)));
        if let Ok(icon) = icon(state) {
            let _ = self.tray.set_icon(Some(icon));
        }
    }
}

fn pump_messages() {
    // SAFETY : `msg` est une structure C valide une fois à zéro, et ne sort pas de ce thread.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn tooltip(state: &TrayState) -> String {
    format!("ComputeHive Agent: {}", state.connection_label())
}

/// Disque vert (inscrit), orange (inscription en cours) ou gris (déconnecté).
fn icon(state: &TrayState) -> Result<Icon> {
    let color = if state.registered {
        [0x2e, 0xa0, 0x43]
    } else if state.connected {
        [0xe0, 0x8a, 0x00]
    } else {
        [0x80, 0x80, 0x80]
    };
    let center = (ICON_SIZE as f32 - 1.0) / 2.0;
    let radius = ICON_SIZE as f32 / 2.0 - 1.0;
    let mut rgba = Vec::with_capacity((ICON_SIZE * ICON_SIZE * 4) as usize);
    for y in 0..ICON_SIZE {
        for x in 0..ICON_SIZE {
            let distance = (x as f32 - center).hypot(y as f32 - center);
            let alpha = ((radius - distance + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
            rgba.extend_from_slice(&[color[0], color[1], color[2], alpha]);
        }
    }
    Ok(Icon::from_rgba(rgba, ICON_SIZE, ICON_SIZE)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "demande une session Windows interactive"]
    async fn icon_starts_and_accepts_updates() {
        let tray = TrayHandle::start(TrayState::default()).await.unwrap();
        for _ in 0..3 {
            let state = TrayState {
                registered: true,
                ..Default::default()
            };
            assert!(tray.update(state).await);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
}
