// GParted, the hardware summary and the screen resolution of the live session.
// Ported from 2.x's main_window.py and utils/display_manager.py. The
// resolution works on X11 (xrandr), on Plasma (kscreen-doctor), on Sway
// (swaymsg), on GNOME (the Mutter D-Bus service, as 2.x did) and on Xfce over
// Wayland (wlr-randr).

use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use super::environment::{desktop_environment, display_protocol};

#[tauri::command]
pub fn open_gparted() -> Result<(), String> {
    Command::new("pkexec")
        .arg("/usr/sbin/gparted")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[derive(Serialize)]
pub struct HardwareDisk {
    pub name: String,
    pub size: String,
    pub model: String,
}

#[derive(Serialize)]
pub struct HardwareInfo {
    pub cpu: String,
    pub memory: String,
    pub disks: Vec<HardwareDisk>,
}

#[tauri::command(async)]
pub fn get_hardware_info() -> HardwareInfo {
    let cpuinfo = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let cpu = cpuinfo
        .lines()
        .find(|line| line.starts_with("model name"))
        .and_then(|line| line.split_once(':'))
        .map(|(_, value)| value.trim().to_string())
        .unwrap_or_default();

    let meminfo = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let memory = meminfo
        .lines()
        .find(|line| line.starts_with("MemTotal"))
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|kb| kb.parse::<f64>().ok())
        .map(|kb| format!("{:.1} GB", kb / (1024.0 * 1024.0)))
        .unwrap_or_default();

    let mut disks = Vec::new();
    if let Ok(output) = Command::new("lsblk").args(["-d", "-o", "NAME,SIZE,MODEL", "--noheadings"]).output() {
        for line in String::from_utf8_lossy(&output.stdout).lines() {
            let line = line.trim();
            if line.is_empty() || line.contains("loop") || line.starts_with("sr") || line.contains("rom") {
                continue;
            }
            let mut parts = line.splitn(3, char::is_whitespace);
            let name = parts.next().unwrap_or("").to_string();
            let size = parts.next().unwrap_or("").trim().to_string();
            let model = parts.next().unwrap_or("").trim().to_string();
            disks.push(HardwareDisk { name, size, model });
        }
    }
    HardwareInfo { cpu, memory, disks }
}

// === Screen resolution ===

#[derive(Serialize)]
pub struct ResolutionInfo {
    pub available: Vec<String>,
    pub current: Option<String>,
    /// False when this desktop has no supported route to change it.
    pub supported: bool,
}

fn area(resolution: &str) -> u64 {
    let mut parts = resolution.split('x');
    let w = parts.next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    let h = parts.next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    w * h
}

fn sorted_unique(mut list: Vec<String>) -> Vec<String> {
    list.sort();
    list.dedup();
    list.sort_by(|a, b| area(b).cmp(&area(a)));
    list
}

fn run_text(program: &str, args: &[&str]) -> Option<String> {
    let output = Command::new(program).args(args).output().ok()?;
    if output.status.success() {
        Some(String::from_utf8_lossy(&output.stdout).to_string())
    } else {
        None
    }
}

/// "1920x1080" in a line of xrandr output, if any.
fn mode_in_line(line: &str) -> Option<String> {
    for token in line.split_whitespace() {
        let mut parts = token.split('x');
        if let (Some(w), Some(h), None) = (parts.next(), parts.next(), parts.next()) {
            if !w.is_empty() && !h.is_empty() && w.chars().all(|c| c.is_ascii_digit()) && h.chars().all(|c| c.is_ascii_digit()) {
                return Some(token.to_string());
            }
        }
    }
    None
}

fn x11_info() -> ResolutionInfo {
    let text = run_text("xrandr", &["-q"]).unwrap_or_default();
    let mut available = Vec::new();
    let mut current = None;
    for line in text.lines() {
        if !line.starts_with(char::is_whitespace) {
            continue;
        }
        if let Some(mode) = mode_in_line(line) {
            if line.contains('*') && current.is_none() {
                current = Some(mode.clone());
            }
            available.push(mode);
        }
    }
    ResolutionInfo { available: sorted_unique(available), current, supported: true }
}

