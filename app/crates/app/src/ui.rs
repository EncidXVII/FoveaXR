// Copyright (C) 2026 EncidXVII
// SPDX-License-Identifier: GPL-3.0-or-later

//! The window: settings auto-saved and pushed to every game live, the games list with per-game enable, the running
//! game's GPU saving, Export logs. Slow work (scanning, file moves, the logs zip) runs on worker threads and reports
//! back through a channel the UI timer drains.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::games::{self, Entry, Filter};
use crate::openvr::{self, State};
use crate::platform::Sandbox;
use crate::settings::{AppSettings, Custom, GamePreset};
use crate::steam::{self, Scan};
use crate::tray;

fn app_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default()
}

/// A file shipped beside the app (installed), or in the native build (development).
fn shipped(rel: &str) -> PathBuf {
    let dir = app_dir();
    let installed = dir.join(rel);
    if installed.exists() { installed } else { dir.join("../../build/Release").join(rel) }
}

fn proxy_dll() -> PathBuf {
    shipped("openvr_proxy/openvr_api.dll")
}

const LAYER_MANIFEST: &str = "fov_openxr_layer.json";

/// The OpenXR layer manifest as Wine sees it, for Proton prefixes: the installed one, or for Flatpak or Snap Steam
/// the copy in the sandbox's folder, as its games see that.
pub fn layer_manifest(sandbox: Option<Sandbox>) -> String {
    let Some((s, dir)) = sandbox.and_then(|s| Some((s, s.data_dir()?))) else {
        return crate::platform::wine_path(&shipped(LAYER_MANIFEST));
    };
    let copy = dir.join(LAYER_MANIFEST);
    crate::platform::wine_path(&s.seen_inside(&copy).unwrap_or(copy))
}

/// What a sandbox's copy of the layer holds: (source, path in the copy). The profiles go too: the core finds them
/// in its install folder, which in a sandbox is the copy.
fn layer_files() -> Vec<(PathBuf, PathBuf)> {
    let mut files: Vec<(PathBuf, PathBuf)> =
        [LAYER_MANIFEST, "fov_openxr_layer.dll"].into_iter().map(|f| (shipped(f), PathBuf::from(f))).collect();
    let dir = app_dir();
    let profiles = [dir.join("profiles"), dir.join("../../profiles")].into_iter().find(|d| d.is_dir());
    for e in profiles.and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten() {
        if e.path().extension().is_some_and(|x| x == "toml") {
            files.push((e.path(), Path::new("profiles").join(e.file_name())));
        }
    }
    files
}

/// The shared memory games see: /dev/shm (Windows: the named section), and a file in each sandboxed Steam's home,
/// whose games have a /dev/shm of their own. A sandbox's file that can't be mapped leaves out only its games.
fn mappings() -> Result<Vec<fov_shm::Mapping>, String> {
    let mut maps = vec![fov_shm::Mapping::open()?];
    for file in Sandbox::ALL.into_iter().filter(|s| s.installed()).filter_map(Sandbox::shm_file) {
        let opened = file
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .map_err(|e| e.to_string())
            .and_then(|()| fov_shm::Mapping::open_file(&file));
        match opened {
            Ok(m) => maps.push(m),
            Err(e) => eprintln!("{}: {e}", file.display()),
        }
    }
    Ok(maps)
}

/// Before a game of a sandboxed Steam is enabled: the sandbox's copy of the layer, so what the game is pointed at is
/// there.
/// One game action at a time: they share the install records, and pruning a sandbox's copy of the layer must not
/// run while another game is being enabled from it.
fn action_lock() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn copy_for(sandbox: Option<Sandbox>) -> Result<(), String> {
    match sandbox.and_then(Sandbox::data_dir) {
        Some(dir) => crate::proton::copy_into(&dir, &layer_files()),
        None => Ok(()),
    }
}

