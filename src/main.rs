#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod menubar;
mod meta;
mod stations;

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Key, Layout,
    Margin, Pos2, Rect, RichText, Sense, Shape, Stroke, Vec2,
};
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, PlatformConfig};

use audio::{Audio, Status};
use meta::{MetaStore, NowPlaying};
use stations::{cover_url, Station, STATIONS};

// Palette — dark, with a hot-pink accent.
const BG: Color32 = Color32::from_rgb(0x10, 0x10, 0x13);
const SURFACE: Color32 = Color32::from_rgb(0x1c, 0x1c, 0x21);
const SURFACE_HI: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x31);
const TEXT: Color32 = Color32::from_rgb(0xf4, 0xf4, 0xf6);
const DIM: Color32 = Color32::from_rgb(0x9c, 0x9c, 0xa6);
const FAINT: Color32 = Color32::from_rgb(0x63, 0x63, 0x6c);
const ACCENT: Color32 = Color32::from_rgb(0xff, 0x2e, 0x8a);

fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}
fn medium() -> FontFamily {
    FontFamily::Name("medium".into())
}

struct App {
    audio: Option<Audio>,
    audio_err: Option<String>,
    meta: MetaStore,
    wake: Sender<u32>,
    station: usize,
    playing: bool,
    volume: f32,
    media: Option<MediaControls>,
    media_rx: Receiver<MediaControlEvent>,
    last_media_title: String,
    last_media_playing: Option<bool>,
    // Menu bar mode
    menubar_mode: bool,
    tray: Option<menubar::MenuBar>,
    mb_rx: Receiver<menubar::Action>,
    popup: Option<Pos2>,
    popup_had_focus: bool,
    popup_closed_at: f64,
    main_visible: bool,
    quitting: bool,
}

const POPUP_SIZE: Vec2 = Vec2::new(360.0, 124.0);

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Saved {
    station: u32,
    volume: f32,
    #[serde(default)]
    menubar: bool,
}

fn read_saved() -> Saved {
    std::fs::read_to_string(state_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Saved { station: 709, volume: 0.8, menubar: false })
}

