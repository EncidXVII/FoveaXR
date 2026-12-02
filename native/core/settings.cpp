// Copyright (C) 2026 EncidXVII
// SPDX-License-Identifier: GPL-3.0-or-later

// settings.toml (written by the tray app) and the profile lists: a few flat `key = value` lines, so a line reader
// does instead of a TOML library.
#include <windows.h>
#include <share.h>
#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <sstream>
#include "fov_frame.h"

namespace fov {

namespace {
std::string trim(std::string s) {
    size_t a = s.find_first_not_of(" \t\r\""), b = s.find_last_not_of(" \t\r\"");
    return a == std::string::npos ? "" : s.substr(a, b - a + 1);
}

// Quoted strings of a one-line array: ["a.exe", "b.exe"].
std::vector<std::string> strings(const std::string& v) {
    std::vector<std::string> out;
    for (size_t a = v.find('"'); a != std::string::npos; a = v.find('"', a + 1)) {
        size_t b = v.find('"', a + 1);
        if (b == std::string::npos) break;
        out.push_back(v.substr(a + 1, b - a - 1));
        a = b;
    }
    return out;
}

std::string lower(std::string s) {
    for (auto& c : s) c = (char)tolower((unsigned char)c);
    return s;
}

uint32_t rate_of(const std::string& r, uint32_t fallback) {
    return r == "1x1" ? FOV_RATE_1X1 : r == "2x2" ? FOV_RATE_2X2 : r == "4x4" ? FOV_RATE_4X4 : fallback;
}

// The rings of "low", "medium", "high" or "custom <inner> <mid> <mid rate> <edge rate>" (degrees; 1x1, 2x2 or 4x4);
// nothing else in `s` changes. A custom preset that cannot be read is Medium.
void apply_preset(const std::string& spec, FovSettings& s) {
    FovSettings d;
    fov_settings_default(&d, spec == "low" ? FOV_PRESET_LOW : spec == "high" ? FOV_PRESET_HIGH : FOV_PRESET_MEDIUM);
    float inner = 0, mid = 0;
    char mid_rate[8] = "", edge_rate[8] = "";
    if (spec.rfind("custom", 0) == 0 &&
        sscanf_s(spec.c_str() + 6, "%f %f %7s %7s", &inner, &mid, mid_rate, (unsigned)sizeof(mid_rate), edge_rate,
                 (unsigned)sizeof(edge_rate)) == 4 &&
        std::isfinite(inner) && std::isfinite(mid)) {
        d.preset = FOV_PRESET_CUSTOM;
        d.inner_deg = std::clamp(inner, 5.0f, 60.0f);
        d.mid_deg = std::clamp(mid, d.inner_deg, 90.0f);
        d.rate[1] = rate_of(mid_rate, d.rate[1]);
        d.rate[2] = rate_of(edge_rate, d.rate[2]);
    }
    s.preset = d.preset, s.inner_deg = d.inner_deg, s.mid_deg = d.mid_deg;
    std::memcpy(s.rate, d.rate, sizeof(s.rate));
}
}  // namespace

bool apply_game_preset(const std::string& text, const std::string& exe_lower, FovSettings& s) {
    std::istringstream in(text);
    std::string line;
    while (std::getline(in, line)) {
        size_t eq = line.find('=');
        if (line.empty() || line[0] == '#' || eq == std::string::npos || trim(line.substr(0, eq)) != "game_presets")
            continue;
        // "game.exe=high": the exe up to the last '=', its preset after it.
        for (auto& entry : strings(line.substr(eq + 1))) {
            size_t at = entry.rfind('=');
            if (at == std::string::npos || lower(entry.substr(0, at)) != exe_lower) continue;
            apply_preset(entry.substr(at + 1), s);
            return true;
        }
    }
    return false;
}

void apply_settings_toml(const std::string& text, FovSettings& s, std::vector<std::string>* off_games) {
    std::istringstream in(text);
    std::string line, enabled, mode, preset, custom, tint;
    while (std::getline(in, line)) {
        size_t eq = line.find('=');
        if (line.empty() || line[0] == '#' || eq == std::string::npos) continue;
        std::string key = trim(line.substr(0, eq)), value = line.substr(eq + 1);
        if (key == "enabled") enabled = trim(value);
        else if (key == "mode") mode = trim(value);
        else if (key == "preset") preset = trim(value);
        else if (key == "custom") custom = trim(value);
        else if (key == "debug_tint") tint = trim(value);
        else if (key == "off_games" && off_games)
            for (auto& g : strings(value)) off_games->push_back(lower(g));
    }
    if (!preset.empty()) {
        fov_settings_default(&s, FOV_PRESET_MEDIUM);
        apply_preset(preset == "custom" ? "custom " + custom : preset, s);
    }
    if (!enabled.empty()) s.enabled = enabled == "true";
    if (!mode.empty()) s.mode = mode == "off" ? FOV_MODE_OFF : mode == "eye" ? FOV_MODE_EYE : FOV_MODE_FIXED;
    if (!tint.empty()) s.debug_tint = tint == "true";
}

std::string read_text(const std::wstring& path) {
    std::string text;
    if (FILE* f = _wfsopen(path.c_str(), L"rb", _SH_DENYNO)) {
        char buf[4096];
        for (size_t n; (n = fread(buf, 1, sizeof(buf), f)) > 0;) text.append(buf, n);
        fclose(f);
    }
    return text;
}

std::wstring appdata_file(const wchar_t* name) {
    std::wstring dir = host_dir(Host::Config);
    return dir.empty() ? dir : dir + L"\\" + name;
}

}  // namespace fov

extern "C" void fov_settings_load(FovSettings* out) {
    fov_settings_default(out, FOV_PRESET_MEDIUM);
    std::string text = fov::read_text(fov::appdata_file(L"settings.toml"));
    fov::apply_settings_toml(text, *out, nullptr);
}
