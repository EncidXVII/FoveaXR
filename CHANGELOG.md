# Changelog

## 0.5.7 - 2026-12-17

- Installing or updating FoveaXR no longer switches off other tools' OpenXR layers. The installer emptied the list
  Windows keeps of them for your user before adding its own. If another OpenXR tool stopped working after you
  installed FoveaXR, install that tool again to bring it back.

## 0.5.6 - 2026-12-14

- OpenVR games built on the oldest versions of the API (2015, compositor versions 9 to 11) could crash with FoveaXR
  turned on: it wrapped the wrong function there. It wraps the right one now.

## 0.5.5 - 2026-12-07

- Games that use OpenXR from two places at once no longer crash on start (The 7th Guest VR: the Oculus plugin
  beside Unreal's own OpenXR). SteamVR refuses the second one, and FoveaXR then sent the game's calls to the
  wrong place. It happened with FoveaXR turned off too, as long as it was installed.

## 0.5.4 - 2026-12-07

- Eye-tracked foveation keeps the sharp zone in place while you blink. The zone jumped to the centre and back on
  every blink, which was visible. If the tracker loses your eyes for longer than 0.4 seconds, it goes to the centre
  as before.

## 0.5.3 - 2026-12-07

- Eye-tracked foveation in Unity games keeps the sharp zone where you look. Unity draws the scene upside down
  inside and turns it over at the end, so the zone sat mirrored top to bottom: looking down at something made it
  coarse (the wrist watch in Vertigo 2). Fixed mode looked right because its zone is centred. This also covers
  Unity games played through PortXR.

## 0.5.2 - 2026-12-06

- Direct3D 11 games that draw both eyes into one layered texture (Unity's single-pass instanced, as in Vertigo 2)
  are foveated in both eyes, each around its own centre. One eye was shaded coarsely all over and the other hardly
  at all, and the saving was smaller than it should be.
- In those games the debug tint shows on both eyes. It was painted twice on the left one.

## 0.5.1 - 2026-12-03

- Direct3D 12: a Unity 6 game no longer loses its graphics device and closes a few seconds into VR ("Device
  failed" in its log). FoveaXR timed the eye passes with a command the game's own command list could not take;
  it now runs in FoveaXR's own. Seen in a Unity 6.3 game played through PortXR. The "GPU saved" figure is unchanged.
- **Turn off** and a game's own preset now reach games that run from a subfolder (a `bin\x64`, a
  `Products\<name>`, Resonite's renderer): the app named only the exes at the top of the game's folder, and the
  running one never matched. Installers and helper programs that ship with a game are left out.
- Games whose exe name has letters outside English (accents, Cyrillic, Chinese, Japanese) match their **Turn off**
  switch and their preset. The name was cut to one byte per letter inside the game.
- The installer changes nothing while a running game holds FoveaXR's files, and says to close it. It stopped
  half-way, with new files beside old ones.
- The uninstaller says when a running game kept some files from being deleted, instead of "removed", and works when
  started from inside its own folder.
- Settings: the Logs row says "file", not "zip". On Linux it is a `.tar.gz`.

## 0.5.0 - 2026-12-02

- **Custom preset.** Preset has a fourth choice beside Low, Medium and High: where full detail ends, where the
  middle ring ends, and how coarsely the middle ring and the edge are shaded. A picture of one eye shows the three
  zones to scale as you change them, and **Copy a preset** starts again from Low, Medium or High.
- **A preset per game.** A game's row on the Games page, opened, has **Preset for this game**: the one for all games,
  Low, Medium, High, or a custom one of its own. It applies to a running game at once, and the list names the games
  that have one.
- **Check for updates** in Settings, on by default: when FoveaXR starts it asks GitHub for the newest release, and
  Settings then names the new version with a button to its page. Nothing is downloaded or installed. It is the
  app's only network request; with the switch off there is none.
- The mark in the sidebar sits level with the FoveaXR wordmark. It was a few pixels high.

## 0.4.3 - 2026-11-28

- Direct3D 12: FoveaXR no longer keeps the game's command lists alive. A game that makes new ones as it runs lost
  memory for as long as it ran.
- **Turn off** now reaches Unreal Engine games on OpenXR. The app listed only the small launcher at the top of the
  game's folder, not the `-Shipping.exe` the game runs as, so the game stayed foveated.
- OpenXR: FoveaXR's own eye-gaze action set is attached by itself only in eye-tracked mode. In the other modes a
  game that sets up its controls late (after a long loading screen) could lose them for the session.

## 0.4.2 - 2026-11-25

- The list of games that foveate themselves names its first five: Half-Life: Alyx, Microsoft Flight Simulator 2024,
  iRacing, DCS World and Assetto Corsa EVO. FoveaXR stands down in them, by Steam app id or exe name, so the game's
  own foveated rendering runs alone, and the Games tab marks them Built in.

## 0.4.1 - 2026-11-24

- Linux: a game added by hand that Flatpak or Snap Steam runs (as a non-Steam game) gets the copy of FoveaXR's files
  in that sandbox's folder when enabled, as its Steam games do, so its proxy finds them. It counts as that Steam's
  when it is in the sandbox's folder, or when that Steam is the only one on the PC.
- Linux: user.reg, its backup and the layer records are written whole or not at all.
- The tray icon library is built without GTK, which only its Linux tray used: the tray is Windows only.

## 0.4.0 - 2026-11-24

- Linux: a game that ships both OpenVR and OpenXR gets our OpenXR layer in its Proton prefix too when enabled, so it
  is foveated whichever of the two it renders through.
- Linux: Flatpak and Snap Steam games are listed and can be enabled (Experimental). Library paths Flatpak Steam writes
  as its sandbox sees them are read as the host sees them. Enabling copies the OpenXR layer and the profiles into the
  sandbox's own folder, which its games can see; the copy is updated with the app and removed with the last game
  there, and by the uninstaller. Those games share settings and stats with the app through a file in that folder,
  since their /dev/shm is not the host's, and their logs are in Export logs. A running game is never edited, whether
  its prefix is named as the host or the sandbox sees it.
- Linux: the empty Games page no longer says "this Windows user", or that OpenXR games are foveated without being
  listed (on Linux they are enabled per game).
- Nix: the installed copy is kept safe from garbage collection.
- README: the status says 0.4; the OpenXR layer covers every game on Windows and goes per game on Linux; Monado and
  WiVRn setup (xrizer or OpenComposite).

## 0.3.0 - 2026-11-24

- **Add game** on the Games page: pick the folder of a VR game FoveaXR did not find, from another store or a copy
  outside Steam. It is listed like the others, and its row says it was added by hand and that FoveaXR is for
  single-player games only. **Remove from list** in its row takes it off again; the game itself is not touched.
- On Linux, Add game takes OpenVR games: an OpenXR game outside Steam has no Proton prefix FoveaXR can find.

## 0.2.1 - 2026-11-23

- About lists the maker's profiles as GitHub, X, Threads, with X at its new address (x.com/EncidXVII).
- Linux packaging: a Nix flake (`nix run github:EncidXVII/FoveaXR`), and an Arch Linux PKGBUILD in `packaging/aur`,
  both built from the release files.

## 0.2.0 - 2026-11-23

First release.

- Foveated rendering for OpenXR games (an API layer, no per-game setup) and OpenVR games (one Enable click per game).
- Direct3D 12 on NVIDIA RTX 20 and newer, AMD RX 6000 and newer and Intel Arc; Direct3D 11 on NVIDIA RTX 20 and
  newer.
- Fixed mode for every headset; eye-tracked mode where the headset shares eye tracking with PC games.
- Presets Low, Medium and High; Ctrl+F9 switches foveation off and on in VR to compare, Ctrl+F10 cycles the mode.
- Tray app: on / off, mode, preset, the GPU time saved in the running game, your Steam VR games with their state,
  eight accent themes, a debug tint that shows the rings, Export logs.
- Never active in games with anti-cheat, in VRChat or in games with their own foveated rendering.
- Per-user install and uninstall without admin rights; uninstall puts every game's `openvr_api.dll` back.
- Linux with Proton, experimental: Direct3D 12 games.