fn x11_connected_output() -> Option<String> {
    let text = run_text("xrandr", &["-q"])?;
    text.lines()
        .find(|line| line.contains(" connected"))
        .and_then(|line| line.split_whitespace().next())
        .map(|name| name.to_string())
}

fn x11_set(resolution: &str) -> Result<(), String> {
    let output = x11_connected_output().ok_or_else(|| "no connected output".to_string())?;
    let status = Command::new("xrandr")
        .args(["--output", &output, "--mode", resolution])
        .status()
        .map_err(|e| e.to_string())?;
    if !status.success() {
        return Err("xrandr failed".to_string());
    }
    persist_x11(&output, resolution);
    Ok(())
}

/// Keeps the resolution through the session restart the language change does.
fn persist_x11(output: &str, mode: &str) {
    let Ok(home) = std::env::var("HOME") else { return };
    let dir = PathBuf::from(home).join(".config").join("autostart");
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let exec = if desktop_environment() == "xfce" {
        // Xfce needs xfdesktop restarted for the wallpaper to follow the change.
        format!("sh -c 'xrandr --output {output} --mode {mode}; sleep 2; xfdesktop --quit; sleep 1; xfdesktop &'")
    } else {
        format!("xrandr --output {output} --mode {mode}")
    };
    let content = format!(
        "[Desktop Entry]\nType=Application\nName=Restore Resolution\nExec={exec}\nHidden=false\nNoDisplay=false\nX-GNOME-Autostart-enabled=true\n"
    );
    let _ = fs::write(dir.join("soplos-resolution.desktop"), content);
}

fn kde_json() -> Option<Value> {
    let text = run_text("kscreen-doctor", &["-j"])?;
    serde_json::from_str(&text).ok()
}

fn size_of(mode: &Value) -> Option<(u64, u64)> {
    let size = mode.get("size")?;
    Some((size.get("width")?.as_u64()?, size.get("height")?.as_u64()?))
}

fn kde_info() -> ResolutionInfo {
    let Some(data) = kde_json() else {
        return ResolutionInfo { available: Vec::new(), current: None, supported: false };
    };
    let mut available = Vec::new();
    let mut current = None;
    for out in data.get("outputs").and_then(|v| v.as_array()).into_iter().flatten() {
        if !out.get("connected").and_then(|v| v.as_bool()).unwrap_or(false) {
            continue;
        }
        let current_id = out.get("currentModeId").map(|v| v.to_string().trim_matches('"').to_string());
        for mode in out.get("modes").and_then(|v| v.as_array()).into_iter().flatten() {
            if let Some((w, h)) = size_of(mode) {
                let label = format!("{w}x{h}");
                let id = mode.get("id").map(|v| v.to_string().trim_matches('"').to_string());
                if current.is_none() && current_id.is_some() && id == current_id {
                    current = Some(label.clone());
                }
                available.push(label);
            }
        }
        if current.is_none() {
            // No explicit current mode: the preferred one is the best guess.
            for mode in out.get("modes").and_then(|v| v.as_array()).into_iter().flatten() {
                if mode.get("preferred").and_then(|v| v.as_bool()).unwrap_or(false) {
                    if let Some((w, h)) = size_of(mode) {
                        current = Some(format!("{w}x{h}"));
                        break;
                    }
                }
            }
        }
    }
    ResolutionInfo { available: sorted_unique(available), current, supported: true }
}

