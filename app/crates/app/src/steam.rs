// Copyright (C) 2026 EncidXVII
// SPDX-License-Identifier: GPL-3.0-or-later

//! Installed Steam games that run in VR: found by the VR runtime DLLs they ship (openvr_api.dll, openxr_loader.dll).

use std::path::{Path, PathBuf};

use crate::platform::Sandbox;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    AntiCheat,
    NativeFoveation,
}

#[derive(Clone, Debug)]
pub struct Game {
    pub app_id: u32,
    pub name: String,
    /// Unix time Steam last started it, 0 if never.
    pub last_played: u64,
    /// 64-bit openvr_api.dll files (the proxy is 64-bit only).
    pub openvr: Vec<PathBuf>,
    pub openxr: bool,
    /// Its only OpenXR loader came with a VR mod (a BepInEx plugin, PortXR): a flat game played in VR through the mod.
    /// The layer runs there as in any OpenXR game, so it is listed, and can be turned off, like one.
    pub vr_mod: bool,
    /// Lowercase exe names in the game's top two folder levels.
    pub exes: Vec<String>,
    pub block: Option<Block>,
    /// The Proton prefix (steamapps/compatdata/<appid>/pfx); Linux only, it may not exist yet.
    pub prefix: PathBuf,
    /// The game's folder.
    pub dir: PathBuf,
    /// Added by hand (Add game), not found in a Steam library: it can be removed from the list.
    pub added: bool,
    /// Listed by Flatpak or Snap Steam: its games load FoveaXR's files from the sandbox's own folder.
    pub sandbox: Option<Sandbox>,
}

/// Exe names and app ids of a profile list (`exe = "..."`, `steam_app_id = N`).
#[derive(Default)]
pub struct List {
    exes: Vec<String>,
    ids: Vec<u32>,
}

impl List {
    pub fn parse(text: &str) -> Self {
        let mut l = Self::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = value.trim().trim_matches('"');
            match key.trim() {
                "exe" => l.exes.push(value.to_lowercase()),
                "steam_app_id" => l.ids.extend(value.parse::<u32>().ok()),
                _ => {}
            }
        }
        l
    }

    fn has(&self, game: &Game) -> bool {
        self.ids.contains(&game.app_id) || game.exes.iter().any(|e| self.exes.contains(e))
    }
}

pub struct Profiles {
    pub anticheat: List,
    pub native: List,
}

impl Profiles {
    /// profiles/ beside the app (installed), or in the repository (development builds in target/).
    pub fn load(app_dir: &Path) -> Self {
        let read = |name: &str| {
            [app_dir.join("profiles"), app_dir.join("../../profiles")]
                .iter()
                .find_map(|d| std::fs::read_to_string(d.join(name)).ok())
                .map(|t| List::parse(&t))
                .unwrap_or_default()
        };
        Self { anticheat: read("blocklist_anticheat.toml"), native: read("native_foveation.toml") }
    }
}

/// Quoted value of `"key"` on a line of Valve's KeyValues text, with \\ unescaped.
fn kv(line: &str, key: &str) -> Option<String> {
    let rest = line.trim().strip_prefix(&format!("\"{key}\""))?;
    let v = rest.trim().strip_prefix('"')?.strip_suffix('"')?;
    Some(v.replace("\\\\", "\\"))
}

/// A Steam install's libraries, as the host sees them (a sandboxed Steam writes them as its sandbox sees them), each
/// once.
fn libraries(root: &Path, sandbox: Option<Sandbox>) -> Vec<PathBuf> {
    let text = std::fs::read_to_string(root.join("steamapps").join("libraryfolders.vdf")).unwrap_or_default();
    let mut written: Vec<PathBuf> = text.lines().filter_map(|l| kv(l, "path")).map(PathBuf::from).collect();
    if written.is_empty() {
        written.push(root.to_path_buf());
    }
    let mut libs: Vec<PathBuf> = Vec::new();
    for lib in written {
        let lib = sandbox.map_or_else(|| lib.clone(), |s| s.host_path(&lib));
        let lib = lib.canonicalize().unwrap_or(lib);
        if !libs.contains(&lib) {
            libs.push(lib);
        }
    }
    libs
}

/// The sandboxed Steam whose games use this path (a game's DLL, a Proton prefix), if any: the one whose library
/// holds it. A game added by hand lies in no library: it is taken as a sandboxed Steam's when it is in that sandbox's
/// home, or when that Steam is the only one on this PC, so its proxy finds FoveaXR's files in the sandbox's copy.
pub fn sandbox_of(path: &Path) -> Option<Sandbox> {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let roots = crate::platform::steam_roots();
    if let Some((_, lib_of)) =
        roots.iter().find(|(root, s)| libraries(root, *s).iter().any(|lib| path.starts_with(lib)))
    {
        return *lib_of;
    }
    if let Some(s) = Sandbox::ALL.into_iter().find(|s| s.home().is_some_and(|h| path.starts_with(h))) {
        return Some(s);
    }
    match roots.first() {
        Some((_, Some(s))) if roots.iter().all(|(_, other)| *other == Some(*s)) => Some(*s),
        _ => None,
    }
}