/// Logs, settings and installs as one zip on the desktop (tar writes zips on Windows and Linux), then shown.
fn export_logs() -> Result<PathBuf, String> {
    let logs = crate::platform::state_dir().map(|d| d.join("logs")).filter(|d| d.exists());
    let settings = crate::platform::config_dir().filter(|d| d.exists());
    // Games of Flatpak or Snap Steam log in the sandbox's home: kept under the sandbox's folder name.
    let sandboxed: Vec<(PathBuf, PathBuf)> = Sandbox::ALL
        .into_iter()
        .filter_map(|s| {
            let (home, logs) = (s.home()?, s.state_dir()?.join("logs"));
            let base = home.parent()?;
            logs.exists().then(|| Some((base.to_path_buf(), logs.strip_prefix(base).ok()?.to_path_buf())))?
        })
        .collect();
    if logs.is_none() && settings.is_none() && sandboxed.is_empty() {
        return Err("no logs yet: start a VR game first".into());
    }
    // Windows' tar writes zips; GNU tar does not, so Linux gets a gzipped tar.
    let name = if cfg!(windows) { "FoveaXR-logs.zip" } else { "FoveaXR-logs.tar.gz" };
    let out = crate::platform::desktop_dir().ok_or("no home folder")?.join(name);
    let mut cmd = std::process::Command::new("tar");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000); // no console window
    cmd.arg(if cfg!(windows) { "-a" } else { "-z" }).arg("-c").arg("-f").arg(&out);
    if let Some(dir) = &logs {
        cmd.arg("-C").arg(dir.parent().unwrap_or(dir)).arg("logs");
    }
    for (base, rel) in &sandboxed {
        cmd.arg("-C").arg(base).arg(rel);
    }
    if let Some(dir) = settings {
        cmd.arg("-C").arg(dir).arg(".");
    }
    if !cmd.status().map_err(|e| e.to_string())?.success() {
        return Err("the zip could not be written".into());
    }
    crate::platform::reveal(&out);
    Ok(out)
}

/// What the GPU-saved card shows for the running game.
pub struct Readout {
    pub text: String,
    pub ms: f32,
    pub pct: f32,
    pub valid: bool,
}

/// Frames a game may run before "no eye pass yet" is said of it (a loading screen has none).
const SETTLED_FRAMES: u64 = 600;

/// From the stats games publish: (process alive, stats) pairs. It says what is true of the running game now: that
/// it is foveated at all, and whether eye tracking reaches it, not only what the switches ask for. `no_layer`: the
/// OpenXR layer is not registered (Windows), so no OpenXR game will ever show up here.
pub fn readout(slots: &[(bool, fov_shm::Stats)], settings: &AppSettings, no_layer: bool) -> Readout {
    let none = |text: String| Readout { text, ms: 0.0, pct: 0.0, valid: false };
    let Some(s) = slots.iter().filter(|(alive, _)| *alive).map(|(_, s)| s).max_by_key(|s| s.frames) else {
        return none(if no_layer {
            "Not installed: FoveaXR's OpenXR layer is not registered for this Windows user, so OpenXR games start \
             without it. Run Install.cmd from the folder you unzipped."
                .into()
        } else {
            "No game running. Start a VR game: the saving shows here once you compare with Ctrl+F9.".into()
        });
    };
    let exe = s.exe();
    if let Some(why) = s.inactive_reason() {
        return none(format!("{exe}: not foveated, {why}."));
    }
    if !settings.enabled {
        return none(format!("{exe}: FoveaXR is in this game, switched off."));
    }
    // (An older core in a game never counts eye passes, only the foveated ones.)
    if s.frames > SETTLED_FRAMES && s.eye_passes == 0 && s.rings_bound == 0 {
        return none(format!(
            "{exe}: FoveaXR is in this game, but found no eye pass to foveate: the game renders in a way it does \
             not recognise yet. Export logs (Settings) and report the game."
        ));
    }
    let eyes = s.gaze_valid_pct >= 50.0;
    let mode = match (settings.eye_tracked, eyes) {
        (true, true) => "eye-tracked",
        (true, false) => "Fixed for now: no eye tracking reaches this game",
        (false, true) => "Fixed (eye tracking is available here)",
        (false, false) => "Fixed",
    };
    if s.eye_ms_on > 0.0 && s.eye_ms_off > 0.0 {
        let ms = s.eye_ms_off - s.eye_ms_on;
        return Readout { text: format!("{exe}, {mode}"), ms, pct: 100.0 * ms / s.eye_ms_off, valid: true };
    }
    none(format!("{exe}: foveated, {mode}. Press Ctrl+F9 twice in VR to measure off against on."))
}

enum Done {
    Scan(Scan),
    Action {
        id: usize,
        result: Result<String, String>,
    },
    Export(Result<PathBuf, String>),
    Added(Result<steam::Game, String>),
    /// A version newer than this one is out.
    Update(String),
}

