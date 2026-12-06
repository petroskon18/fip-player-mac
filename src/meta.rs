//! Now-playing metadata from Radio France's livemeta API.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;

use crate::stations::{Station, STATIONS};

const API: &str = "https://api.radiofrance.fr/livemeta/live";

#[derive(Clone, Debug, Default)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub label: String,
    pub genre: String,
    pub cover: Option<String>,
    pub start: Option<i64>,
    pub end: Option<i64>,
    /// false when it is a show / programme rather than a song
    pub is_song: bool,
}

#[derive(Clone, Debug, Default)]
pub struct NowPlaying {
    pub now: Track,
    pub next: Option<Track>,
}

pub type MetaStore = Arc<Mutex<HashMap<u32, NowPlaying>>>;

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string()
}

fn get_json(url: &str) -> Option<Value> {
    let resp = ureq::get(url).call().ok()?;
    let text = resp.into_body().read_to_string().ok()?;
    serde_json::from_str(&text).ok()
}

fn parse_song(v: &Value) -> Option<Track> {
    let title = s(v, "title");
    if title.is_empty() || title == "Le direct" {
        return None;
    }
    Some(Track {
        title,
        artist: s(v, "interpreters"),
        album: s(v, "album"),
        label: s(v, "label"),
        genre: translate_genre(&s(v, "musicalKind")),
        cover: v.get("cover").and_then(Value::as_str).map(str::to_string),
        start: v.get("startTime").and_then(Value::as_i64),
        end: v.get("endTime").and_then(Value::as_i64),
        is_song: true,
    })
}

pub fn fetch(st: &Station) -> Option<NowPlaying> {
    let ext = get_json(&format!("{API}/{}/fip_extended", st.id))?;
    let now = ext.get("now").and_then(parse_song);
    let next = ext.get("next").and_then(|n| n.get(0)).and_then(parse_song);
    if let Some(now) = now {
        return Some(NowPlaying { now, next });
    }
    // No song (e.g. a show on the main station): fall back to programme info.
    let prog = get_json(&format!("{API}/{}/webrf_fip_player", st.id));
    let n = prog.as_ref().and_then(|p| p.get("now"));
    let now = match n {
        Some(n) => Track {
            title: Some(s(n, "firstLine")).filter(|t| !t.is_empty() && t != "Le direct").unwrap_or_else(|| st.full_name()),
            artist: st.tagline.to_string(),
            cover: n.get("cover").and_then(Value::as_str).map(str::to_string),
            start: n.get("startTime").and_then(Value::as_i64),
            end: n.get("endTime").and_then(Value::as_i64),
            ..Default::default()
        },
        None => Track { title: st.full_name(), artist: st.tagline.into(), ..Default::default() },
    };
    Some(NowPlaying { now, next })
}

/// Background loop: refreshes every station every 30 s, and the requested
/// station immediately whenever its id is sent on `wake`.
pub fn spawn_poller(store: MetaStore, wake: Receiver<u32>, ctx: eframe::egui::Context) {
    std::thread::spawn(move || {
        let refresh = |st: &Station| {
            if let Some(np) = fetch(st) {
                store.lock().unwrap().insert(st.id, np);
                ctx.request_repaint();
            }
        };
        loop {
            std::thread::scope(|sc| {
                for st in STATIONS {
                    sc.spawn(|| refresh(st));
                }
            });
            let deadline = std::time::Instant::now() + Duration::from_secs(30);
            loop {
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                match wake.recv_timeout(left) {
                    Ok(id) => {
                        if let Some(st) = STATIONS.iter().find(|s| s.id == id) {
                            refresh(st);
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        }
    });
}

fn translate_genre(g: &str) -> String {
    let g = g.trim();
    let en = match g.to_lowercase().as_str() {
        "musique électronique" => "Electronic",
        "pop / pop rock" => "Pop / Pop rock",
        "rock" | "rock / hard rock" => "Rock",
        "jazz" => "Jazz",
        "musiques du monde" | "musique du monde" => "World",
        "chanson française" | "chanson" => "French chanson",
        "soul / funk" | "soul/funk" => "Soul / Funk",
        "hip-hop / rap" | "hip hop" | "rap" => "Hip-hop",
        "reggae" => "Reggae",
        "musique classique" | "classique" => "Classical",
        "blues" => "Blues",
        "folk" => "Folk",
        "metal" => "Metal",
        "musique de film" | "bande originale" => "Soundtrack",
        "r'n'b" | "rnb" => "R&B",
        "soul / rnb" => "Soul / R&B",
        "reggae / ragga / ska" => "Reggae / Ragga / Ska",
        "hard-rock / métal" => "Hard rock / Metal",
        "musiques traditionnelles" => "Traditional",
        "électro" | "electro" => "Electronic",
        _ => return g.to_string(),
    };
    en.to_string()
}