fn is_x64(dll: &Path) -> bool {
    let Ok(b) = std::fs::read(dll) else { return false };
    let Some(pe) = b.get(0x3c..0x40).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize) else {
        return false;
    };
    b.get(pe + 4..pe + 6) == Some(&[0x64, 0x86])
}

fn has_anticheat(dir: &Path) -> bool {
    let hit = |name: &str| {
        let n = name.to_lowercase();
        n.starts_with("easyanticheat")
            || n.starts_with("battleye")
            || n.starts_with("beservice")
            || n.starts_with("beclient")
            || n == "start_protected_game.exe"
    };
    let names = |d: &Path| -> Vec<(String, bool)> {
        std::fs::read_dir(d)
            .map(|r| r.flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.path().is_dir())).collect())
            .unwrap_or_default()
    };
    names(dir).iter().any(|(n, is_dir)| hit(n) || (*is_dir && names(&dir.join(n)).iter().any(|(m, _)| hit(m))))
}

/// The runtime DLLs and exes of one game folder. Folder by folder, the nearest first: the DLLs sit near the top, so
/// the bound on how much is read (big games have many files) cuts deep data and never them. Deepest first, a game
/// with 130,000 files ran out before its `bin\win64` was read.
fn inspect(dir: &Path, game: &mut Game) {
    let mut queue = std::collections::VecDeque::from([(dir.to_path_buf(), 0)]);
    let mut visited = 0;
    let (mut own, mut modded) = (false, false);
    'walk: while let Some((d, depth)) = queue.pop_front() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        let entries: Vec<_> = entries.flatten().collect();
        // A loader under BepInEx, or in or beside a PortXR folder, came with a mod that plays a flat game in VR.
        let folder = d.strip_prefix(dir).unwrap_or(&d).to_string_lossy().to_lowercase();
        let mod_folder = folder.contains("bepinex")
            || folder.contains("portxr")
            || entries.iter().any(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case("portxr"));
        let extras =
            ["redist", "installer", "prereq", "directx", "dotnet", "easyanticheat"].iter().any(|x| folder.contains(x));
        for e in entries {
            visited += 1;
            if visited > 50_000 {
                break 'walk;
            }
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_lowercase();
            if p.is_dir() {
                if depth < 7 {
                    queue.push_back((p, depth + 1));
                }
            } else if name == "openvr_api.dll" && is_x64(&p) {
                game.openvr.push(p);
            } else if name == "openxr_loader.dll" {
                if mod_folder {
                    modded = true;
                } else {
                    own = true;
                }
            // Many games run from deeper than their top folder (Unreal's <Project>\Binaries\Win64, a bin\x64, a
            // Products\<name>): without those, Turn off and a game's own preset would name only the launcher at the
            // top and never match the game. Installers and runtimes that ship along are left out: several games
            // carry the same ones, and would then share a switch.
            } else if (depth <= 1 || name.ends_with("-shipping.exe") || !(extras || bundled(&name)))
                && name.ends_with(".exe")
                && !name.contains("crash")
                && !name.starts_with("unins")
                // A name once: games keep the same exe in two folders (a 32-bit and a 64-bit one).
                && !game.exes.contains(&name)
            {
                game.exes.push(name);
            }
        }
    }
    game.openxr = own || modded;
    game.vr_mod = modded && !own;
}

/// An exe that came along with a game and is not the game: a setup, a runtime, a helper process.
fn bundled(name: &str) -> bool {
    [
        "setup",
        "install",
        "redist",
        "dxwebsetup",
        "helper",
        "launcher",
        "updater",
        "report",
        "handler",
        "cefprocess",
        "subprocess",
    ]
    .iter()
    .any(|x| name.contains(x))
}

/// App ids Steam itself lists as VR overlays (`steam.overlay.<id>` in its config\steamapps.vrmanifest): tools drawn
/// over games (a desktop view, body tracking), with no eye passes to foveate.
fn overlay_ids(manifest: &str) -> Vec<u32> {
    manifest.split("\"steam.overlay.").skip(1).filter_map(|rest| rest.split('"').next()?.parse().ok()).collect()
}

pub enum Scan {
    NoSteam,
    Games(Vec<Game>),
}