fn state_path() -> std::path::PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    std::path::Path::new(&home).join("Library/Application Support/FIP Player/state.json")
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        setup_style(&cc.egui_ctx);

        let saved = read_saved();
        let station = STATIONS.iter().position(|s| s.id == saved.station).unwrap_or(1);

        let meta: MetaStore = Default::default();
        let (wake, wake_rx) = channel();
        meta::spawn_poller(meta.clone(), wake_rx, cc.egui_ctx.clone());

        let (audio, audio_err) = match Audio::new() {
            Ok(mut a) => {
                a.set_volume(saved.volume);
                (Some(a), None)
            }
            Err(e) => (None, Some(format!("No audio output: {e}"))),
        };

        // macOS Now Playing / media keys
        let (media_tx, media_rx) = channel();
        let media = MediaControls::new(PlatformConfig {
            display_name: "fiπ",
            dbus_name: "fip_player",
            hwnd: None,
        })
        .ok()
        .and_then(|mut m| {
            let ctx = cc.egui_ctx.clone();
            m.attach(move |ev| {
                let _ = media_tx.send(ev);
                ctx.request_repaint();
            })
            .ok()?;
            Some(m)
        });

        let mb_rx = menubar::install_handlers(cc.egui_ctx.clone());
        let tray = if saved.menubar { menubar::MenuBar::new() } else { None };
        if saved.menubar {
            menubar::set_dock_visible(false);
        }

        Self {
            menubar_mode: saved.menubar,
            tray,
            mb_rx,
            popup: std::env::var_os("FIP_DEBUG_POPUP").map(|_| Pos2::new(800.0, 30.0)),
            popup_had_focus: false,
            popup_closed_at: -1.0,
            main_visible: !saved.menubar,
            quitting: false,
            audio,
            audio_err,
            meta,
            wake,
            station,
            playing: false,
            volume: saved.volume,
            media,
            media_rx,
            last_media_title: String::new(),
            last_media_playing: None,
        }
    }

    fn st(&self) -> Station {
        STATIONS[self.station]
    }

    fn persist(&self) {
        let p = state_path();
        let _ = std::fs::create_dir_all(p.parent().unwrap());
        let _ = std::fs::write(
            p,
            serde_json::to_string(&Saved { station: self.st().id, volume: self.volume, menubar: self.menubar_mode })
                .unwrap(),
        );
    }

    fn play(&mut self, ctx: &egui::Context) {
        let st = self.st();
        // (Re)open the audio output if it failed at launch or the device changed.
        if self.audio.is_none() {
            match Audio::new() {
                Ok(mut a) => {
                    a.set_volume(self.volume);
                    self.audio = Some(a);
                    self.audio_err = None;
                }
                Err(e) => {
                    self.audio_err = Some(format!("No audio output: {e}"));
                    return;
                }
            }
        }
        if let Some(a) = &mut self.audio {
            a.play(st.stream_url(true), Some(st.stream_url(false)), ctx.clone());
            self.playing = true;
        }
    }

    fn pause(&mut self) {
        if let Some(mut a) = self.audio.take() {
            a.stop(); // release the output device; it is reopened on the next play
        }
        self.playing = false;
    }

    fn toggle(&mut self, ctx: &egui::Context) {
        if self.playing { self.pause() } else { self.play(ctx) }
    }

    fn select(&mut self, idx: usize, ctx: &egui::Context) {
        self.station = idx;
        let _ = self.wake.send(self.st().id);
        if self.playing {
            self.play(ctx);
        }
        self.persist();
    }

    fn step(&mut self, dir: i32, ctx: &egui::Context) {
        let n = STATIONS.len() as i32;
        self.select(((self.station as i32 + dir).rem_euclid(n)) as usize, ctx);
    }

    fn set_menubar_mode(&mut self, on: bool, ctx: &egui::Context) {
        self.menubar_mode = on;
        if on {
            if self.tray.is_none() {
                self.tray = menubar::MenuBar::new();
            }
            menubar::set_dock_visible(false);
            // keep the window on screen; the Dock icon going away can unfocus it
            menubar::activate_app();
        } else {
            self.tray = None;
            self.popup = None;
            menubar::set_dock_visible(true);
            self.show_main(ctx);
        }
        self.persist();
    }

    fn show_main(&mut self, ctx: &egui::Context) {
        self.main_visible = true;
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
        menubar::activate_app();
    }

    fn hide_main(&mut self, ctx: &egui::Context) {
        self.main_visible = false;
        ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Visible(false));
    }

    fn handle_menubar_actions(&mut self, ctx: &egui::Context) {
        while let Ok(a) = self.mb_rx.try_recv() {
            match a {
                menubar::Action::TogglePopup { anchor } => {
                    let now = ctx.input(|i| i.time);
                    dbg_log(&format!("toggle popup anchor={anchor:?} open={} t={now}", self.popup.is_some()));
                    if self.popup.is_some() {
                        self.popup = None;
                        self.popup_closed_at = now;
                    } else if now - self.popup_closed_at > 0.35 {
                        let ppp = ctx.input(|i| i.viewport().native_pixels_per_point).unwrap_or(2.0) as f64;
                        let x = anchor.0 / ppp - POPUP_SIZE.x as f64 / 2.0;
                        let y = anchor.1 / ppp + 6.0;
                        self.popup = Some(Pos2::new(x.max(4.0) as f32, y as f32));
                        self.popup_had_focus = false;
                        menubar::activate_app();
                    }
                }
                menubar::Action::PlayPause => self.toggle(ctx),
                menubar::Action::Next => self.step(1, ctx),
                menubar::Action::Previous => self.step(-1, ctx),
                menubar::Action::Station(i) => {
                    if i != self.station {
                        self.select(i, ctx);
                    }
                    if !self.playing {
                        self.play(ctx);
                    }
                }
                menubar::Action::ShowWindow => self.show_main(ctx),
                menubar::Action::LeaveMenuBar => self.set_menubar_mode(false, ctx),
                menubar::Action::Quit => {
                    self.quitting = true;
                    ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn mini_player(&mut self, ctx: &egui::Context, np: Option<&NowPlaying>, status: &Status) {
        let Some(pos) = self.popup else { return };
        let st = self.st();
        let vid = egui::ViewportId::from_hash_of("fip-mini-player");
        let builder = egui::ViewportBuilder::default()
            .with_title("fiπ")
            .with_inner_size(POPUP_SIZE)
            .with_position(pos)
            .with_decorations(false)
            .with_resizable(false)
            .with_always_on_top()
            .with_taskbar(false);
        let mut close = false;
        let mut open_main = false;
        ctx.show_viewport_immediate(vid, builder, |ui, _class| {
            let focused = ui.input(|i| i.viewport().focused);
            dbg_log(&format!("popup frame focused={focused:?} had={}", self.popup_had_focus));
            if focused == Some(true) {
                self.popup_had_focus = true;
            } else if self.popup_had_focus && focused == Some(false) && std::env::var_os("FIP_DEBUG_POPUP").is_none() {
                close = true;
            }
            if !self.popup_had_focus {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
            }
            if ui.input(|i| i.key_pressed(Key::Escape) || i.viewport().close_requested()) {
                close = true;
            }
            if ui.input(|i| i.key_pressed(Key::Space)) {
                self.toggle(ui.ctx());
            }

            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(BG).inner_margin(12).stroke(Stroke::new(1.0, SURFACE_HI)))
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        let side = 100.0;
                        match np.and_then(|n| n.now.cover.clone()) {
                            Some(c) => {
                                ui.add(
                                    egui::Image::new(cover_url(&c, 400))
                                        .fit_to_exact_size(Vec2::splat(side))
                                        .corner_radius(8)
                                        .show_loading_spinner(false)
                                        .bg_fill(SURFACE),
                                );
                            }
                            None => placeholder_cover(ui, Vec2::splat(side), &st, 13.0),
                        }
                        ui.add_space(12.0);
                        let w = ui.available_width();
                        ui.vertical(|ui| {
                            ui.set_width(w);
                            ui.horizontal(|ui| {
                                let live = matches!(status, Status::Playing);
                                ui.label(
                                    RichText::new(if live { format!("LIVE · {}", st.full_name()) } else { st.full_name() })
                                        .font(FontId::new(10.5, bold()))
                                        .color(if live { ACCENT } else { DIM }),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let (r, resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
                                    expand_icon(ui.painter(), r.center(), if resp.hovered() { TEXT } else { FAINT });
                                    if resp.on_hover_text("Open fiπ window").clicked() {
                                        open_main = true;
                                    }
                                });
                            });
                            let (title, artist) = np
                                .map(|n| (n.now.title.clone(), n.now.artist.clone()))
                                .unwrap_or_else(|| ("Loading…".into(), String::new()));
                            ui.add(egui::Label::new(RichText::new(title).font(FontId::new(16.0, bold())).color(TEXT)).truncate());
                            ui.add(egui::Label::new(RichText::new(artist).font(FontId::new(13.0, medium())).color(DIM)).truncate());
                            ui.add_space(4.0);

                            let (row, _) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::hover());
                            let prev_c = row.left_center() + Vec2::new(14.0, 0.0);
                            let play_c = prev_c + Vec2::new(38.0, 0.0);
                            let next_c = play_c + Vec2::new(38.0, 0.0);
                            let play = ui.interact(Rect::from_center_size(play_c, Vec2::splat(38.0)), ui.scope_id().with("mplay"), Sense::click());
                            let prev = ui.interact(Rect::from_center_size(prev_c, Vec2::splat(30.0)), ui.scope_id().with("mprev"), Sense::click());
                            let next = ui.interact(Rect::from_center_size(next_c, Vec2::splat(30.0)), ui.scope_id().with("mnext"), Sense::click());
                            let p = ui.painter();
                            p.circle_filled(play_c, 19.0, ACCENT);
                            match status {
                                Status::Connecting if self.playing => spinner(p, play_c, 7.0, ui.input(|i| i.time)),
                                _ if self.playing => pause_icon_small(p, play_c),
                                _ => play_icon_small(p, play_c),
                            }
                            skip_icon_small(p, prev_c, -1.0, if prev.hovered() { TEXT } else { DIM });
                            skip_icon_small(p, next_c, 1.0, if next.hovered() { TEXT } else { DIM });
                            let ctx2 = ui.ctx().clone();
                            if play.clicked() { self.toggle(&ctx2) }
                            if prev.clicked() { self.step(-1, &ctx2) }
                            if next.clicked() { self.step(1, &ctx2) }

                            // volume, right of the controls
                            let vol_left = next_c.x + 28.0;
                            let vrect = Rect::from_min_max(Pos2::new(vol_left, row.center().y - 9.0), Pos2::new(row.right(), row.center().y + 9.0));
                            if vrect.width() > 50.0 {
                                let mut vui = ui.new_child(egui::UiBuilder::new().max_rect(vrect).layout(Layout::left_to_right(Align::Center)));
                                vui.spacing_mut().slider_width = vrect.width() - 4.0;
                                let resp = vui.add(egui::Slider::new(&mut self.volume, 0.0..=1.0).show_value(false).trailing_fill(true));
                                if resp.changed() {
                                    if let Some(a) = &mut self.audio { a.set_volume(self.volume) }
                                }
                                if resp.drag_stopped() { self.persist() }
                            }
                        });
                    });
                });
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        });
        if open_main {
            close = true;
            self.show_main(ctx);
        }
        if close {
            dbg_log("popup closed");
            self.popup = None;
            self.popup_closed_at = ctx.input(|i| i.time);
        }
    }

    fn status(&self) -> Status {
        self.audio.as_ref().map(|a| a.status.lock().unwrap().clone()).unwrap_or(Status::Stopped)
    }

    fn sync_media(&mut self, np: &Option<NowPlaying>) {
        let Some(m) = &mut self.media else { return };
        let st = STATIONS[self.station];
        if let Some(np) = np {
            let key = format!("{}|{}|{}", st.id, np.now.title, np.now.artist);
            if key != self.last_media_title {
                let cover = np.now.cover.as_deref().map(|c| cover_url(c, 600));
                let album = if np.now.album.is_empty() { st.full_name() } else { np.now.album.clone() };
                let _ = m.set_metadata(MediaMetadata {
                    title: Some(&np.now.title),
                    artist: Some(&np.now.artist),
                    album: Some(&album),
                    cover_url: cover.as_deref(),
                    duration: None,
                });
                self.last_media_title = key;
            }
        }
        if self.last_media_playing != Some(self.playing) {
            let _ = m.set_playback(if self.playing {
                MediaPlayback::Playing { progress: None }
            } else {
                MediaPlayback::Paused { progress: None }
            });
            self.last_media_playing = Some(self.playing);
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // With the main window hidden (menu bar mode) eframe skips the ui pass;
        // ask for it so the tray menu, media keys and mini player keep working.
        if !self.main_visible {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        self.handle_menubar_actions(&ctx);

        // In menu bar mode, closing the window just hides it.
        if ctx.input(|i| i.viewport().close_requested()) && self.menubar_mode && !self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.hide_main(&ctx);
        }

        // Media keys / Control Center
        while let Ok(ev) = self.media_rx.try_recv() {
            match ev {
                MediaControlEvent::Play => self.play(&ctx),
                MediaControlEvent::Pause | MediaControlEvent::Stop => self.pause(),
                MediaControlEvent::Toggle => self.toggle(&ctx),
                MediaControlEvent::Next => self.step(1, &ctx),
                MediaControlEvent::Previous => self.step(-1, &ctx),
                _ => {}
            }
        }

        // Keyboard shortcuts (main window only)
        let (space, left, right, up, down) = if !self.main_visible || self.popup.is_some() { (false, false, false, false, false) } else { ui.input(|i| {
            (
                i.key_pressed(Key::Space),
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowRight),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
            )
        }) };
        if space { self.toggle(&ctx) }
        if left { self.step(-1, &ctx) }
        if right { self.step(1, &ctx) }
        if up || down {
            self.volume = (self.volume + if up { 0.05 } else { -0.05 }).clamp(0.0, 1.0);
            if let Some(a) = &mut self.audio { a.set_volume(self.volume) }
            self.persist();
        }

        let st = self.st();
        let np = self.meta.lock().unwrap().get(&st.id).cloned();
        let status = self.status();
        if matches!(status, Status::Error(_)) && self.playing {
            self.playing = false;
        }
        self.sync_media(&np);
        if let Some(t) = &mut self.tray {
            let now = match &np {
                Some(n) if !n.now.artist.is_empty() => format!("{} — {}", n.now.title, n.now.artist),
                Some(n) => n.now.title.clone(),
                None => st.full_name(),
            };
            let now: String = if now.chars().count() > 60 { now.chars().take(59).collect::<String>() + "…" } else { now };
            t.sync(&now, self.playing, self.station);
        }

        self.mini_player(&ctx, np.as_ref(), &status);

        if !self.main_visible {
            // eframe shows the root window after its first frame; keep it hidden.
            if ctx.input(|i| i.viewport().visible()) != Some(false) {
                ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Visible(false));
            }
            ctx.request_repaint_after(Duration::from_secs(1));
            return;
        }

        let title_bar = format!(
            "{}{}",
            np.as_ref().map(|n| format!("{} — ", n.now.title)).unwrap_or_default(),
            st.full_name()
        );
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title_bar));

        // Title bar is transparent and merged with the content: make the top strip draggable.
        let full = ui.max_rect();
        let drag_bar = Rect::from_min_size(full.min, Vec2::new(full.width(), 34.0));
        let bar = ui.interact(drag_bar, ui.scope_id().with("titlebar-drag"), Sense::click_and_drag());
        if bar.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }
        if bar.double_clicked() {
            let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(BG).inner_margin(Margin { left: 32, right: 32, top: 40, bottom: 20 }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                    self.now_playing(ui, &st, np.as_ref(), &status);
                    ui.add_space(34.0);
                    self.station_grid(ui);
                });
            });

        // App name, centred in the (transparent) title bar: "fi" white, "π" pink.
        {
            use egui::text::{LayoutJob, TextFormat};
            let mut job = LayoutJob::default();
            let font = FontId::new(15.0, bold());
            job.append("fi", 0.0, TextFormat { font_id: font.clone(), color: TEXT, ..Default::default() });
            job.append("π", 0.0, TextFormat { font_id: font, color: ACCENT, ..Default::default() });
            let galley = ui.painter().layout_job(job);
            let pos = drag_bar.center() - galley.size() / 2.0 + Vec2::new(0.0, 2.0);
            ui.painter().galley(pos, galley, TEXT);
        }

        // Menu bar mode toggle, right side of the title bar
        {
            let r = Rect::from_center_size(drag_bar.right_center() - Vec2::new(30.0, -2.0), Vec2::new(28.0, 22.0));
            let resp = ui.interact(r, ui.scope_id().with("menubar-toggle"), Sense::click());
            let col = if self.menubar_mode { ACCENT } else if resp.hovered() { TEXT } else { FAINT };
            if resp.hovered() {
                ui.painter().rect_filled(r, 6.0, SURFACE);
            }
            menubar_icon(ui.painter(), r.center(), col);
            let tip = if self.menubar_mode { "Menu bar mode is on — click to show in the Dock again" } else { "Move to the menu bar (hides the Dock icon)" };
            if resp.on_hover_text(tip).clicked() {
                let on = !self.menubar_mode;
                self.set_menubar_mode(on, &ctx);
            }
        }

        // tick the progress bar
        ctx.request_repaint_after(Duration::from_secs(1));
    }
}

