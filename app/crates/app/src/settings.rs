// Copyright (C) 2026 EncidXVII
// SPDX-License-Identifier: GPL-3.0-or-later

//! settings.toml in the config folder (%APPDATA%\FoveaXR, or $XDG_CONFIG_HOME/foveaxr): what the user chose,
//! saved on every change. The in-game core reads the same file when it starts before the app (and for the per-game
//! off list); live changes reach games through shared memory.

use std::path::PathBuf;

/// A preset of the user's own: where full detail ends and where the middle ring ends (degrees from the centre of
/// each eye), and the shading rate of the middle ring and of everything past it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Custom {
    pub inner: u32,
    pub mid: u32,
    pub mid_rate: u32,
    pub edge_rate: u32,
}

impl Custom {
    pub const INNER: (u32, u32) = (10, 40);
    /// The middle ring is at least this much wider than the full-detail zone, and ends here at the latest.
    pub const GAP: u32 = 3;
    pub const MID_MAX: u32 = 60;

    /// The values of a stock preset, where a custom one starts.
    pub fn of(preset: u32) -> Self {
        let s = fov_shm::Settings::preset(preset);
        Self { inner: s.inner_deg as u32, mid: s.mid_deg as u32, mid_rate: s.rate[1], edge_rate: s.rate[2] }
    }

    /// Within the limits the app offers, whatever the file said.
    pub fn clamped(self) -> Self {
        let inner = self.inner.clamp(Self::INNER.0, Self::INNER.1);
        let rate = |r: u32, allowed: [u32; 2]| if allowed.contains(&r) { r } else { allowed[1] };
        Self {
            inner,
            mid: self.mid.clamp(inner + Self::GAP, Self::MID_MAX),
            mid_rate: rate(self.mid_rate, [fov_shm::rate::R1X1, fov_shm::rate::R2X2]),
            edge_rate: rate(self.edge_rate, [fov_shm::rate::R2X2, fov_shm::rate::R4X4]),
        }
    }

    /// "22 35 2x2 4x4", as the core reads it.
    fn render(self) -> String {
        format!("{} {} {} {}", self.inner, self.mid, rate_name(self.mid_rate), rate_name(self.edge_rate))
    }

    fn parse(text: &str) -> Option<Self> {
        let mut p = text.split_whitespace();
        let (inner, mid) = (p.next()?.parse().ok()?, p.next()?.parse().ok()?);
        let (mid_rate, edge_rate) = (rate_named(p.next()?)?, rate_named(p.next()?)?);
        Some(Self { inner, mid, mid_rate, edge_rate }.clamped())
    }

    fn apply(self, s: &mut fov_shm::Settings) {
        s.preset = fov_shm::preset::CUSTOM;
        (s.inner_deg, s.mid_deg) = (self.inner as f32, self.mid as f32);
        s.rate = [fov_shm::rate::R1X1, self.mid_rate, self.edge_rate];
    }
}

fn rate_name(r: u32) -> &'static str {
    match r {
        fov_shm::rate::R1X1 => "1x1",
        fov_shm::rate::R4X4 => "4x4",
        _ => "2x2",
    }
}

fn rate_named(name: &str) -> Option<u32> {
    match name {
        "1x1" => Some(fov_shm::rate::R1X1),
        "2x2" => Some(fov_shm::rate::R2X2),
        "4x4" => Some(fov_shm::rate::R4X4),
        _ => None,
    }
}

fn preset_name(p: u32) -> &'static str {
    match p {
        fov_shm::preset::LOW => "low",
        fov_shm::preset::HIGH => "high",
        fov_shm::preset::CUSTOM => "custom",
        _ => "medium",
    }
}

/// The preset one game runs with instead of the one for all games.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GamePreset {
    /// Low, Medium or High.
    Stock(u32),
    Custom(Custom),
}

impl GamePreset {
    fn render(self) -> String {
        match self {
            Self::Stock(p) => preset_name(p).into(),
            Self::Custom(c) => format!("custom {}", c.render()),
        }
    }

