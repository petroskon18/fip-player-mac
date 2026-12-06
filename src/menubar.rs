//! Menu bar ("tray") icon, its right-click menu, and Dock-icon visibility.

use std::sync::mpsc::{channel, Receiver};

use ab_glyph::{Font, FontRef, PxScale, point};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::stations::STATIONS;

pub enum Action {
    /// Left click on the icon; `anchor` is the icon's bottom-centre in physical pixels.
    TogglePopup { anchor: (f64, f64) },
    PlayPause,
    Next,
    Previous,
    Station(usize),
    ShowWindow,
    LeaveMenuBar,
    Quit,
}

pub struct MenuBar {
    _tray: TrayIcon,
    now_item: MenuItem,
    play_item: MenuItem,
    station_items: Vec<CheckMenuItem>,
    last_now: String,
    last_playing: Option<bool>,
    last_station: Option<usize>,
}

/// Forward tray + menu events into one channel and wake the UI. Call once.
pub fn install_handlers(ctx: eframe::egui::Context) -> Receiver<Action> {
    let (tx, rx) = channel();
    let tx2 = tx.clone();
    let ctx2 = ctx.clone();
    TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
        if std::env::var_os("FIP_DEBUG").is_some() { eprintln!("[fip] tray event {ev:?}"); }
        if let TrayIconEvent::Click { rect, button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
            let anchor = (
                rect.position.x + rect.size.width as f64 / 2.0,
                rect.position.y + rect.size.height as f64,
            );
            let _ = tx.send(Action::TogglePopup { anchor });
            ctx.request_repaint();
        }
    }));
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |ev: MenuEvent| {
        let id = ev.id.0.as_str();
        let action = match id {
            "play" => Some(Action::PlayPause),
            "next" => Some(Action::Next),
            "prev" => Some(Action::Previous),
            "show" => Some(Action::ShowWindow),
            "leave" => Some(Action::LeaveMenuBar),
            "quit" => Some(Action::Quit),
            s => s.strip_prefix("st-").and_then(|n| n.parse().ok()).map(Action::Station),
        };
        if let Some(a) = action {
            let _ = tx2.send(a);
            ctx2.request_repaint();
        }
    })));
    rx
}

impl MenuBar {
    pub fn new() -> Option<Self> {
        let menu = Menu::new();
        let now_item = MenuItem::with_id("now", "fiπ", false, None);
        let play_item = MenuItem::with_id("play", "Play", true, None);
        let next = MenuItem::with_id("next", "Next Station", true, None);
        let prev = MenuItem::with_id("prev", "Previous Station", true, None);
        let stations = Submenu::new("Stations", true);
        let station_items: Vec<CheckMenuItem> = STATIONS
            .iter()
            .enumerate()
            .map(|(i, s)| CheckMenuItem::with_id(format!("st-{i}"), s.full_name(), true, false, None))
            .collect();
        for it in &station_items {
            stations.append(it).ok()?;
        }
        let show = MenuItem::with_id("show", "Open fiπ Window", true, None);
        let leave = MenuItem::with_id("leave", "Show in Dock Instead", true, None);
        let quit = MenuItem::with_id("quit", "Quit fiπ", true, None);
        menu.append_items(&[
            &now_item,
            &PredefinedMenuItem::separator(),
            &play_item,
            &next,
            &prev,
            &stations,
            &PredefinedMenuItem::separator(),
            &show,
            &leave,
            &PredefinedMenuItem::separator(),
            &quit,
        ])
        .ok()?;

        let tray = TrayIconBuilder::new()
            .with_icon_templated(pi_icon())
            .with_tooltip("fiπ")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .ok()?;
        Some(Self {
            _tray: tray,
            now_item,
            play_item,
            station_items,
            last_now: String::new(),
            last_playing: None,
            last_station: None,
        })
    }

    pub fn sync(&mut self, now: &str, playing: bool, station: usize) {
        if now != self.last_now {
            self.now_item.set_text(now);
            self.last_now = now.to_string();
        }
        if self.last_playing != Some(playing) {
            self.play_item.set_text(if playing { "Pause" } else { "Play" });
            self.last_playing = Some(playing);
        }
        if self.last_station != Some(station) {
            for (i, it) in self.station_items.iter().enumerate() {
                it.set_checked(i == station);
            }
            self.last_station = Some(station);
        }
    }
}

/// 36×36 template image of "π" (macOS tints template icons for light/dark menu bars).
fn pi_icon() -> Icon {
    let n = 36u32;
    let mut rgba = vec![0u8; (n * n * 4) as usize];
    if let Ok(data) = std::fs::read("/System/Library/Fonts/HelveticaNeue.ttc") {
        if let Ok(font) = FontRef::try_from_slice_and_index(&data, 1) {
            let g = font.glyph_id('\u{3c0}').with_scale_and_position(PxScale::from(36.0), point(0.0, 0.0));
            if let Some(o) = font.outline_glyph(g) {
                let b = o.px_bounds();
                let ox = ((n as f32 - (b.max.x - b.min.x)) / 2.0).round() as i32;
                let oy = ((n as f32 - (b.max.y - b.min.y)) / 2.0).round() as i32;
                o.draw(|x, y, c| {
                    let (px, py) = (ox + x as i32, oy + y as i32);
                    if px >= 0 && py >= 0 && (px as u32) < n && (py as u32) < n {
                        let i = ((py as u32 * n + px as u32) * 4) as usize;
                        rgba[i + 3] = (c * 255.0) as u8;
                    }
                });
            }
        }
    }
    Icon::from_rgba(rgba, n, n).expect("icon")
}

/// Show or hide the app's Dock icon (and app switcher entry).
pub fn set_dock_visible(visible: bool) {
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
    let Some(mtm) = objc2::MainThreadMarker::new() else { return };
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(if visible {
        NSApplicationActivationPolicy::Regular
    } else {
        NSApplicationActivationPolicy::Accessory
    });
}

/// Bring the app to the front (needed for an accessory app's windows to take focus).
pub fn activate_app() {
    use objc2_app_kit::NSApplication;
    let Some(mtm) = objc2::MainThreadMarker::new() else { return };
    #[allow(deprecated)]
    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
}