impl App {
    fn now_playing(&mut self, ui: &mut egui::Ui, st: &Station, np: Option<&NowPlaying>, status: &Status) {
        let ctx = ui.ctx().clone();
        let w = ui.available_width();
        let cover_side = (w * 0.34).clamp(200.0, 320.0);

        ui.horizontal_top(|ui| {
            // Cover
            let size = Vec2::splat(cover_side);
            match np.and_then(|n| n.now.cover.clone()) {
                Some(c) => {
                    ui.add(
                        egui::Image::new(cover_url(&c, 600))
                            .fit_to_exact_size(size)
                            .corner_radius(CornerRadius::same(14))
                            .show_loading_spinner(false)
                            .bg_fill(SURFACE),
                    );
                }
                None => placeholder_cover(ui, size, st, 26.0),
            }
            ui.add_space(28.0);

            // Info column
            let col_w = ui.available_width();
            ui.vertical(|ui| {
                ui.set_width(col_w);
                ui.set_min_height(cover_side);

                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                    let live = matches!(status, Status::Playing);
                    let pulse = if live { 0.55 + 0.45 * (ui.input(|i| i.time) * 3.0).sin().abs() as f32 } else { 1.0 };
                    ui.painter().circle_filled(r.center(), 4.0, if live { ACCENT.gamma_multiply(pulse) } else { FAINT });
                    ui.label(RichText::new(if live { "LIVE" } else { "ON AIR" }).font(FontId::new(11.0, bold())).color(if live { ACCENT } else { DIM }));
                    ui.label(RichText::new(st.full_name()).font(FontId::new(13.0, medium())).color(TEXT));
                });
                ui.add_space(10.0);

                let (title, artist, sub) = match np {
                    Some(n) => {
                        let sub: Vec<&str> = [n.now.album.as_str(), n.now.label.as_str(), n.now.genre.as_str()]
                            .into_iter()
                            .filter(|s| !s.is_empty())
                            .collect();
                        (n.now.title.clone(), n.now.artist.clone(), sub.join("  ·  "))
                    }
                    None => ("Loading…".into(), String::new(), String::new()),
                };
                ui.add(egui::Label::new(RichText::new(title).font(FontId::new(34.0, bold())).color(TEXT)).wrap());
                if !artist.is_empty() {
                    ui.add_space(2.0);
                    ui.add(egui::Label::new(RichText::new(artist).font(FontId::new(18.0, medium())).color(DIM)).wrap());
                }
                if !sub.is_empty() {
                    ui.add_space(6.0);
                    ui.add(egui::Label::new(RichText::new(sub).font(FontId::proportional(13.0)).color(FAINT)).truncate());
                }

                // Progress
                ui.add_space(18.0);
                let bar_w = col_w.min(520.0);
                let (start, end) = np.map(|n| (n.now.start, n.now.end)).unwrap_or((None, None));
                let (bar, _) = ui.allocate_exact_size(Vec2::new(bar_w, 3.0), Sense::hover());
                ui.painter().rect_filled(bar, 2.0, SURFACE_HI);
                if let (Some(s), Some(e)) = (start, end) {
                    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64();
                    let p = ((now - s as f64) / (e - s).max(1) as f64).clamp(0.0, 1.0) as f32;
                    let mut fill = bar;
                    fill.set_width(bar.width() * p);
                    ui.painter().rect_filled(fill, 2.0, ACCENT);
                    let (tr, _) = ui.allocate_exact_size(Vec2::new(bar_w, 16.0), Sense::hover());
                    ui.painter().text(tr.left_center(), egui::Align2::LEFT_CENTER, clock(s), FontId::proportional(11.0), FAINT);
                    ui.painter().text(tr.right_center(), egui::Align2::RIGHT_CENTER, clock(e), FontId::proportional(11.0), FAINT);
                } else {
                    ui.add_space(16.0);
                }

                // Controls + volume on one row
                ui.add_space(8.0);
                let row_h = 60.0;
                let (row, _) = ui.allocate_exact_size(Vec2::new(bar_w, row_h), Sense::hover());
                let prev_c = row.left_center() + Vec2::new(20.0, 0.0);
                let play_c = prev_c + Vec2::new(30.0 + row_h / 2.0, 0.0);
                let next_c = play_c + Vec2::new(30.0 + row_h / 2.0, 0.0);
                let play_rect = Rect::from_center_size(play_c, Vec2::splat(row_h));
                let prev_rect = Rect::from_center_size(prev_c, Vec2::splat(40.0));
                let next_rect = Rect::from_center_size(next_c, Vec2::splat(40.0));
                let play = ui.interact(play_rect, ui.scope_id().with("play"), Sense::click());
                let prev = ui.interact(prev_rect, ui.scope_id().with("prev"), Sense::click());
                let next = ui.interact(next_rect, ui.scope_id().with("next"), Sense::click());
                let p = ui.painter();
                p.circle_filled(play_c, row_h / 2.0 * if play.hovered() { 1.05 } else { 1.0 }, ACCENT);
                match status {
                    Status::Connecting if self.playing => spinner(p, play_c, 11.0, ui.input(|i| i.time)),
                    _ if self.playing => pause_icon(p, play_c, Color32::WHITE),
                    _ => play_icon(p, play_c, Color32::WHITE),
                }
                skip_icon(p, prev_c, -1.0, if prev.hovered() { TEXT } else { DIM });
                skip_icon(p, next_c, 1.0, if next.hovered() { TEXT } else { DIM });
                if play.clicked() { self.toggle(&ctx) }
                if prev.clicked() { self.step(-1, &ctx) }
                if next.clicked() { self.step(1, &ctx) }
                play.on_hover_cursor(egui::CursorIcon::PointingHand);
                prev.on_hover_text("Previous station (←)");
                next.on_hover_text("Next station (→)");

                // Volume, to the right of the controls
                let vol_left = next_c.x + 44.0;
                let vol_w = (row.right() - vol_left).clamp(0.0, 200.0);
                if vol_w > 80.0 {
                    let vrect = Rect::from_min_size(Pos2::new(vol_left, row.center().y - 10.0), Vec2::new(vol_w, 20.0));
                    let mut vui = ui.new_child(egui::UiBuilder::new().max_rect(vrect).layout(Layout::left_to_right(Align::Center)));
                    let (r, _) = vui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                    speaker_icon(vui.painter(), r.center(), DIM);
                    vui.spacing_mut().slider_width = vol_w - 26.0;
                    let resp = vui.add(egui::Slider::new(&mut self.volume, 0.0..=1.0).show_value(false).trailing_fill(true));
                    if resp.changed() {
                        if let Some(a) = &mut self.audio { a.set_volume(self.volume) }
                    }
                    if resp.drag_stopped() || resp.lost_focus() { self.persist() }
                }

                // Status / errors
                let msg = match (&self.audio_err, status) {
                    (Some(e), _) => Some(e.clone()),
                    (_, Status::Error(e)) => Some(e.clone()),
                    _ => None,
                };
                if let Some(m) = msg {
                    ui.add_space(4.0);
                    ui.label(RichText::new(m).size(12.0).color(Color32::from_rgb(0xff, 0x6b, 0x6b)));
                }

                // Up next
                if let Some(n) = np.and_then(|n| n.next.as_ref()) {
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if let Some(c) = &n.cover {
                            ui.add(egui::Image::new(cover_url(c, 200)).fit_to_exact_size(Vec2::splat(34.0)).corner_radius(6));
                        }
                        ui.vertical(|ui| {
                            ui.label(RichText::new("UP NEXT").font(FontId::new(10.0, bold())).color(FAINT));
                            ui.add(egui::Label::new(
                                RichText::new(format!("{} — {}", n.title, n.artist)).size(13.0).color(DIM),
                            ).truncate());
                        });
                    });
                }
            });
        });
    }

    fn station_grid(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        ui.label(RichText::new("STATIONS").font(FontId::new(11.0, bold())).color(FAINT));
        ui.add_space(12.0);

        let meta = self.meta.lock().unwrap().clone();
        let gap = 18.0;
        let w = ui.available_width();
        let cols = (((w + gap) / (150.0 + gap)).floor() as usize).clamp(2, 8);
        let tile = (w - gap * (cols as f32 - 1.0)) / cols as f32;
        let text_h = 44.0;
        let t = ui.input(|i| i.time);
        let mut clicked = None;

        for row in STATIONS.chunks(cols).enumerate() {
            let (ri, chunk) = row;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (ci, st) in chunk.iter().enumerate() {
                    let i = ri * cols + ci;
                    let active = i == self.station;
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(tile, tile + text_h), Sense::click());
                    let img_rect = Rect::from_min_size(rect.min, Vec2::splat(tile));
                    let np = meta.get(&st.id);
                    let cover = np.and_then(|n| n.now.cover.clone()).filter(|_| np.map(|n| n.now.is_song).unwrap_or(false));

                    // thumbnail
                    match cover {
                        Some(c) => {
                            ui.painter().rect_filled(img_rect, 10.0, SURFACE);
                            egui::Image::new(cover_url(&c, 400))
                                .corner_radius(10)
                                .show_loading_spinner(false)
                                .paint_at(ui, img_rect);
                        }
                        None => paint_placeholder(ui.painter(), img_rect, st, 16.0),
                    }
                    let p = ui.painter();
                    // station label on the thumbnail
                    let name = st.full_name();
                    let galley = p.layout_no_wrap(name, FontId::new(12.0, bold()), Color32::WHITE);
                    let pill = Rect::from_min_size(
                        img_rect.left_bottom() + Vec2::new(8.0, -8.0 - 22.0),
                        Vec2::new(galley.size().x + 16.0, 22.0),
                    );
                    p.rect_filled(pill, 11.0, if active { ACCENT } else { Color32::from_black_alpha(170) });
                    p.galley(pill.center() - galley.size() / 2.0, galley, Color32::WHITE);

                    if resp.hovered() {
                        p.rect_filled(img_rect, 10.0, Color32::from_white_alpha(14));
                        let c = img_rect.right_bottom() + Vec2::new(-26.0, -26.0);
                        p.circle_filled(c, 18.0, ACCENT);
                        if active && self.playing { pause_icon_small(p, c) } else { play_icon_small(p, c) }
                    } else if active && self.playing {
                        let c = img_rect.right_bottom() + Vec2::new(-24.0, -24.0);
                        p.circle_filled(c, 16.0, Color32::from_black_alpha(170));
                        equalizer(p, c + Vec2::new(0.0, -2.0), t);
                    }
                    if active {
                        p.rect_stroke(img_rect, 10.0, Stroke::new(2.5, ACCENT), egui::StrokeKind::Outside);
                    }

                    // song under the thumbnail
                    let (l1, l2) = match np {
                        Some(n) if n.now.is_song => (n.now.title.clone(), n.now.artist.clone()),
                        Some(n) => (n.now.title.clone(), st.tagline.to_string()),
                        None => (st.tagline.to_string(), String::new()),
                    };
                    let y = img_rect.bottom() + 8.0;
                    let clip = Rect::from_min_size(Pos2::new(rect.left(), y), Vec2::new(tile, text_h - 8.0));
                    let pc = p.with_clip_rect(clip);
                    pc.text(Pos2::new(rect.left(), y), egui::Align2::LEFT_TOP, l1, FontId::new(13.0, medium()), if active { TEXT } else { DIM });
                    pc.text(Pos2::new(rect.left(), y + 18.0), egui::Align2::LEFT_TOP, l2, FontId::proportional(12.0), FAINT);

                    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        clicked = Some(i);
                    }
                }
            });
            ui.add_space(gap * 0.6);
        }
        if let Some(i) = clicked {
            if i == self.station {
                self.toggle(&ctx);
            } else {
                self.select(i, &ctx);
                if !self.playing { self.play(&ctx) }
            }
        }
        ui.add_space(14.0);
        ui.label(
            RichText::new("Unofficial player · Streams and metadata © Radio France")
                .size(10.5)
                .color(FAINT),
        );
    }
}