/// Its blocks, from the lists and the folder; None when it ships no VR runtime DLL (a flat game, a tool).
fn classify(mut game: Game, profiles: &Profiles) -> Option<Game> {
    inspect(&game.dir.clone(), &mut game);
    if game.openvr.is_empty() && !game.openxr {
        return None;
    }
    game.block = if profiles.anticheat.has(&game) || has_anticheat(&game.dir) {
        Some(Block::AntiCheat)
    } else if profiles.native.has(&game) {
        Some(Block::NativeFoveation)
    } else {
        None
    };
    Some(game)
}

/// A game folder picked with Add game: a VR game from another store, or a copy outside Steam. Slow (walks the
/// folder): call off the UI thread.
pub fn folder(dir: &Path, profiles: &Profiles) -> Result<Game, String> {
    let name = dir.file_name().map_or_else(|| dir.display().to_string(), |n| n.to_string_lossy().into_owned());
    let game = Game {
        app_id: 0,
        name,
        last_played: 0,
        openvr: vec![],
        openxr: false,
        vr_mod: false,
        exes: vec![],
        block: None,
        prefix: PathBuf::new(),
        dir: dir.to_path_buf(),
        added: true,
        // Linux: the Steam that runs it, when that is Flatpak's or Snap's.
        sandbox: if cfg!(unix) { sandbox_of(dir) } else { None },
    };
    let game = classify(game, profiles).ok_or_else(|| {
        format!("No VR game in {}: FoveaXR looks for openvr_api.dll or openxr_loader.dll in it", dir.display())
    })?;
    // Linux: an OpenXR game's layer goes into its Proton prefix, which only Steam's own games have.
    if cfg!(unix) && game.openvr.is_empty() {
        return Err(format!("{} is an OpenXR game: outside Steam, FoveaXR can't find its Wine prefix", game.name));
    }
    Ok(game)
}