    fn parse(text: &str) -> Self {
        match text.trim() {
            "low" => Self::Stock(fov_shm::preset::LOW),
            "high" => Self::Stock(fov_shm::preset::HIGH),
            t => t
                .strip_prefix("custom")
                .and_then(Custom::parse)
                .map_or(Self::Stock(fov_shm::preset::MEDIUM), Self::Custom),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppSettings {
    pub enabled: bool,
    pub eye_tracked: bool,
    pub preset: u32,
    /// The Custom preset's values; kept while another preset is chosen.
    pub custom: Custom,
    /// Lowercase exe names of games with a preset of their own, read by the core in each game.
    pub game_presets: Vec<(String, GamePreset)>,
    pub debug_tint: bool,
    /// Lowercase exe names of OpenXR games turned off.
    pub off_games: Vec<String>,
    /// Accent theme (index into design-tokens.json themes); the app's own, games ignore it.
    pub theme: u32,
    /// Ask GitHub for the newest release when the app starts; the app's own, games ignore it.
    pub update_check: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            eye_tracked: false,
            preset: fov_shm::preset::MEDIUM,
            custom: Custom::of(fov_shm::preset::MEDIUM),
            game_presets: vec![],
            debug_tint: false,
            off_games: vec![],
            theme: 0,
            update_check: true,
        }
    }
}

pub fn dir() -> Option<PathBuf> {
    crate::platform::config_dir()
}

fn path() -> Option<PathBuf> {
    dir().map(|d| d.join("settings.toml"))
}

/// Game folders added by hand (Add game), one per line in games.txt beside settings.toml.
fn added_path() -> Option<PathBuf> {
    dir().map(|d| d.join("games.txt"))
}

pub fn added() -> Vec<PathBuf> {
    let text = added_path().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(PathBuf::from).collect()
}

pub fn set_added(dirs: &[PathBuf]) -> Result<(), String> {
    let p = added_path().ok_or("no config folder")?;
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let text: String = dirs.iter().map(|d| format!("{}\n", d.display())).collect();
    std::fs::write(&p, text).map_err(|e| e.to_string())
}

fn unquote(v: &str) -> &str {
    v.trim().trim_matches('"')
}

impl AppSettings {
    pub fn parse(text: &str) -> Self {
        let mut s = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            match key.trim() {
                "enabled" => s.enabled = value.trim() == "true",
                "mode" => {
                    let mode = unquote(value);
                    s.enabled &= mode != "off";
                    s.eye_tracked = mode == "eye";
                }
                "preset" => {
                    s.preset = match unquote(value) {
                        "low" => fov_shm::preset::LOW,
                        "high" => fov_shm::preset::HIGH,
                        "custom" => fov_shm::preset::CUSTOM,
                        _ => fov_shm::preset::MEDIUM,
                    }
                }
                "custom" => s.custom = Custom::parse(unquote(value)).unwrap_or(s.custom),
                "game_presets" => {
                    s.game_presets = value
                        .split('"')
                        .skip(1)
                        .step_by(2)
                        .filter_map(|e| e.rsplit_once('='))
                        .map(|(exe, preset)| (exe.to_lowercase(), GamePreset::parse(preset)))
                        .collect();
                }
                "debug_tint" => s.debug_tint = value.trim() == "true",
                "theme" => s.theme = value.trim().parse().unwrap_or(0),
                "update_check" => s.update_check = value.trim() != "false",
                "off_games" => {
                    s.off_games =
                        value.split('"').skip(1).step_by(2).map(str::to_lowercase).filter(|g| !g.is_empty()).collect();
                }
                _ => {}
            }
        }
        s
    }

    pub fn render(&self) -> String {
        let preset = preset_name(self.preset);
        let games: Vec<String> = self.off_games.iter().map(|g| format!("\"{g}\"")).collect();
        let presets: Vec<String> =
            self.game_presets.iter().map(|(exe, p)| format!("\"{exe}={}\"", p.render())).collect();
        format!(
            "# FoveaXR settings, written by the app.\nenabled = {}\nmode = \"{}\"\npreset = \"{preset}\"\ncustom = \"{}\"\ndebug_tint = {}\noff_games = [{}]\ngame_presets = [{}]\ntheme = {}\nupdate_check = {}\n",
            self.enabled,
            if self.eye_tracked { "eye" } else { "fixed" },
            self.custom.render(),
            self.debug_tint,
            games.join(", "),
            presets.join(", "),
            self.theme,
            self.update_check
        )
    }