/* ---------------- drawing helpers ---------------- */

fn clock(ts: i64) -> String {
    // local time HH:MM using libc-free offset from the system
    let t = std::time::UNIX_EPOCH + Duration::from_secs(ts as u64);
    let secs = t.duration_since(UNIX_EPOCH).unwrap().as_secs() as i64 + local_offset();
    format!("{:02}:{:02}", (secs / 3600).rem_euclid(24), (secs / 60).rem_euclid(60))
}

fn local_offset() -> i64 {
    use std::sync::OnceLock;
    static OFF: OnceLock<i64> = OnceLock::new();
    *OFF.get_or_init(|| {
        std::process::Command::new("date")
            .arg("+%z")
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .and_then(|s| {
                let s = s.trim();
                let sign = if s.starts_with('-') { -1 } else { 1 };
                let h: i64 = s.get(1..3)?.parse().ok()?;
                let m: i64 = s.get(3..5)?.parse().ok()?;
                Some(sign * (h * 3600 + m * 60))
            })
            .unwrap_or(0)
    })
}

fn placeholder_cover(ui: &mut egui::Ui, size: Vec2, st: &Station, font: f32) {
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    paint_placeholder(ui.painter(), r, st, font);
}

fn paint_placeholder(p: &egui::Painter, r: Rect, st: &Station, font: f32) {
    p.rect_filled(r, 10.0, SURFACE);
    p.circle_filled(r.center(), r.width() * 0.28, ACCENT.gamma_multiply(0.18));
    p.circle_filled(r.center(), r.width() * 0.16, ACCENT.gamma_multiply(0.35));
    p.text(r.center(), egui::Align2::CENTER_CENTER, st.full_name(), FontId::new(font, bold()), TEXT);
}