fn kde_set(resolution: &str) -> Result<(), String> {
    let data = kde_json().ok_or_else(|| "kscreen-doctor is not available".to_string())?;
    let mut parts = resolution.split('x');
    let w: u64 = parts.next().and_then(|v| v.parse().ok()).ok_or("invalid resolution")?;
    let h: u64 = parts.next().and_then(|v| v.parse().ok()).ok_or("invalid resolution")?;

    let mut args: Vec<String> = Vec::new();
    for out in data.get("outputs").and_then(|v| v.as_array()).into_iter().flatten() {
        if !out.get("connected").and_then(|v| v.as_bool()).unwrap_or(false) {
            continue;
        }
        let Some(out_id) = out.get("id").map(|v| v.to_string().trim_matches('"').to_string()) else { continue };
        for mode in out.get("modes").and_then(|v| v.as_array()).into_iter().flatten() {
            if size_of(mode) == Some((w, h)) {
                if let Some(mode_id) = mode.get("id").map(|v| v.to_string().trim_matches('"').to_string()) {
                    args.push(format!("output.{out_id}.mode.{mode_id}"));
                    break;
                }
            }
        }
    }
    if args.is_empty() {
        return Err("resolution not available".to_string());
    }
    let status = Command::new("kscreen-doctor").args(&args).status().map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("kscreen-doctor failed".to_string())
    }
}

fn sway_outputs() -> Option<Vec<Value>> {
    let text = run_text("swaymsg", &["-t", "get_outputs"])?;
    serde_json::from_str(&text).ok()
}

fn sway_info() -> ResolutionInfo {
    let Some(outputs) = sway_outputs() else {
        return ResolutionInfo { available: Vec::new(), current: None, supported: false };
    };
    let mut available = Vec::new();
    let mut current = None;
    for out in outputs {
        if !out.get("active").and_then(|v| v.as_bool()).unwrap_or(false) {
            continue;
        }
        if current.is_none() {
            if let Some(cm) = out.get("current_mode") {
                if let (Some(w), Some(h)) = (cm.get("width").and_then(|v| v.as_u64()), cm.get("height").and_then(|v| v.as_u64())) {
                    current = Some(format!("{w}x{h}"));
                }
            }
        }
        for mode in out.get("modes").and_then(|v| v.as_array()).into_iter().flatten() {
            if let (Some(w), Some(h)) = (mode.get("width").and_then(|v| v.as_u64()), mode.get("height").and_then(|v| v.as_u64())) {
                available.push(format!("{w}x{h}"));
            }
        }
    }
    ResolutionInfo { available: sorted_unique(available), current, supported: true }
}

fn sway_set(resolution: &str) -> Result<(), String> {
    let outputs = sway_outputs().ok_or_else(|| "swaymsg is not available".to_string())?;
    let mut applied = false;
    for out in outputs {
        if !out.get("active").and_then(|v| v.as_bool()).unwrap_or(false) {
            continue;
        }
        let Some(name) = out.get("name").and_then(|v| v.as_str()) else { continue };
        let status = Command::new("swaymsg")
            .args(["output", name, "mode", resolution])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            applied = true;
        }
    }
    if applied {
        Ok(())
    } else {
        Err("swaymsg output mode failed".to_string())
    }
}

// Xfce on Wayland (xfwl4) speaks wlr-output-management, which wlr-randr drives.
struct WlrOutput {
    name: String,
    enabled: bool,
    // (width, height, refresh in Hz, is the current mode)
    modes: Vec<(u64, u64, f64, bool)>,
}

/// One line of the Modes list: "1920x1080 px, 60.000000 Hz (preferred, current)".
fn wlr_mode(line: &str) -> Option<(u64, u64, f64, bool)> {
    let (size, rest) = line.split_once(" px, ")?;
    let (w, h) = size.split_once('x')?;
    let hz = rest.split_whitespace().next()?.parse::<f64>().ok()?;
    Some((w.parse().ok()?, h.parse().ok()?, hz, line.contains("current")))
}

fn wlr_outputs() -> Option<Vec<WlrOutput>> {
    let text = run_text("wlr-randr", &[])?;
    let mut outputs: Vec<WlrOutput> = Vec::new();
    let mut in_modes = false;
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        // An output starts at column 0, its properties are indented.
        if !line.starts_with(' ') {
            let name = line.split_whitespace().next()?.to_string();
            outputs.push(WlrOutput { name, enabled: true, modes: Vec::new() });
            in_modes = false;
            continue;
        }
        let Some(output) = outputs.last_mut() else { continue };
        let text = line.trim();
        if let Some(value) = text.strip_prefix("Enabled:") {
            output.enabled = value.trim() == "yes";
            in_modes = false;
        } else if text == "Modes:" {
            in_modes = true;
        } else if in_modes {
            match wlr_mode(text) {
                Some(mode) => output.modes.push(mode),
                None => in_modes = false,
            }
        }
    }
    if outputs.is_empty() {
        None
    } else {
        Some(outputs)
    }
}