    /// The preset of a game's own, by any of its exe names.
    pub fn game_preset(&self, exes: &[String]) -> Option<GamePreset> {
        self.game_presets.iter().find(|(exe, _)| exes.contains(exe)).map(|(_, p)| *p)
    }

    /// Gives every exe of a game this preset, or with None the preset of all games again.
    pub fn set_game_preset(&mut self, exes: &[String], preset: Option<GamePreset>) {
        self.game_presets.retain(|(exe, _)| !exes.contains(exe));
        if let Some(p) = preset {
            self.game_presets.extend(exes.iter().map(|exe| (exe.clone(), p)));
        }
    }

    pub fn load() -> Self {
        path().and_then(|p| std::fs::read_to_string(p).ok()).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let p = path().ok_or("no APPDATA folder")?;
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(&p, self.render()).map_err(|e| e.to_string())
    }

    /// What every game reads: the preset resolved into radii and rates.
    pub fn to_shm(&self) -> fov_shm::Settings {
        let mut s = fov_shm::Settings::preset(self.preset);
        if self.preset == fov_shm::preset::CUSTOM {
            self.custom.apply(&mut s);
        }
        s.enabled = u32::from(self.enabled);
        s.mode = if self.eye_tracked { fov_shm::mode::EYE } else { fov_shm::mode::FIXED };
        s.debug_tint = u32::from(self.debug_tint);
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let s = AppSettings {
            enabled: false,
            eye_tracked: true,
            preset: fov_shm::preset::CUSTOM,
            custom: Custom { inner: 18, mid: 28, mid_rate: fov_shm::rate::R1X1, edge_rate: fov_shm::rate::R2X2 },
            game_presets: vec![
                ("game.exe".into(), GamePreset::Stock(fov_shm::preset::HIGH)),
                ("a=b.exe".into(), GamePreset::Custom(Custom::of(fov_shm::preset::LOW))),
            ],
            debug_tint: true,
            off_games: vec!["game.exe".into(), "other.exe".into()],
            theme: 3,
            update_check: false,
        };
        assert_eq!(AppSettings::parse(&s.render()), s);
        assert_eq!(AppSettings::parse(""), AppSettings::default());
    }

    #[test]
    fn custom_values_stay_in_range_and_reach_games() {
        let wild = Custom { inner: 90, mid: 2, mid_rate: 99, edge_rate: fov_shm::rate::R1X1 }.clamped();
        assert_eq!(
            (wild.inner, wild.mid, wild.mid_rate, wild.edge_rate),
            (40, 43, fov_shm::rate::R2X2, fov_shm::rate::R4X4)
        );
        let s = AppSettings { preset: fov_shm::preset::CUSTOM, custom: wild, ..Default::default() };
        let shm = s.to_shm();
        assert_eq!((shm.preset, shm.inner_deg, shm.mid_deg), (fov_shm::preset::CUSTOM, 40.0, 43.0));
        assert_eq!(shm.rate, [fov_shm::rate::R1X1, fov_shm::rate::R2X2, fov_shm::rate::R4X4]);
        // An unreadable custom preset keeps the one before it; a game's falls back to Medium, as in the core.
        assert_eq!(AppSettings::parse("custom = \"x\"").custom, Custom::of(fov_shm::preset::MEDIUM));
        assert_eq!(GamePreset::parse("custom x"), GamePreset::Stock(fov_shm::preset::MEDIUM));
    }

    #[test]
    fn a_game_preset_covers_all_its_exes() {
        let mut s = AppSettings::default();
        let exes = vec!["a.exe".to_owned(), "b.exe".to_owned()];
        s.set_game_preset(&exes, Some(GamePreset::Stock(fov_shm::preset::LOW)));
        assert_eq!(s.game_presets.len(), 2);
        assert_eq!(s.game_preset(&exes[1..]), Some(GamePreset::Stock(fov_shm::preset::LOW)));
        s.set_game_preset(&exes, None);
        assert!(s.game_presets.is_empty() && s.game_preset(&exes).is_none());
    }

    #[test]
    fn shm_settings_follow_choices() {
        let s = AppSettings { eye_tracked: true, preset: fov_shm::preset::HIGH, ..Default::default() };
        let shm = s.to_shm();
        assert_eq!((shm.enabled, shm.mode, shm.preset, shm.inner_deg), (1, fov_shm::mode::EYE, 2, 15.0));
    }
}