fn play_icon_small(p: &egui::Painter, c: Pos2) {
    let s = 6.5;
    p.add(Shape::convex_polygon(
        vec![c + Vec2::new(-s * 0.6, -s), c + Vec2::new(s * 1.0, 0.0), c + Vec2::new(-s * 0.6, s)],
        Color32::WHITE,
        Stroke::NONE,
    ));
}

fn pause_icon_small(p: &egui::Painter, c: Pos2) {
    for dx in [-3.5, 3.5] {
        p.rect_filled(Rect::from_center_size(c + Vec2::new(dx, 0.0), Vec2::new(3.5, 12.0)), 1.0, Color32::WHITE);
    }
}

fn skip_icon_small(p: &egui::Painter, c: Pos2, dir: f32, col: Color32) {
    let s = 5.5;
    for off in [-3.0, 3.5] {
        let cc = c + Vec2::new(off * dir, 0.0);
        p.add(Shape::convex_polygon(
            if dir > 0.0 {
                vec![cc + Vec2::new(-s * 0.6, -s), cc + Vec2::new(s * 0.6, 0.0), cc + Vec2::new(-s * 0.6, s)]
            } else {
                vec![cc + Vec2::new(s * 0.6, -s), cc + Vec2::new(s * 0.6, s), cc + Vec2::new(-s * 0.6, 0.0)]
            },
            col,
            Stroke::NONE,
        ));
    }
}