fn wlr_info() -> ResolutionInfo {
    let Some(outputs) = wlr_outputs() else {
        return ResolutionInfo { available: Vec::new(), current: None, supported: false };
    };
    let mut available = Vec::new();
    let mut current = None;
    for output in outputs.iter().filter(|o| o.enabled) {
        for (w, h, _, is_current) in &output.modes {
            available.push(format!("{w}x{h}"));
            if *is_current && current.is_none() {
                current = Some(format!("{w}x{h}"));
            }
        }
    }
    ResolutionInfo { available: sorted_unique(available), current, supported: true }
}

fn wlr_set(resolution: &str) -> Result<(), String> {
    let (w, h) = resolution.split_once('x').ok_or("invalid resolution")?;
    let (w, h): (u64, u64) = (w.parse().map_err(|_| "invalid resolution")?, h.parse().map_err(|_| "invalid resolution")?);
    let outputs = wlr_outputs().ok_or_else(|| "wlr-randr is not available".to_string())?;
    let mut applied = false;
    for output in outputs.iter().filter(|o| o.enabled) {
        // The highest refresh rate wins for the wanted size.
        let best = output
            .modes
            .iter()
            .filter(|m| m.0 == w && m.1 == h)
            .map(|m| m.2)
            .fold(None, |acc: Option<f64>, hz| Some(acc.map_or(hz, |a| a.max(hz))));
        let Some(hz) = best else { continue };
        let status = Command::new("wlr-randr")
            .args(["--output", &output.name, "--mode", &format!("{w}x{h}@{hz:.3}Hz")])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            applied = true;
        }
    }
    if applied {
        Ok(())
    } else {
        Err("wlr-randr --mode failed".to_string())
    }
}

// GNOME: org.gnome.Mutter.DisplayConfig, the same service 2.x used.
const MUTTER_DEST: &str = "org.gnome.Mutter.DisplayConfig";
const MUTTER_PATH: &str = "/org/gnome/Mutter/DisplayConfig";

type MutterProps = HashMap<String, zbus::zvariant::OwnedValue>;
// (id, width, height, refresh, preferred scale, supported scales, properties)
type MutterMode = (String, i32, i32, f64, f64, Vec<f64>, MutterProps);
// ((connector, vendor, product, serial), modes, properties)
type MutterMonitor = ((String, String, String, String), Vec<MutterMode>, MutterProps);
// (x, y, scale, transform, primary, monitors, properties)
type MutterLogical = (i32, i32, f64, u32, bool, Vec<(String, String, String, String)>, MutterProps);
type MutterState = (u32, Vec<MutterMonitor>, Vec<MutterLogical>, MutterProps);

fn mutter_connection() -> Option<zbus::blocking::Connection> {
    zbus::blocking::Connection::session().ok()
}

fn mutter_state(conn: &zbus::blocking::Connection) -> Option<MutterState> {
    let reply = conn
        .call_method(Some(MUTTER_DEST), MUTTER_PATH, Some(MUTTER_DEST), "GetCurrentState", &())
        .ok()?;
    reply.body().deserialize::<MutterState>().ok()
}

fn mutter_flag(props: &MutterProps, key: &str) -> bool {
    matches!(props.get(key).map(|v| &**v), Some(zbus::zvariant::Value::Bool(true)))
}

fn mutter_monitor<'a>(state: &'a MutterState, connector: &str) -> Option<&'a MutterMonitor> {
    state.1.iter().find(|m| m.0 .0 == connector)
}