struct App {
    /// Every shared memory games see (see `mappings`): settings go to each, stats come from each.
    shm: Vec<fov_shm::Mapping>,
    settings: AppSettings,
    entries: Vec<Entry>,
    /// 0 looking, 1 no Steam, 2 no VR games, 3 listed.
    state: i32,
    search: String,
    filter: Filter,
    by_played: bool,
    toasts: i32,
    /// Windows: the OpenXR layer is not registered for this user (see `Entry::no_layer`).
    no_layer: bool,
}

/// A game's OpenVR install state, and on Linux the OpenXR layer state in its Proton prefix.
fn states(game: &steam::Game) -> (State, Option<State>) {
    let vr = openvr::state(&game.openvr, &openvr::load());
    let xr = (cfg!(unix) && game.openvr.is_empty())
        .then(|| crate::proton::state(&game.prefix, &layer_manifest(game.sandbox), &crate::proton::load()));
    (vr, xr)
}

/// A custom preset as the window holds it: degrees, and 0 or 1 for each ring's rate choice.
fn to_ui(c: Custom) -> fov_ui::CustomPreset {
    fov_ui::CustomPreset {
        inner: i32::try_from(c.inner).unwrap_or(0),
        mid: i32::try_from(c.mid).unwrap_or(0),
        mid_rate: i32::from(c.mid_rate != fov_shm::rate::R1X1),
        edge_rate: i32::from(c.edge_rate != fov_shm::rate::R2X2),
    }
}

fn from_ui(c: &fov_ui::CustomPreset) -> Custom {
    Custom {
        inner: u32::try_from(c.inner).unwrap_or(0),
        mid: u32::try_from(c.mid).unwrap_or(0),
        mid_rate: if c.mid_rate == 0 { fov_shm::rate::R1X1 } else { fov_shm::rate::R2X2 },
        edge_rate: if c.edge_rate == 0 { fov_shm::rate::R2X2 } else { fov_shm::rate::R4X4 },
    }
    .clamped()
}