/// Little "menu bar" glyph: a bar across the top of a rounded screen.
fn menubar_icon(p: &egui::Painter, c: Pos2, col: Color32) {
    let r = Rect::from_center_size(c, Vec2::new(16.0, 12.0));
    p.rect_stroke(r, 2.5, Stroke::new(1.5, col), egui::StrokeKind::Middle);
    p.rect_filled(Rect::from_min_max(r.min, Pos2::new(r.max.x, r.min.y + 3.5)), 1.5, col);
}

/// "Open window" glyph: two diagonal arrows.
fn expand_icon(p: &egui::Painter, c: Pos2, col: Color32) {
    let s = Stroke::new(1.6, col);
    p.line_segment([c + Vec2::new(-5.0, 5.0), c + Vec2::new(5.0, -5.0)], s);
    p.line_segment([c + Vec2::new(0.0, -5.0), c + Vec2::new(5.0, -5.0)], s);
    p.line_segment([c + Vec2::new(5.0, -5.0), c + Vec2::new(5.0, 0.0)], s);
}

fn play_icon(p: &egui::Painter, c: Pos2, col: Color32) {
    let s = 11.0;
    p.add(Shape::convex_polygon(
        vec![c + Vec2::new(-s * 0.7, -s), c + Vec2::new(s * 1.05, 0.0), c + Vec2::new(-s * 0.7, s)],
        col,
        Stroke::NONE,
    ));
}