/// Installed games with a VR runtime DLL, and the folders added by hand, sorted by name. Slow (walks game folders):
/// call off the UI thread.
pub fn scan(profiles: &Profiles, added: &[PathBuf]) -> Scan {
    // Not games: SteamVR, Steamworks redistributables, and overlay tools that ship openvr_api.dll.
    const SKIP: [u32; 4] = [250_820, 228_980, 1_009_850, 1_173_510];
    let roots = crate::platform::steam_roots();
    if roots.is_empty() && added.is_empty() {
        return Scan::NoSteam;
    }
    let overlays: Vec<u32> = roots
        .iter()
        .flat_map(|(r, _)| {
            overlay_ids(&std::fs::read_to_string(r.join("config").join("steamapps.vrmanifest")).unwrap_or_default())
        })
        .collect();
    let mut libs: Vec<(PathBuf, Option<Sandbox>)> = Vec::new();
    for (root, sandbox) in &roots {
        for lib in libraries(root, *sandbox) {
            if !libs.iter().any(|(l, _)| *l == lib) {
                libs.push((lib, *sandbox));
            }
        }
    }
    let mut games = Vec::new();
    for (lib, sandbox) in libs {
        let apps = lib.join("steamapps");
        let Ok(entries) = std::fs::read_dir(&apps) else { continue };
        for e in entries.flatten() {
            let file = e.file_name().to_string_lossy().into_owned();
            if !file.starts_with("appmanifest_") || !file.ends_with(".acf") {
                continue;
            }
            let text = std::fs::read_to_string(e.path()).unwrap_or_default();
            let field = |k: &str| text.lines().find_map(|l| kv(l, k));
            let (Some(id), Some(name), Some(install)) = (field("appid"), field("name"), field("installdir")) else {
                continue;
            };
            let app_id = id.parse().unwrap_or(0);
            if SKIP.contains(&app_id) || overlays.contains(&app_id) {
                continue;
            }
            let dir = apps.join("common").join(install);
            let last_played = field("LastPlayed").and_then(|v| v.parse().ok()).unwrap_or(0);
            let prefix = apps.join("compatdata").join(id.as_str()).join("pfx");
            let game = Game {
                app_id,
                name,
                last_played,
                openvr: vec![],
                openxr: false,
                vr_mod: false,
                exes: vec![],
                block: None,
                prefix,
                dir,
                added: false,
                sandbox,
            };
            games.extend(classify(game, profiles));
        }
    }
    // A folder added by hand that Steam lists too is shown once, as Steam's.
    let same = |a: &Path, b: &Path| a.canonicalize().ok().is_some_and(|a| b.canonicalize().ok() == Some(a));
    for dir in added {
        if !games.iter().any(|g| same(&g.dir, dir))
            && let Ok(game) = folder(dir, profiles)
        {
            games.push(game);
        }
    }
    games.sort_by_key(|g| g.name.to_lowercase());
    Scan::Games(games)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyvalues_lines() {
        assert_eq!(kv("\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"", "path").as_deref(), Some("D:\\SteamLibrary"));
        assert_eq!(kv("\t\"appid\"\t\t\"620980\"", "appid").as_deref(), Some("620980"));
        assert_eq!(kv("\t\"name\"\t\t\"x\"", "appid"), None);
    }

    #[test]
    fn profile_lists() {
        let l = List::parse("[[game]]\nname = \"VRChat\"\nexe = \"VRChat.exe\"\nsteam_app_id = 438100\n");
        let game = |id, exe: &str| Game {
            app_id: id,
            name: String::new(),
            last_played: 0,
            openvr: vec![],
            openxr: true,
            vr_mod: false,
            exes: vec![exe.into()],
            block: None,
            prefix: PathBuf::new(),
            dir: PathBuf::new(),
            added: false,
            sandbox: None,
        };
        assert!(l.has(&game(438_100, "x.exe")));
        assert!(l.has(&game(1, "vrchat.exe")));
        assert!(!l.has(&game(1, "other.exe")));

        // The shipped list of games that foveate themselves: each found by app id (a Steam copy) and by exe name.
        let native = List::parse(include_str!("../../../../profiles/native_foveation.toml"));
        for (id, exe) in [
            (546_560, "hlvr.exe"),
            (2_537_590, "flightsimulator2024.exe"),
            (266_410, "iracingsim64dx11.exe"),
            (223_750, "dcs.exe"),
            (3_058_630, "assettocorsaevo.exe"),
        ] {
            assert!(native.has(&game(id, "x.exe")), "{id}");
            assert!(native.has(&game(1, exe)), "{exe}");
        }
        assert!(!native.has(&game(438_100, "vrchat.exe")));
    }

    fn inspected(files: &[&str]) -> Game {
        // One folder per call: tests run side by side, and two with as many files shared one.
        static CALLS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let call = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("fov-inspect-{}-{call}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for f in files {
            let p = dir.join(f);
            let _ = std::fs::create_dir_all(p.parent().unwrap_or(&dir));
            let _ = std::fs::write(p, b"");
        }
        let mut game = Game {
            app_id: 1,
            name: String::new(),
            last_played: 0,
            openvr: vec![],
            openxr: false,
            vr_mod: false,
            exes: vec![],
            block: None,
            prefix: PathBuf::new(),
            dir: PathBuf::new(),
            added: false,
            sandbox: None,
        };
        inspect(&dir, &mut game);
        let _ = std::fs::remove_dir_all(&dir);
        game
    }

    #[test]
    fn a_game_that_runs_from_a_deep_folder_is_named_without_what_ships_beside_it() {
        let game = inspected(&[
            "Launcher.exe",
            "Products/elite-64/Game64.exe",
            "Products/elite-32/Game64.exe",
            "Products/elite-64/CrashReporter.exe",
            "_CommonRedist/vcredist/2019/VC_redist.x64.exe",
            "Engine/Extras/Setup/UE4PrereqSetup_x64.exe",
        ]);
        let mut exes = game.exes;
        exes.sort();
        assert_eq!(exes, ["game64.exe", "launcher.exe"]);
    }

    #[test]
    fn a_vr_mod_makes_a_flat_game_an_openxr_game() {
        // Unity through BepInEx, Unreal with the loader beside a PortXR folder, Godot inside one.
        let unity = inspected(&["Game.exe", "BepInEx/plugins/PortXR/openxr_loader.dll"]);
        assert!(unity.openxr && unity.vr_mod && unity.exes == ["game.exe"]);
        let unreal =
            inspected(&["Game/Binaries/Win64/openxr_loader.dll", "Game/Binaries/Win64/PortXR/portxr.log", "a"]);
        assert!(unreal.openxr && unreal.vr_mod);
        let godot = inspected(&["PortXR/openxr_loader.dll", "a", "b", "c"]);
        assert!(godot.openxr && godot.vr_mod);
        // A loader of the game's own makes it a VR game, with or without a mod beside it.
        let own = inspected(&[
            "G_Data/Plugins/x86_64/openxr_loader.dll",
            "BepInEx/plugins/PortXR/openxr_loader.dll",
            "a",
            "b",
        ]);
        assert!(own.openxr && !own.vr_mod);
        let flat = inspected(&["Game.exe", "a", "b", "c", "d", "e"]);
        assert!(!flat.openxr && !flat.vr_mod);
    }

    #[test]
    fn steam_names_the_overlays() {
        let manifest = r#"{"applications":[{"app_key":"steam.app.438100"},{"app_key":"steam.overlay.1173510"},
            {"app_key": "steam.overlay.2370570", "launch_type": "url"}]}"#;
        assert_eq!(overlay_ids(manifest), [1_173_510, 2_370_570]);
        assert!(overlay_ids("").is_empty());
    }
}