fn gnome_info() -> ResolutionInfo {
    let unsupported = ResolutionInfo { available: Vec::new(), current: None, supported: false };
    let Some(conn) = mutter_connection() else { return unsupported };
    let Some(state) = mutter_state(&conn) else { return unsupported };
    let mut available = Vec::new();
    let mut current = None;
    for logical in &state.2 {
        for connector in &logical.5 {
            let Some(monitor) = mutter_monitor(&state, &connector.0) else { continue };
            for mode in &monitor.1 {
                available.push(format!("{}x{}", mode.1, mode.2));
                if current.is_none() && mutter_flag(&mode.6, "is-current") {
                    current = Some(format!("{}x{}", mode.1, mode.2));
                }
            }
        }
    }
    ResolutionInfo { available: sorted_unique(available), current, supported: true }
}

fn gnome_set(resolution: &str) -> Result<(), String> {
    use zbus::zvariant::Value;
    let (w, h) = {
        let mut parts = resolution.split('x').filter_map(|p| p.parse::<i32>().ok());
        (parts.next().ok_or("invalid resolution")?, parts.next().ok_or("invalid resolution")?)
    };
    let conn = mutter_connection().ok_or_else(|| "the session bus is not available".to_string())?;
    let state = mutter_state(&conn).ok_or_else(|| "Mutter did not answer".to_string())?;

    let mut changed = false;
    let mut logicals: Vec<(i32, i32, f64, u32, bool, Vec<(String, String, HashMap<String, Value>)>)> = Vec::new();
    for logical in &state.2 {
        let mut monitors = Vec::new();
        for connector in &logical.5 {
            let Some(monitor) = mutter_monitor(&state, &connector.0) else { continue };
            // The highest refresh rate wins for the wanted size.
            let wanted = monitor
                .1
                .iter()
                .filter(|m| m.1 == w && m.2 == h)
                .max_by(|a, b| a.3.partial_cmp(&b.3).unwrap_or(std::cmp::Ordering::Equal));
            let mode_id = match wanted {
                Some(mode) => {
                    changed = true;
                    mode.0.clone()
                }
                // Another size on this output: keep the mode it has now.
                None => match monitor.1.iter().find(|m| mutter_flag(&m.6, "is-current")) {
                    Some(mode) => mode.0.clone(),
                    None => continue,
                },
            };
            monitors.push((connector.0.clone(), mode_id, HashMap::new()));
        }
        if !monitors.is_empty() {
            logicals.push((logical.0, logical.1, logical.2, logical.3, logical.4, monitors));
        }
    }
    if !changed {
        return Err("resolution not offered by Mutter".to_string());
    }

    // Method 2 is persistent, as in 2.x.
    let props: HashMap<String, Value> = HashMap::new();
    conn.call_method(
        Some(MUTTER_DEST),
        MUTTER_PATH,
        Some(MUTTER_DEST),
        "ApplyMonitorsConfig",
        &(state.0, 2u32, logicals, props),
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command(async)]
pub fn get_resolution_info() -> ResolutionInfo {
    if display_protocol() == "x11" {
        return x11_info();
    }
    if desktop_environment() == "kde" {
        return kde_info();
    }
    if desktop_environment() == "sway" {
        return sway_info();
    }
    if desktop_environment() == "gnome" {
        return gnome_info();
    }
    if desktop_environment() == "xfce" {
        return wlr_info();
    }
    ResolutionInfo { available: Vec::new(), current: None, supported: false }
}

#[tauri::command(async)]
pub fn set_resolution(resolution: String) -> Result<(), String> {
    // Only "<width>x<height>" reaches the commands below.
    let valid = resolution.split('x').count() == 2
        && resolution.split('x').all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()));
    if !valid {
        return Err("invalid resolution".to_string());
    }
    if display_protocol() == "x11" {
        return x11_set(&resolution);
    }
    if desktop_environment() == "kde" {
        return kde_set(&resolution);
    }
    if desktop_environment() == "sway" {
        return sway_set(&resolution);
    }
    if desktop_environment() == "gnome" {
        return gnome_set(&resolution);
    }
    if desktop_environment() == "xfce" {
        return wlr_set(&resolution);
    }
    Err("unsupported".to_string())
}