fn pause_icon(p: &egui::Painter, c: Pos2, col: Color32) {
    for dx in [-5.5, 5.5] {
        p.rect_filled(Rect::from_center_size(c + Vec2::new(dx, 0.0), Vec2::new(5.0, 20.0)), 1.5, col);
    }
}

fn skip_icon(p: &egui::Painter, c: Pos2, dir: f32, col: Color32) {
    let s = 8.0;
    for off in [-4.0, 5.0] {
        let cc = c + Vec2::new(off * dir, 0.0);
        p.add(Shape::convex_polygon(
            if dir > 0.0 {
                vec![cc + Vec2::new(-s * 0.6, -s), cc + Vec2::new(s * 0.6, 0.0), cc + Vec2::new(-s * 0.6, s)]
            } else {
                vec![cc + Vec2::new(s * 0.6, -s), cc + Vec2::new(s * 0.6, s), cc + Vec2::new(-s * 0.6, 0.0)]
            },
            col,
            Stroke::NONE,
        ));
    }
}

fn speaker_icon(p: &egui::Painter, c: Pos2, col: Color32) {
    p.add(Shape::convex_polygon(
        vec![
            c + Vec2::new(-7.0, -3.0),
            c + Vec2::new(-3.0, -3.0),
            c + Vec2::new(2.0, -7.0),
            c + Vec2::new(2.0, 7.0),
            c + Vec2::new(-3.0, 3.0),
            c + Vec2::new(-7.0, 3.0),
        ],
        col,
        Stroke::NONE,
    ));
    p.circle_stroke(c + Vec2::new(2.0, 0.0), 5.0, Stroke::new(1.5, col));
    p.rect_filled(Rect::from_min_max(c + Vec2::new(-8.0, -8.0), c + Vec2::new(3.0, 8.0)), 0.0, Color32::TRANSPARENT);
}