/// Saves the settings, then tells every running game: the file first, as a game reads its own preset from it when
/// the shared settings change.
fn push(ui: &fov_ui::MainWindow, a: &mut App) {
    if let Err(e) = a.settings.save() {
        toast(ui, a, format!("Settings not saved: {e}"));
    }
    for m in &a.shm {
        m.write_settings(&a.settings.to_shm());
    }
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn show_rows(ui: &fov_ui::MainWindow, app: &App, rows: &VecModel<fov_ui::GameRow>) {
    let list = games::rows(&app.entries, &app.settings, &app.search, app.filter, app.by_played, now());
    let list: Vec<_> = list
        .into_iter()
        .map(|r| fov_ui::GameRow {
            id: r.id,
            header: r.header,
            name: SharedString::from(r.name),
            api: SharedString::from(r.api),
            badge: SharedString::from(r.badge),
            badge_kind: r.badge_kind,
            detail: SharedString::from(r.detail),
            action: SharedString::from(r.action),
            primary: r.primary,
            can_act: r.can_act,
            busy: r.busy,
            removable: r.removable,
            preset: r.preset,
            preset_name: r.preset_name.into(),
            custom: to_ui(r.custom),
        })
        .collect();
    // Row by row, only what changed: replacing the whole model empties the list for a moment, and a list scrolled
    // down jumped back to its top on every click of a row's button.
    for (i, row) in list.iter().enumerate() {
        match rows.row_data(i) {
            Some(old) if old == *row => {}
            Some(_) => rows.set_row_data(i, row.clone()),
            None => rows.push(row.clone()),
        }
    }
    for i in (list.len()..rows.row_count()).rev() {
        rows.remove(i);
    }
    ui.set_games_state(app.state);
    ui.set_games_note(games::note(&app.entries, &app.settings).into());
}

fn toast(ui: &fov_ui::MainWindow, app: &mut App, text: String) {
    app.toasts += 1;
    ui.set_toast(text.into());
    ui.set_toast_count(app.toasts);
}

pub fn run() -> Result<(), String> {
    let settings = AppSettings::load();
    let shm = mappings()?;
    for m in &shm {
        m.write_settings(&settings.to_shm());
    }
    let ui = fov_ui::MainWindow::new().map_err(|e| e.to_string())?;
    ui.global::<fov_ui::Mode>().set_reduce_motion(!crate::platform::animations_enabled());
    ui.global::<fov_ui::Mode>().set_theme(i32::try_from(settings.theme).unwrap_or(0));
    ui.set_enabled(settings.enabled);
    ui.set_mode(i32::from(settings.eye_tracked));
    ui.set_preset(i32::try_from(settings.preset).unwrap_or(1));
    ui.set_custom(to_ui(settings.custom));
    ui.set_tint(settings.debug_tint);
    ui.set_update_check(settings.update_check);
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    ui.set_linux(cfg!(unix));
    let app = Rc::new(RefCell::new(App {
        shm,
        settings,
        entries: vec![],
        state: 0,
        search: String::new(),
        filter: Filter::All,
        by_played: false,
        toasts: 0,
        no_layer: !crate::platform::openxr_layer_registered(),
    }));
    let rows = Rc::new(VecModel::<fov_ui::GameRow>::default());
    ui.set_games(ModelRc::from(Rc::clone(&rows)));
    let (tx, rx) = mpsc::channel::<Done>();
    // Once at start, and again when the switch in Settings is turned on.
    let look_for_update = {
        let tx = tx.clone();
        move || {
            let tx = tx.clone();
            crate::update::check(move |version| {
                let _ = tx.send(Done::Update(version));
            });
        }
    };
    if app.borrow().settings.update_check {
        look_for_update();
    }

    // Settings: saved on every change and live in every running game at once.
    let save = {
        let (ui, app, rows) = (ui.as_weak(), Rc::clone(&app), Rc::clone(&rows));
        move || {
            let Some(ui) = ui.upgrade() else { return };
            let mut a = app.borrow_mut();
            a.settings.enabled = ui.get_enabled();
            a.settings.eye_tracked = ui.get_mode() == 1;
            a.settings.preset = u32::try_from(ui.get_preset()).unwrap_or(fov_shm::preset::MEDIUM);
            a.settings.custom = from_ui(&ui.get_custom());
            a.settings.debug_tint = ui.get_tint();
            let check = ui.get_update_check();
            if check != a.settings.update_check {
                a.settings.update_check = check;
                if check {
                    look_for_update();
                } else {
                    // Off: what an earlier answer offered goes too.
                    ui.set_update_version("".into());
                }
            }
            a.settings.theme = u32::try_from(ui.global::<fov_ui::Mode>().get_theme()).unwrap_or(0);
            push(&ui, &mut a);
            show_rows(&ui, &a, &rows);
        }
    };
    let save = Rc::new(save);
    // Copy a preset: Low, Medium or High into the custom one.
    ui.on_copy_preset({
        let (ui, save) = (ui.as_weak(), Rc::clone(&save));
        move |p| {
            if let Some(ui) = ui.upgrade() {
                ui.set_custom(to_ui(Custom::of(u32::try_from(p).unwrap_or(fov_shm::preset::MEDIUM))));
            }
            save();
        }
    });
    // A game's own preset: live in the game if it runs, kept for its next start if not.
    let set_game_preset = {
        let (ui, app, rows) = (ui.as_weak(), Rc::clone(&app), Rc::clone(&rows));
        move |id: i32, pick: &dyn Fn(Option<GamePreset>, &AppSettings) -> Option<GamePreset>| {
            let Some(ui) = ui.upgrade() else { return };
            let Ok(id) = usize::try_from(id) else { return };
            let mut a = app.borrow_mut();
            let Some(exes) = a.entries.get(id).map(|e| e.game.exes.clone()).filter(|x| !x.is_empty()) else { return };
            let preset = pick(a.settings.game_preset(&exes), &a.settings);
            a.settings.set_game_preset(&exes, preset);
            push(&ui, &mut a);
            show_rows(&ui, &a, &rows);
        }
    };
    let set_game_preset = Rc::new(set_game_preset);
    ui.on_game_preset({
        let set = Rc::clone(&set_game_preset);
        move |id, choice| {
            set(id, &|own, s| match choice {
                1..=3 => Some(GamePreset::Stock(u32::try_from(choice - 1).unwrap_or(fov_shm::preset::MEDIUM))),
                4 => Some(GamePreset::Custom(games::custom_start(own, s))),
                _ => None,
            });
        }
    });
    ui.on_game_custom({
        let set = Rc::clone(&set_game_preset);
        move |id, custom| set(id, &|_, _| Some(GamePreset::Custom(from_ui(&custom))))
    });
    ui.on_changed({
        let save = Rc::clone(&save);
        move || save()
    });
    ui.on_theme_picked({
        let (ui, save) = (ui.as_weak(), Rc::clone(&save));
        move |i| {
            if let Some(ui) = ui.upgrade() {
                ui.global::<fov_ui::Mode>().set_theme(i);
            }
            save();
        }
    });
    ui.on_export_logs({
        let (ui, tx) = (ui.as_weak(), tx.clone());
        move || {
            if let Some(ui) = ui.upgrade() {
                ui.set_exporting(true);
            }
            let tx = tx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(Done::Export(export_logs()));
            });
        }
    });
    ui.on_open_url(|url| crate::platform::open_url(&url));

    // Games list: search, filter and sort are re-applied on each change; the list itself is scanned once.
    let refilter = {
        let (ui, app, rows) = (ui.as_weak(), Rc::clone(&app), Rc::clone(&rows));
        move || {
            if let Some(ui) = ui.upgrade() {
                let mut a = app.borrow_mut();
                a.search = ui.get_search().to_string();
                a.filter = Filter::from_index(ui.get_filter());
                a.by_played = ui.get_sort() == 1;
                show_rows(&ui, &a, &rows);
            }
        }
    };
    let refilter = Rc::new(refilter);
    ui.on_search_edited({
        let f = Rc::clone(&refilter);
        move |_| f()
    });
    ui.on_filter_picked({
        let (ui, f) = (ui.as_weak(), Rc::clone(&refilter));
        move |i| {
            if let Some(ui) = ui.upgrade() {
                ui.set_filter(i);
            }
            f();
        }
    });
    ui.on_sort_picked({
        let (ui, f) = (ui.as_weak(), Rc::clone(&refilter));
        move |i| {
            if let Some(ui) = ui.upgrade() {
                ui.set_sort(i);
            }
            f();
        }
    });
    ui.on_game_action({
        let (ui, app, rows, tx) = (ui.as_weak(), Rc::clone(&app), Rc::clone(&rows), tx.clone());
        move |id| {
            let Some(ui) = ui.upgrade() else { return };
            let Ok(id) = usize::try_from(id) else { return };
            let mut a = app.borrow_mut();
            let settings = a.settings.clone();
            let Some(e) = a.entries.get_mut(id).filter(|e| !e.busy && e.game.block.is_none()) else { return };
            let name = e.game.name.clone();
            if let (true, Some(xr)) = (e.game.openvr.is_empty(), e.xr) {
                // Linux OpenXR: the layer goes into the game's Proton prefix, off the UI thread.
                e.busy = true;
                let (pfx, sandbox) = (e.game.prefix.clone(), e.game.sandbox);
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let _one = action_lock();
                    let manifest = layer_manifest(sandbox);
                    let result = if xr == State::On {
                        crate::proton::disable(&pfx, &manifest).map(|()| format!("{name}: disabled"))
                    } else {
                        copy_for(sandbox)
                            .and_then(|()| crate::proton::enable(&pfx, &manifest, now()))
                            .map(|()| format!("{name}: enabled. Start the game to use it"))
                    };
                    // A sandbox's copy of the layer goes with its last game (or stays out after a failed enable).
                    let _ = crate::proton::prune_copies();
                    let _ = tx.send(Done::Action { id, result: result.map_err(|e| format!("{name}: {e}")) });
                });
            } else if e.game.openvr.is_empty() {
                // OpenXR: a per-game switch in the settings, no files touched.
                let exes = e.game.exes.clone();
                let off = exes.iter().any(|x| settings.off_games.contains(x));
                if off {
                    a.settings.off_games.retain(|x| !exes.contains(x));
                } else {
                    a.settings.off_games.extend(exes);
                }
                let msg = if off {
                    format!("{name}: on from its next start")
                } else {
                    format!("{name}: off from its next start")
                };
                let msg = match a.settings.save() {
                    Ok(()) => msg,
                    Err(e) => format!("Not saved: {e}"),
                };
                toast(&ui, &mut a, msg);
            } else {
                // OpenVR: files move in the game folder, off the UI thread. On Linux a game that ships OpenXR too
                // may render through it, so the layer goes into its Proton prefix with the proxy (Windows has one
                // layer for every game).
                e.busy = true;
                let (dlls, on) = (e.game.openvr.clone(), e.vr == State::On);
                let xr_pfx = (cfg!(unix) && e.game.openxr && !e.game.added).then(|| e.game.prefix.clone());
                let sandbox = e.game.sandbox;
                let tx = tx.clone();
                std::thread::spawn(move || {
                    let _one = action_lock();
                    let manifest = layer_manifest(sandbox);
                    // The prefix first: it refuses while the game runs, before anything else has changed, so the
                    // two parts are never left half on.
                    let result = if on {
                        xr_pfx
                            .map_or(Ok(()), |p| crate::proton::disable(&p, &manifest))
                            .and_then(|()| openvr::disable(&dlls))
                            .map(|()| format!("{name}: disabled, its own openvr_api.dll is back"))
                    } else {
                        // A sandbox's copy holds the profiles the proxy reads too.
                        copy_for(sandbox)
                            .and_then(|()| match &xr_pfx {
                                // No prefix yet (never started): the OpenVR part only, as before.
                                Some(p) if p.join("user.reg").exists() => crate::proton::enable(p, &manifest, now()),
                                _ => Ok(()),
                            })
                            .and_then(|()| openvr::enable(&dlls, &proxy_dll()))
                            .map(|()| format!("{name}: enabled. Start the game to use it"))
                    };
                    let _ = crate::proton::prune_copies();
                    let _ = tx.send(Done::Action { id, result: result.map_err(|e| format!("{name}: {e}")) });
                });
            }
            show_rows(&ui, &a, &rows);
        }
    });
    // Add game: a folder the Steam scan does not list. The folder is read off the UI thread.
    ui.on_add_game({
        let tx = tx.clone();
        move || {
            let Some(dir) =
                rfd::FileDialog::new().set_title("Pick the folder of a VR game FoveaXR did not find").pick_folder()
            else {
                return;
            };
            let tx = tx.clone();
            std::thread::spawn(move || {
                let profiles = steam::Profiles::load(&app_dir());
                let _ = tx.send(Done::Added(steam::folder(&dir, &profiles)));
            });
        }
    });
    // Remove from list: forgets a folder added by hand; the game itself is not touched.
    ui.on_game_remove({
        let (ui, app, rows) = (ui.as_weak(), Rc::clone(&app), Rc::clone(&rows));
        move |id| {
            let Some(ui) = ui.upgrade() else { return };
            let Ok(id) = usize::try_from(id) else { return };
            let mut a = app.borrow_mut();
            // Rows are addressed by index: none may move while a game's files are being changed.
            if a.entries.iter().any(|e| e.busy) {
                return;
            }
            let Some(e) = a.entries.get(id).filter(|e| e.game.added && e.vr != State::On) else { return };
            let (name, dir) = (e.game.name.clone(), e.game.dir.clone());
            let kept: Vec<PathBuf> = crate::settings::added().into_iter().filter(|d| *d != dir).collect();
            let msg = match crate::settings::set_added(&kept) {
                Ok(()) => {
                    a.entries.remove(id);
                    if a.entries.is_empty() {
                        a.state = 2;
                    }
                    format!("Removed {name} from the list")
                }
                Err(e) => format!("Not removed: {e}"),
            };
            toast(&ui, &mut a, msg);
            show_rows(&ui, &a, &rows);
        }
    });
    std::thread::spawn({
        let tx = tx.clone();
        move || {
            // An update of the app brings a new proxy: the games enabled before get it (those not running now).
            openvr::refresh(&proxy_dll());
            // And the copies of the layer that games of Flatpak or Snap Steam load.
            crate::proton::refresh_copies(&layer_files());
            let profiles = steam::Profiles::load(&app_dir());
            let _ = tx.send(Done::Scan(steam::scan(&profiles, &crate::settings::added())));
        }
    });

    // No tray (a Linux desktop without a StatusNotifier host): the window is the app, and closing it quits.
    let tray = tray::Tray::new().inspect_err(|e| eprintln!("no tray icon: {e}")).ok();
    if tray.is_none() {
        ui.window().on_close_requested(|| {
            let _ = slint::quit_event_loop();
            slint::CloseRequestResponse::HideWindow
        });
    }
    // A game counts as running while its frame count moves (its process id is a Wine id on Linux, not checkable).
    let mut beats: std::collections::HashMap<(u32, String), (u64, std::time::Instant)> = Default::default();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(250), {
        let (ui, app, rows) = (ui.as_weak(), Rc::clone(&app), Rc::clone(&rows));
        move || {
            let Some(ui) = ui.upgrade() else { return };
            match tray.as_ref().and_then(tray::Tray::poll) {
                Some(tray::Command::Open) => {
                    let _ = ui.show();
                }
                Some(tray::Command::Quit) => {
                    let _ = slint::quit_event_loop();
                }
                None => {}
            }
            let mut a = app.borrow_mut();
            while let Ok(done) = rx.try_recv() {
                match done {
                    Done::Scan(Scan::NoSteam) => a.state = 1,
                    Done::Scan(Scan::Games(found)) => {
                        a.state = if found.is_empty() { 2 } else { 3 };
                        let no_layer = a.no_layer;
                        a.entries = found
                            .into_iter()
                            .map(|game| {
                                let (vr, xr) = states(&game);
                                Entry { game, vr, xr, no_layer, busy: false }
                            })
                            .collect();
                    }
                    Done::Action { id, result } => {
                        if let Some(e) = a.entries.get_mut(id) {
                            e.busy = false;
                            (e.vr, e.xr) = states(&e.game);
                        }
                        let msg = result.unwrap_or_else(|e| {
                            // A running game holds its DLLs: a sharing violation, or access denied for a loaded one.
                            if e.contains("os error 32") || e.contains("os error 5)") {
                                format!("{e}. Close the game and try again")
                            } else {
                                e
                            }
                        });
                        toast(&ui, &mut a, msg);
                    }
                    Done::Added(Ok(game)) => {
                        let same =
                            |d: &Path| d.canonicalize().ok().is_some_and(|d| game.dir.canonicalize().ok() == Some(d));
                        let msg = if let Some(e) = a.entries.iter().find(|e| same(&e.game.dir)) {
                            format!("{} is already in the list", e.game.name)
                        } else {
                            let mut dirs = crate::settings::added();
                            dirs.push(game.dir.clone());
                            match crate::settings::set_added(&dirs) {
                                Ok(()) => {
                                    let msg = format!("Added {}. Use FoveaXR only in single-player games", game.name);
                                    let (vr, xr) = states(&game);
                                    let no_layer = a.no_layer;
                                    a.entries.push(Entry { game, vr, xr, no_layer, busy: false });
                                    a.state = 3;
                                    msg
                                }
                                Err(e) => format!("Not added: {e}"),
                            }
                        };
                        toast(&ui, &mut a, msg);
                    }
                    Done::Added(Err(e)) => toast(&ui, &mut a, e),
                    // Switched off while the answer was on its way: it is not shown.
                    Done::Update(version) => {
                        if a.settings.update_check {
                            ui.set_update_url(crate::update::page(&version).into());
                            ui.set_update_version(version.into());
                        }
                    }
                    Done::Export(result) => {
                        ui.set_exporting(false);
                        let msg = match result {
                            Ok(p) => {
                                format!("Saved {}", p.file_name().map(|f| f.to_string_lossy()).unwrap_or_default())
                            }
                            Err(e) => format!("Export failed: {e}"),
                        };
                        toast(&ui, &mut a, msg);
                    }
                }
                show_rows(&ui, &a, &rows);
            }
            let now = std::time::Instant::now();
            let slots: Vec<_> = a
                .shm
                .iter()
                .flat_map(fov_shm::Mapping::stats)
                .map(|(pid, s)| {
                    let beat = beats.entry((pid, s.exe())).or_insert((s.frames, now));
                    if beat.0 != s.frames {
                        *beat = (s.frames, now);
                    }
                    (now.duration_since(beat.1) < Duration::from_secs(3) && s.frames > 0, s)
                })
                .collect();
            let r = readout(&slots, &a.settings, a.no_layer);
            ui.set_status(r.text.into());
            ui.set_saved_ms(r.ms);
            ui.set_saved_pct(r.pct);
            ui.set_saved_valid(r.valid);
        }
    });
    show_rows(&ui, &app.borrow(), &rows);
    ui.show().map_err(|e| e.to_string())?;
    // Closing the window hides it; the app lives in the tray until Quit.
    slint::run_event_loop_until_quit().map_err(|e| e.to_string())
}