fn spinner(p: &egui::Painter, c: Pos2, r: f32, t: f64) {
    let n = 24;
    let start = t as f32 * 5.0;
    let pts: Vec<Pos2> = (0..=n)
        .map(|i| {
            let a = start + i as f32 / n as f32 * 4.5;
            c + Vec2::angled(a) * r
        })
        .collect();
    p.add(Shape::line(pts, Stroke::new(3.0, Color32::WHITE)));
    p.ctx().request_repaint();
}

fn equalizer(p: &egui::Painter, c: Pos2, t: f64) {
    for i in 0..3 {
        let h = 4.0 + 10.0 * (((t * 6.0 + i as f64 * 1.7).sin() + 1.0) / 2.0) as f32;
        let x = c.x + (i as f32 - 1.0) * 5.0;
        p.rect_filled(Rect::from_min_max(Pos2::new(x - 1.5, c.y + 7.0 - h), Pos2::new(x + 1.5, c.y + 7.0)), 1.0, ACCENT);
    }
    p.ctx().request_repaint_after(Duration::from_millis(60));
}

fn setup_style(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    if let Ok(bytes) = std::fs::read("/System/Library/Fonts/HelveticaNeue.ttc") {
        let bytes = Arc::new(bytes);
        let face = |idx: u32| {
            let mut f = FontData::from_owned((*bytes).clone());
            f.index = idx;
            Arc::new(f)
        };
        fonts.font_data.insert("hn".into(), face(0));
        fonts.font_data.insert("hn-bold".into(), face(1));
        fonts.font_data.insert("hn-medium".into(), face(10));
        fonts.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "hn".into());
        let fallback = fonts.families[&FontFamily::Proportional].clone();
        let mut b = vec!["hn-bold".to_string()];
        b.extend(fallback.iter().cloned());
        let mut m = vec!["hn-medium".to_string()];
        m.extend(fallback.iter().cloned());
        fonts.families.insert(bold(), b);
        fonts.families.insert(medium(), m);
    } else {
        let p = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(bold(), p.clone());
        fonts.families.insert(medium(), p);
    }
    ctx.set_fonts(fonts);

    ctx.set_visuals(egui::Visuals::dark());
    let mut style = (*ctx.global_style()).clone();
    let v = &mut style.visuals;
    v.panel_fill = BG;
    v.window_fill = BG;
    v.selection.bg_fill = ACCENT;
    v.widgets.inactive.bg_fill = SURFACE_HI;
    v.widgets.inactive.weak_bg_fill = SURFACE_HI;
    v.widgets.hovered.bg_fill = TEXT;
    v.widgets.active.bg_fill = TEXT;
    v.widgets.inactive.fg_stroke.color = DIM;
    v.slider_trailing_fill = true;
    style.spacing.slider_rail_height = 4.0;
    style.spacing.interact_size.y = 18.0;
    ctx.set_global_style(style);
}

fn main() -> eframe::Result {
    // `fip_player --selftest` : decode a few seconds of every stream, print results.
    if std::env::args().any(|a| a == "--selftest") {
        let ctx = egui::Context::default();
        let mut a = Audio::new().expect("audio output");
        a.set_volume(0.0);
        for st in STATIONS {
            for hifi in [true, false] {
                a.play(st.stream_url(hifi), None, ctx.clone());
                let t0 = std::time::Instant::now();
                let mut s = Status::Connecting;
                while t0.elapsed() < Duration::from_secs(8) {
                    s = a.status.lock().unwrap().clone();
                    if s != Status::Connecting { break }
                    std::thread::sleep(Duration::from_millis(100));
                }
                println!("{:<18} {:<5} {:?} in {:?}", st.full_name(), if hifi {"aac"} else {"mp3"}, s, t0.elapsed());
                a.stop();
            }
            let m = meta::fetch(st).map(|n| format!("{} — {} [{}]", n.now.title, n.now.artist, n.now.genre));
            println!("    meta: {:?}", m);
        }
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("fiπ")
            .with_inner_size([1100.0, 820.0])
            .with_min_inner_size([720.0, 560.0])
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false)
            .with_visible(!read_saved().menubar),
        ..Default::default()
    };
    eframe::run_native("fiπ", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

fn dbg_log(msg: &str) {
    if std::env::var_os("FIP_DEBUG").is_some() {
        eprintln!("[fip] {msg}");
    }
}
