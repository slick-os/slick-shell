use chrono::Local;
use gtk4::gdk::Texture;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, ApplicationWindow, Box as GtkBox, Button, Calendar, CenterBox, Entry, Image, Label,
    Orientation, Popover, Scale, ScrolledWindow, Separator, Stack, StackTransitionType, Switch,
};
use gtk4_layer_shell::{KeyboardMode, LayerShell};
use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;

const ICON_WIFI_LIGHT: &[u8] = include_bytes!("../assets/tray_net_dark.png");
const ICON_WIFI_DARK: &[u8] = include_bytes!("../assets/tray_net.png");
const ICON_VOL_LIGHT: &[u8] = include_bytes!("../assets/tray_vol_dark.png");
const ICON_VOL_DARK: &[u8] = include_bytes!("../assets/tray_vol.png");
const ICON_BAT_LIGHT: &[u8] = include_bytes!("../assets/tray_sys_dark.png");
const ICON_BAT_DARK: &[u8] = include_bytes!("../assets/tray_sys.png");
const ICON_BT: &[u8] = include_bytes!("../assets/bluetooth.png");
const ICON_GEAR_LIGHT: &[u8] = include_bytes!("../assets/gear_dark.png");
const ICON_GEAR_DARK: &[u8] = include_bytes!("../assets/gear.png");
const ICON_POWER_LIGHT: &[u8] = include_bytes!("../assets/power_dark.png");
const ICON_POWER_DARK: &[u8] = include_bytes!("../assets/power.png");
const ICON_LOCK_LIGHT: &[u8] = include_bytes!("../assets/cc_lock_light.png");
const ICON_LOCK_DARK: &[u8] = include_bytes!("../assets/cc_lock.png");
const ICON_CAL_LIGHT: &[u8] = include_bytes!("../assets/cc_cal_light.png");
const ICON_CAL_DARK: &[u8] = include_bytes!("../assets/cc_cal.png");

fn img_from_bytes(bytes: &'static [u8], size: i32) -> Image {
    let gbytes = glib::Bytes::from_static(bytes);
    let img = match Texture::from_bytes(&gbytes) {
        Ok(tex) => Image::from_paintable(Some(&tex)),
        Err(_) => Image::new(),
    };
    img.set_pixel_size(size);
    img.set_halign(Align::Center);
    img.set_valign(Align::Center);
    img
}

fn spawn_cmd(cmd: &str) {
    let _ = Command::new("sh").args(["-c", cmd]).spawn();
}

fn is_demo_wifi() -> bool {
    std::env::var("SLICK_DEMO_WIFI").as_deref() == Ok("1")
}

thread_local! {
    static DEMO_NETS: RefCell<Vec<WifiNet>> = RefCell::new(vec![
        WifiNet { ssid: "HomeWiFi-5G".into(), security: "psk".into(), connected: true, saved: true },
        WifiNet { ssid: "TP-Link_A420".into(), security: "psk".into(), connected: false, saved: false },
        WifiNet { ssid: "CafeNet".into(), security: "psk".into(), connected: false, saved: true },
        WifiNet { ssid: "Public_Guest".into(), security: "open".into(), connected: false, saved: false },
    ]);
}

fn find_wifi_iface() -> Option<String> {
    if is_demo_wifi() {
        return Some("wlan0".into());
    }
    let entries = fs::read_dir("/sys/class/net").ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if entry.path().join("wireless").exists() {
            return Some(name);
        }
    }
    None
}

fn read_wifi_ssid(iface: &str) -> Option<String> {
    let out = Command::new("iwctl")
        .args(["station", iface, "show"])
        .output()
        .ok()?;
    let txt = String::from_utf8_lossy(&out.stdout);
    for line in txt.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Connected network") {
            let ssid = rest.trim().to_string();
            if !ssid.is_empty() {
                return Some(ssid);
            }
        }
    }
    None
}

#[derive(Clone, Debug)]
struct WifiNet {
    ssid: String,
    security: String,
    connected: bool,
    saved: bool,
}

fn strip_ansi(line: &str) -> String {
    let mut clean = String::with_capacity(line.len());
    let mut in_esc = false;
    for ch in line.chars() {
        if ch == '\x1b' {
            in_esc = true;
        } else if in_esc {
            if ch.is_ascii_alphabetic() {
                in_esc = false;
            }
        } else {
            clean.push(ch);
        }
    }
    clean
}

fn read_known_ssids() -> Vec<String> {
    let Ok(out) = Command::new("iwctl")
        .args(["known-networks", "list"])
        .output()
    else {
        return Vec::new();
    };
    let raw = String::from_utf8_lossy(&out.stdout);
    let mut known = Vec::new();
    for line in raw.lines() {
        let clean = strip_ansi(line);
        let t = clean.trim();
        if t.is_empty()
            || t.starts_with("Known")
            || t.starts_with("---")
            || t.starts_with("Name")
        {
            continue;
        }
        // Columns: Name  Security  Hidden  Auto-connect  Last connected
        if let Some(name) = t.split("  ").next() {
            let n = name.trim();
            if !n.is_empty() {
                known.push(n.to_string());
            }
        }
    }
    known
}

fn scan_wifi_networks(iface: &str) -> Vec<WifiNet> {
    if is_demo_wifi() {
        return DEMO_NETS.with(|d| d.borrow().clone());
    }
    let _ = Command::new("iwctl")
        .args(["station", iface, "scan"])
        .status();
    let Ok(out) = Command::new("iwctl")
        .args(["station", iface, "get-networks"])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let known = read_known_ssids();
    let raw = String::from_utf8_lossy(&out.stdout);
    let mut nets = Vec::new();
    for line in raw.lines() {
        let clean = strip_ansi(line);
        let t = clean.trim();
        if t.is_empty()
            || t.starts_with("Available")
            || t.starts_with("---")
            || t.starts_with("Network name")
            || t.starts_with("Failed to")
            || t.starts_with("The name is")
            || t.starts_with("No networks")
            || t.starts_with("Not configured")
        {
            continue;
        }
        let connected = t.starts_with('>');
        let body = t.trim_start_matches('>').trim();
        let parts: Vec<&str> = body.split_whitespace().collect();
        if parts.len() >= 2 {
            let sec = parts[parts.len() - 2].to_string();
            let ssid = parts[..parts.len().saturating_sub(2)].join(" ");
            if !ssid.is_empty() {
                let saved = known.iter().any(|k| k == &ssid);
                nets.push(WifiNet {
                    ssid,
                    security: sec,
                    connected,
                    saved,
                });
            }
        }
    }
    nets
}

pub fn is_network_online() -> bool {
    read_net_summary().0
}

fn read_net_summary() -> (bool, String) {
    if is_demo_wifi() {
        return DEMO_NETS.with(|d| {
            if let Some(cur) = d.borrow().iter().find(|n| n.connected) {
                (true, cur.ssid.clone())
            } else {
                (false, "Disconnected".into())
            }
        });
    }
    if let Some(iface) = find_wifi_iface() {
        if let Some(ssid) = read_wifi_ssid(&iface) {
            return (true, ssid);
        }
        return (false, "Disconnected".into());
    }
    if let Ok(entries) = fs::read_dir("/sys/class/net") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name == "lo" {
                continue;
            }
            let oper = fs::read_to_string(entry.path().join("operstate")).unwrap_or_default();
            if oper.trim() == "up" {
                return (true, format!("Wired ({name})"));
            }
        }
    }
    (false, "Offline".into())
}

fn read_bt_powered() -> Option<bool> {
    let out = Command::new("bluetoothctl").arg("show").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let txt = String::from_utf8_lossy(&out.stdout);
    for line in txt.lines() {
        let t = line.trim();
        if let Some(v) = t.strip_prefix("Powered:") {
            return Some(v.trim() == "yes");
        }
    }
    None
}

fn read_volume_pct() -> (u32, bool) {
    let Ok(out) = Command::new("wpctl")
        .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
        .output()
    else {
        return (50, false);
    };
    let s = String::from_utf8_lossy(&out.stdout);
    let muted = s.contains("[MUTED]");
    let val = s
        .split_whitespace()
        .nth(1)
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(0.5);
    ((val * 100.0).round().clamp(0.0, 100.0) as u32, muted)
}

fn find_backlight() -> Option<(PathBuf, u32)> {
    let entries = fs::read_dir("/sys/class/backlight").ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if let Ok(max_s) = fs::read_to_string(p.join("max_brightness")) {
            if let Ok(max) = max_s.trim().parse::<u32>() {
                if max > 0 {
                    return Some((p, max));
                }
            }
        }
    }
    None
}

fn read_brightness_pct(path: &PathBuf, max: u32) -> u32 {
    let cur = fs::read_to_string(path.join("brightness"))
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(max);
    ((cur as f64 / max as f64) * 100.0).round().clamp(1.0, 100.0) as u32
}

fn read_battery_short() -> String {
    if let Ok(entries) = fs::read_dir("/sys/class/power_supply") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with("BAT") {
                continue;
            }
            if let Ok(cap) = fs::read_to_string(entry.path().join("capacity")) {
                let c = cap.trim();
                if !c.is_empty() {
                    return format!("{c}%");
                }
            }
        }
    }
    "AC".into()
}

fn read_power_mode() -> String {
    if let Ok(prof) = fs::read_to_string("/sys/firmware/acpi/platform_profile") {
        return match prof.trim() {
            "low-power" | "quiet" => "Saver".into(),
            "performance" => "Perf".into(),
            _ => "Balanced".into(),
        };
    }
    if let Ok(gov) =
        fs::read_to_string("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor")
    {
        return match gov.trim() {
            "powersave" => "Saver".into(),
            "performance" => "Perf".into(),
            _ => "Balanced".into(),
        };
    }
    "Balanced".into()
}

fn next_power_mode(cur: &str) -> &'static str {
    match cur {
        "Saver" => "Balanced",
        "Balanced" => "Perf",
        _ => "Saver",
    }
}

fn apply_power_mode(mode: &str) {
    let (profile, gov) = match mode {
        "Saver" => ("low-power", "powersave"),
        "Perf" => ("performance", "performance"),
        _ => ("balanced", "schedutil"),
    };
    let cmd = format!(
        "if [ -w /sys/firmware/acpi/platform_profile ]; then echo {profile} > /sys/firmware/acpi/platform_profile; \
         elif command -v powerprofilesctl >/dev/null 2>&1; then powerprofilesctl set {profile}; \
         else for f in /sys/devices/system/cpu/cpu*/cpufreq/scaling_governor; do [ -e \"$f\" ] && echo {gov} | doas tee \"$f\" >/dev/null; done; fi"
    );
    spawn_cmd(&cmd);
}

fn make_tile(
    icon: Image,
    title: &str,
    sub: &str,
) -> (Button, Label) {
    let btn = Button::new();
    btn.add_css_class("cc-tile");
    let inner = GtkBox::new(Orientation::Horizontal, 10);
    let txt = GtkBox::new(Orientation::Vertical, 1);
    txt.set_valign(Align::Center);
    let t_lbl = Label::new(Some(title));
    t_lbl.set_xalign(0.0);
    t_lbl.add_css_class("cc-tile-title");
    let s_lbl = Label::new(Some(sub));
    s_lbl.set_xalign(0.0);
    s_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
    s_lbl.add_css_class("cc-tile-sub");
    txt.append(&t_lbl);
    txt.append(&s_lbl);
    inner.append(&icon);
    inner.append(&txt);
    btn.set_child(Some(&inner));
    (btn, s_lbl)
}

pub fn build_control_center(
    bar_win: &ApplicationWindow,
    anchor: &Button,
    theme_icons: &Rc<RefCell<Vec<(Image, &'static [u8], &'static [u8])>>>,
    read_ram_fn: fn() -> String,
) -> Popover {
    let pop = Popover::new();
    pop.set_parent(anchor);
    pop.set_has_arrow(false);
    pop.set_offset(0, -8);
    pop.add_css_class("cc-popover");

    {
        let bw = bar_win.clone();
        pop.connect_closed(move |_| {
            bw.set_keyboard_mode(KeyboardMode::None);
        });
    }

    let (mon_w, mon_h) = crate::monitor_size();
    let root = GtkBox::new(Orientation::Vertical, 0);
    root.add_css_class("cc-root");
    root.set_size_request((mon_w * 28 / 100).clamp(360, 480), -1);

    // Stack switches cleanly between Controls, Calendar, and Wi-Fi (each with its own single header).
    let stack = Stack::new();
    stack.set_transition_type(StackTransitionType::Crossfade);
    stack.set_transition_duration(140);

    // --- Page 1: Controls (top bar + 2x2 mobile tiles + 2 sliders) ---
    let controls_page = GtkBox::new(Orientation::Vertical, 12);

    let hdr = GtkBox::new(Orientation::Horizontal, 8);
    let sys_lbl = Label::new(Some(&read_ram_fn()));
    sys_lbl.set_xalign(0.0);
    sys_lbl.set_hexpand(true);
    sys_lbl.add_css_class("cc-subtitle");
    hdr.append(&sys_lbl);

    let act_box = GtkBox::new(Orientation::Horizontal, 6);
    let gear_btn = Button::new();
    let gear_ic = img_from_bytes(ICON_GEAR_LIGHT, 14);
    theme_icons
        .borrow_mut()
        .push((gear_ic.clone(), ICON_GEAR_LIGHT, ICON_GEAR_DARK));
    gear_btn.set_child(Some(&gear_ic));
    gear_btn.set_tooltip_text(Some("Settings"));
    gear_btn.add_css_class("cc-icon-btn");
    let pop_c = pop.clone();
    gear_btn.connect_clicked(move |_| {
        pop_c.popdown();
        spawn_cmd("slick-settings");
    });

    let lock_btn = Button::new();
    let lock_ic = img_from_bytes(ICON_LOCK_LIGHT, 14);
    theme_icons
        .borrow_mut()
        .push((lock_ic.clone(), ICON_LOCK_LIGHT, ICON_LOCK_DARK));
    lock_btn.set_child(Some(&lock_ic));
    lock_btn.set_tooltip_text(Some("Lock Screen"));
    lock_btn.add_css_class("cc-icon-btn");
    let pop_c = pop.clone();
    lock_btn.connect_clicked(move |_| {
        pop_c.popdown();
        spawn_cmd("slick-lock");
    });

    let pwr_btn = Button::new();
    let pwr_ic = img_from_bytes(ICON_POWER_LIGHT, 14);
    theme_icons
        .borrow_mut()
        .push((pwr_ic.clone(), ICON_POWER_LIGHT, ICON_POWER_DARK));
    pwr_btn.set_child(Some(&pwr_ic));
    pwr_btn.set_tooltip_text(Some("Power Options"));
    pwr_btn.add_css_class("cc-icon-btn");

    act_box.append(&gear_btn);
    act_box.append(&lock_btn);
    act_box.append(&pwr_btn);
    hdr.append(&act_box);
    controls_page.append(&hdr);

    // Collapsible Power sub-row (Reboot / Power Off).
    let pwr_drawer = GtkBox::new(Orientation::Horizontal, 8);
    pwr_drawer.set_visible(false);
    for (lbl, cmd) in [("Reboot", "doas reboot"), ("Power Off", "doas poweroff")] {
        let b = Button::with_label(lbl);
        b.set_hexpand(true);
        b.add_css_class("cc-danger-btn");
        let cmd_s = cmd.to_string();
        let pop_c = pop.clone();
        b.connect_clicked(move |_| {
            pop_c.popdown();
            spawn_cmd(&cmd_s);
        });
        pwr_drawer.append(&b);
    }
    controls_page.append(&pwr_drawer);
    {
        let pwr_drawer_c = pwr_drawer.clone();
        pwr_btn.connect_clicked(move |_| {
            pwr_drawer_c.set_visible(!pwr_drawer_c.is_visible());
        });
    }

    let row1 = GtkBox::new(Orientation::Horizontal, 10);
    row1.set_homogeneous(true);
    let wifi_ic = img_from_bytes(ICON_WIFI_LIGHT, 20);
    theme_icons
        .borrow_mut()
        .push((wifi_ic.clone(), ICON_WIFI_LIGHT, ICON_WIFI_DARK));
    let (wifi_btn, wifi_sub) = make_tile(wifi_ic, "Network", "Checking...");
    let bt_ic = img_from_bytes(ICON_BT, 20);
    let (bt_btn, bt_sub) = make_tile(bt_ic, "Bluetooth", "Off");
    row1.append(&wifi_btn);
    row1.append(&bt_btn);
    controls_page.append(&row1);

    let row2 = GtkBox::new(Orientation::Horizontal, 10);
    row2.set_homogeneous(true);
    let bat_ic = img_from_bytes(ICON_BAT_LIGHT, 20);
    theme_icons
        .borrow_mut()
        .push((bat_ic.clone(), ICON_BAT_LIGHT, ICON_BAT_DARK));
    let (mode_btn, mode_sub) = make_tile(bat_ic, "Power", "Balanced");
    let cal_ic = img_from_bytes(ICON_CAL_LIGHT, 20);
    theme_icons
        .borrow_mut()
        .push((cal_ic.clone(), ICON_CAL_LIGHT, ICON_CAL_DARK));
    let (cal_btn, cal_sub) =
        make_tile(cal_ic, "Calendar", &Local::now().format("%a, %b %d").to_string());
    row2.append(&mode_btn);
    row2.append(&cal_btn);
    controls_page.append(&row2);

    // Volume pill slider.
    let vol_pill = GtkBox::new(Orientation::Horizontal, 8);
    vol_pill.add_css_class("cc-slider-pill");
    let mute_btn = Button::new();
    mute_btn.add_css_class("cc-slider-icon-btn");
    let vol_ic = img_from_bytes(ICON_VOL_LIGHT, 15);
    theme_icons
        .borrow_mut()
        .push((vol_ic.clone(), ICON_VOL_LIGHT, ICON_VOL_DARK));
    mute_btn.set_child(Some(&vol_ic));
    mute_btn.set_tooltip_text(Some("Mute / Unmute"));
    let vol_scale = Scale::with_range(Orientation::Horizontal, 0.0, 100.0, 2.0);
    vol_scale.set_hexpand(true);
    vol_scale.set_draw_value(false);
    vol_scale.add_css_class("cc-scale");
    let vol_pct_lbl = Label::new(Some("50%"));
    vol_pct_lbl.set_width_chars(4);
    vol_pct_lbl.set_xalign(1.0);
    vol_pct_lbl.add_css_class("cc-subtitle");
    vol_pill.append(&mute_btn);
    vol_pill.append(&vol_scale);
    vol_pill.append(&vol_pct_lbl);
    controls_page.append(&vol_pill);

    // Brightness pill slider.
    let backlight = Rc::new(find_backlight());
    let bri_pill = GtkBox::new(Orientation::Horizontal, 8);
    bri_pill.add_css_class("cc-slider-pill");
    let bri_tag = Label::new(Some("Bright"));
    bri_tag.add_css_class("cc-row-label");
    let bri_scale = Scale::with_range(Orientation::Horizontal, 5.0, 100.0, 5.0);
    bri_scale.set_hexpand(true);
    bri_scale.set_draw_value(false);
    bri_scale.add_css_class("cc-scale");
    let bri_pct_lbl = Label::new(Some("100%"));
    bri_pct_lbl.set_width_chars(4);
    bri_pct_lbl.set_xalign(1.0);
    bri_pct_lbl.add_css_class("cc-subtitle");
    if backlight.is_none() {
        bri_scale.set_sensitive(false);
        bri_pct_lbl.set_text("N/A");
    } else {
        let bl_c = Rc::clone(&backlight);
        let lbl_c = bri_pct_lbl.clone();
        bri_scale.connect_value_changed(move |s| {
            if let Some((ref path, max)) = *bl_c {
                let pct = s.value().round() as u32;
                lbl_c.set_text(&format!("{pct}%"));
                let raw = ((pct as f64 / 100.0) * max as f64).round().max(1.0) as u32;
                let cmd = format!(
                    "echo {raw} | tee {}/brightness >/dev/null 2>&1 || echo {raw} | doas tee {}/brightness >/dev/null",
                    path.display(),
                    path.display()
                );
                spawn_cmd(&cmd);
            }
        });
    }
    bri_pill.append(&bri_tag);
    bri_pill.append(&bri_scale);
    bri_pill.append(&bri_pct_lbl);
    controls_page.append(&bri_pill);

    // --- Page 2: Calendar ---
    let cal_page = GtkBox::new(Orientation::Vertical, 8);
    let cal_hdr = GtkBox::new(Orientation::Horizontal, 8);
    let cal_back = Button::with_label("Back");
    cal_back.add_css_class("cc-mini-btn");
    let cal_title = Label::new(Some(&Local::now().format("%B %Y").to_string()));
    cal_title.set_xalign(0.0);
    cal_title.set_hexpand(true);
    cal_title.add_css_class("cc-tile-title");
    cal_hdr.append(&cal_back);
    cal_hdr.append(&cal_title);
    let cal = Calendar::new();
    cal.add_css_class("cc-calendar");
    cal_page.append(&cal_hdr);
    cal_page.append(&cal);

    // --- Page 3: Wi-Fi (macOS-style: Switch, Known Networks, Other Networks, Other..., Settings...) ---
    let wifi_page = GtkBox::new(Orientation::Vertical, 8);
    let wifi_hdr = GtkBox::new(Orientation::Horizontal, 8);
    let wifi_back = Button::with_label("Back");
    wifi_back.add_css_class("cc-mini-btn");
    let wifi_page_title = Label::new(Some("Wi-Fi"));
    wifi_page_title.set_xalign(0.0);
    wifi_page_title.set_hexpand(true);
    wifi_page_title.add_css_class("cc-tile-title");
    let wifi_switch = Switch::new();
    wifi_switch.set_valign(Align::Center);
    wifi_switch.set_active(true);
    wifi_switch.add_css_class("cc-switch");
    wifi_hdr.append(&wifi_back);
    wifi_hdr.append(&wifi_page_title);
    wifi_hdr.append(&wifi_switch);
    wifi_page.append(&wifi_hdr);

    let wifi_sep0 = Separator::new(Orientation::Horizontal);
    wifi_sep0.add_css_class("cc-hairline");
    wifi_page.append(&wifi_sep0);

    let wifi_status_lbl = Label::new(Some(""));
    wifi_status_lbl.set_xalign(0.0);
    wifi_status_lbl.set_wrap(true);
    wifi_status_lbl.set_visible(false);
    wifi_status_lbl.add_css_class("cc-subtitle");
    wifi_page.append(&wifi_status_lbl);

    let wifi_list = GtkBox::new(Orientation::Vertical, 2);
    let wifi_scroll = ScrolledWindow::builder()
        .min_content_height((mon_h * 36 / 100).clamp(220, 420))
        .max_content_height((mon_h * 46 / 100).clamp(260, 520))
        .child(&wifi_list)
        .build();
    wifi_scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);
    wifi_page.append(&wifi_scroll);

    // Inline password prompt (for secured Other networks or hidden "Other..." join).
    let wifi_pw_box = GtkBox::new(Orientation::Vertical, 8);
    wifi_pw_box.add_css_class("cc-sheet");
    wifi_pw_box.set_visible(false);
    let wifi_pw_title = Label::new(Some("Enter password"));
    wifi_pw_title.set_xalign(0.0);
    wifi_pw_title.add_css_class("cc-tile-title");
    let wifi_ssid_entry = Entry::builder()
        .placeholder_text("Network Name (SSID)")
        .hexpand(true)
        .build();
    wifi_ssid_entry.add_css_class("cc-entry");
    wifi_ssid_entry.set_visible(false);
    let wifi_pw_entry = Entry::builder()
        .placeholder_text("Password")
        .visibility(false)
        .hexpand(true)
        .build();
    wifi_pw_entry.add_css_class("cc-entry");
    let wifi_pw_btns = GtkBox::new(Orientation::Horizontal, 8);
    let wifi_cancel_btn = Button::with_label("Cancel");
    wifi_cancel_btn.set_hexpand(true);
    wifi_cancel_btn.add_css_class("cc-mini-btn");
    let wifi_conn_btn = Button::with_label("Join");
    wifi_conn_btn.set_hexpand(true);
    wifi_conn_btn.add_css_class("cc-sheet-primary");
    wifi_pw_btns.append(&wifi_cancel_btn);
    wifi_pw_btns.append(&wifi_conn_btn);
    wifi_pw_box.append(&wifi_pw_title);
    wifi_pw_box.append(&wifi_ssid_entry);
    wifi_pw_box.append(&wifi_pw_entry);
    wifi_pw_box.append(&wifi_pw_btns);
    wifi_page.append(&wifi_pw_box);

    let wifi_sep_foot = Separator::new(Orientation::Horizontal);
    wifi_sep_foot.add_css_class("cc-hairline");
    wifi_page.append(&wifi_sep_foot);

    let wifi_foot = GtkBox::new(Orientation::Vertical, 2);
    let wifi_other_btn = Button::with_label("Other...");
    wifi_other_btn.add_css_class("cc-menu-link");
    if let Some(l) = wifi_other_btn.child().and_then(|w| w.downcast::<Label>().ok()) {
        l.set_xalign(0.0);
    }
    let wifi_settings_btn = Button::with_label("Wi-Fi Settings...");
    wifi_settings_btn.add_css_class("cc-menu-link");
    if let Some(l) = wifi_settings_btn.child().and_then(|w| w.downcast::<Label>().ok()) {
        l.set_xalign(0.0);
    }
    wifi_foot.append(&wifi_other_btn);
    wifi_foot.append(&wifi_settings_btn);
    wifi_page.append(&wifi_foot);

    stack.add_named(&controls_page, Some("controls"));
    stack.add_named(&cal_page, Some("calendar"));
    stack.add_named(&wifi_page, Some("wifi"));
    stack.set_visible_child_name("controls");
    root.append(&stack);

    pop.set_child(Some(&root));

    // Interactions.
    {
        let stack_c = stack.clone();
        cal_btn.connect_clicked(move |_| stack_c.set_visible_child_name("calendar"));
    }
    {
        let stack_c = stack.clone();
        cal_back.connect_clicked(move |_| stack_c.set_visible_child_name("controls"));
    }
    {
        let stack_c = stack.clone();
        wifi_back.connect_clicked(move |_| stack_c.set_visible_child_name("controls"));
    }

    let selected_net: Rc<RefCell<Option<WifiNet>>> = Rc::new(RefCell::new(None));
    let hidden_join_mode = Rc::new(RefCell::new(false));
    let wifi_enabled = Rc::new(RefCell::new(true));
    let refresh_wifi_fn: Rc<RefCell<Option<Box<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    {
        let wifi_list_c = wifi_list.clone();
        let wifi_status_c = wifi_status_lbl.clone();
        let pw_box_c = wifi_pw_box.clone();
        let pw_title_c = wifi_pw_title.clone();
        let ssid_ent_c = wifi_ssid_entry.clone();
        let pw_entry_c = wifi_pw_entry.clone();
        let sel_net_c = Rc::clone(&selected_net);
        let hid_c = Rc::clone(&hidden_join_mode);
        let enabled_c = Rc::clone(&wifi_enabled);
        let theme_icons_wifi = Rc::clone(theme_icons);
        let refresh_weak = Rc::downgrade(&refresh_wifi_fn);

        let append_net_row = move |container: &GtkBox, net: &WifiNet, iface: &str| {
            let row = GtkBox::new(Orientation::Horizontal, 6);
            let main_btn = Button::new();
            main_btn.set_hexpand(true);
            main_btn.add_css_class("cc-mac-row");
            let row_box = GtkBox::new(Orientation::Horizontal, 10);
            row_box.set_hexpand(true);
            row_box.set_halign(Align::Fill);

            let badge = CenterBox::new();
            badge.set_valign(Align::Center);
            badge.set_hexpand(false);
            badge.add_css_class(if net.connected {
                "cc-mac-badge-on"
            } else {
                "cc-mac-badge-off"
            });
            let w_ic = img_from_bytes(ICON_WIFI_DARK, 14);
            badge.set_center_widget(Some(&w_ic));

            let s_lbl = Label::new(Some(&net.ssid));
            s_lbl.set_xalign(0.0);
            s_lbl.set_halign(Align::Fill);
            s_lbl.set_hexpand(true);
            s_lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            s_lbl.add_css_class("cc-net-name");

            row_box.append(&badge);
            row_box.append(&s_lbl);
            if !net.security.contains("open") {
                let is_light = std::env::var("HOME")
                    .ok()
                    .and_then(|h| fs::read_to_string(format!("{h}/.config/slickos/theme")).ok())
                    .map(|s| s.trim() == "light")
                    .unwrap_or(false);
                let lock_bytes = if is_light { ICON_LOCK_LIGHT } else { ICON_LOCK_DARK };
                let lock_ic = img_from_bytes(lock_bytes, 13);
                lock_ic.set_halign(Align::End);
                lock_ic.set_opacity(0.68);
                theme_icons_wifi
                    .borrow_mut()
                    .push((lock_ic.clone(), ICON_LOCK_LIGHT, ICON_LOCK_DARK));
                row_box.append(&lock_ic);
            }
            main_btn.set_child(Some(&row_box));
            row.append(&main_btn);

            if net.saved || net.connected {
                let more_btn = Button::with_label("···");
                more_btn.add_css_class("cc-mac-more");
                let net_m = net.clone();
                let iface_m = iface.to_string();
                let status_m = wifi_status_c.clone();
                let ref_w = refresh_weak.clone();
                more_btn.connect_clicked(move |btn| {
                    let mpop = Popover::new();
                    mpop.set_parent(btn);
                    mpop.set_has_arrow(false);
                    mpop.add_css_class("desktop-popover");
                    let mbox = GtkBox::new(Orientation::Vertical, 2);
                    mbox.set_margin_top(6);
                    mbox.set_margin_bottom(6);
                    mbox.set_margin_start(6);
                    mbox.set_margin_end(6);

                    if net_m.connected {
                        let d_btn = Button::with_label("Disconnect");
                        d_btn.add_css_class("desktop-menu-item");
                        if let Some(l) = d_btn.child().and_then(|w| w.downcast::<Label>().ok()) {
                            l.set_xalign(0.0);
                        }
                        let iface_d = iface_m.clone();
                        let st_d = status_m.clone();
                        let rw = ref_w.clone();
                        let mp = mpop.clone();
                        d_btn.connect_clicked(move |_| {
                            mp.popdown();
                            if is_demo_wifi() {
                                DEMO_NETS.with(|d| {
                                    for n in d.borrow_mut().iter_mut() {
                                        n.connected = false;
                                    }
                                });
                            } else {
                                let _ = Command::new("iwctl")
                                    .args(["station", &iface_d, "disconnect"])
                                    .status();
                            }
                            st_d.set_visible(false);
                            if let Some(rc) = rw.upgrade() {
                                if let Some(f) = rc.borrow().as_ref() {
                                    f();
                                }
                            }
                        });
                        mbox.append(&d_btn);
                    }

                    let f_btn = Button::with_label("Forget This Network");
                    f_btn.add_css_class("desktop-menu-item");
                    if let Some(l) = f_btn.child().and_then(|w| w.downcast::<Label>().ok()) {
                        l.set_xalign(0.0);
                    }
                    let ssid_f = net_m.ssid.clone();
                    let st_f = status_m.clone();
                    let rw = ref_w.clone();
                    let mp = mpop.clone();
                    f_btn.connect_clicked(move |_| {
                        mp.popdown();
                        if is_demo_wifi() {
                            DEMO_NETS.with(|d| {
                                for n in d.borrow_mut().iter_mut() {
                                    if n.ssid == ssid_f {
                                        n.connected = false;
                                        n.saved = false;
                                    }
                                }
                            });
                        } else {
                            let _ = Command::new("iwctl")
                                .args(["known-networks", &ssid_f, "forget"])
                                .status();
                        }
                        st_f.set_text(&format!("Forgot {ssid_f}"));
                        st_f.set_visible(true);
                        if let Some(rc) = rw.upgrade() {
                            if let Some(f) = rc.borrow().as_ref() {
                                f();
                            }
                        }
                    });
                    mbox.append(&f_btn);
                    mpop.set_child(Some(&mbox));
                    let mp_un = mpop.clone();
                    mpop.connect_closed(move |_| {
                        let p = mp_un.clone();
                        glib::idle_add_local_once(move || p.unparent());
                    });
                    mpop.popup();
                });
                row.append(&more_btn);
            }

            let net_c = net.clone();
            let iface_c = iface.to_string();
            let sel_c = Rc::clone(&sel_net_c);
            let hid_cc = Rc::clone(&hid_c);
            let pw_b = pw_box_c.clone();
            let pw_t = pw_title_c.clone();
            let ss_e = ssid_ent_c.clone();
            let pw_e = pw_entry_c.clone();
            let st_c = wifi_status_c.clone();
            let rw = refresh_weak.clone();
            main_btn.connect_clicked(move |_| {
                if net_c.connected {
                    return;
                }
                let needs_pw = !net_c.saved && !net_c.security.contains("open");
                if needs_pw {
                    *hid_cc.borrow_mut() = false;
                    *sel_c.borrow_mut() = Some(net_c.clone());
                    pw_t.set_text(&format!("Password for \"{}\"", net_c.ssid));
                    ss_e.set_visible(false);
                    pw_e.set_text("");
                    pw_b.set_visible(true);
                    pw_e.grab_focus();
                } else {
                    st_c.set_text(&format!("Connecting to {}...", net_c.ssid));
                    st_c.set_visible(true);
                    let ok = if is_demo_wifi() {
                        DEMO_NETS.with(|d| {
                            for n in d.borrow_mut().iter_mut() {
                                n.connected = n.ssid == net_c.ssid;
                            }
                        });
                        true
                    } else {
                        Command::new("iwctl")
                            .args(["station", &iface_c, "connect", &net_c.ssid])
                            .status()
                            .map(|s| s.success())
                            .unwrap_or(false)
                    };
                    if ok {
                        st_c.set_visible(false);
                        if let Some(rc) = rw.upgrade() {
                            if let Some(f) = rc.borrow().as_ref() {
                                f();
                            }
                        }
                    } else {
                        st_c.set_text(&format!("Could not connect to {}", net_c.ssid));
                    }
                }
            });

            container.append(&row);
        };

        let wifi_list_r = wifi_list.clone();
        let wifi_status_r = wifi_status_lbl.clone();
        let pw_box_r = wifi_pw_box.clone();
        let wifi_other_r = wifi_other_btn.clone();
        let wifi_tile_btn_r = wifi_btn.clone();
        let wifi_tile_sub_r = wifi_sub.clone();
        let do_refresh: Box<dyn Fn()> = Box::new(move || {
            while let Some(ch) = wifi_list_r.first_child() {
                wifi_list_r.remove(&ch);
            }
            pw_box_r.set_visible(false);

            if !*enabled_c.borrow() {
                wifi_status_r.set_text("Wi-Fi is turned off");
                wifi_status_r.set_visible(true);
                wifi_other_r.set_visible(false);
                wifi_tile_btn_r.remove_css_class("active");
                wifi_tile_sub_r.set_text("Off");
                return;
            }
            wifi_other_r.set_visible(true);

            let (net_up, net_name) = read_net_summary();
            wifi_tile_sub_r.set_text(&net_name);
            if net_up {
                wifi_tile_btn_r.add_css_class("active");
            } else {
                wifi_tile_btn_r.remove_css_class("active");
            }

            let Some(iface) = find_wifi_iface() else {
                let (_, net_desc) = read_net_summary();
                wifi_status_r.set_text(&format!("{net_desc} (no Wi-Fi adapter)"));
                wifi_status_r.set_visible(true);
                return;
            };

            let nets = scan_wifi_networks(&iface);
            if nets.is_empty() {
                wifi_status_r.set_text("No Wi-Fi networks found.");
                wifi_status_r.set_visible(true);
                return;
            }
            wifi_status_r.set_visible(false);

            let known: Vec<&WifiNet> = nets.iter().filter(|n| n.connected || n.saved).collect();
            let others: Vec<&WifiNet> = nets.iter().filter(|n| !n.connected && !n.saved).collect();

            if !known.is_empty() {
                let hdr = Label::new(Some("Known Network"));
                hdr.set_xalign(0.0);
                hdr.add_css_class("cc-sec-hdr");
                wifi_list_r.append(&hdr);
                for n in known {
                    append_net_row(&wifi_list_r, n, &iface);
                }
            }

            if !others.is_empty() {
                if !wifi_list_r.first_child().is_none() {
                    let sp = Separator::new(Orientation::Horizontal);
                    sp.add_css_class("cc-hairline");
                    sp.set_margin_top(4);
                    sp.set_margin_bottom(4);
                    wifi_list_r.append(&sp);
                }
                let hdr = Label::new(Some("Other Networks"));
                hdr.set_xalign(0.0);
                hdr.add_css_class("cc-sec-hdr");
                wifi_list_r.append(&hdr);
                for n in others {
                    append_net_row(&wifi_list_r, n, &iface);
                }
            }
        });

        *refresh_wifi_fn.borrow_mut() = Some(do_refresh);
    }

    {
        let stack_c = stack.clone();
        let ref_c = Rc::clone(&refresh_wifi_fn);
        wifi_btn.connect_clicked(move |_| {
            stack_c.set_visible_child_name("wifi");
            if let Some(f) = ref_c.borrow().as_ref() {
                f();
            }
        });
    }
    {
        let en_c = Rc::clone(&wifi_enabled);
        let ref_c = Rc::clone(&refresh_wifi_fn);
        wifi_switch.connect_state_set(move |_, state| {
            *en_c.borrow_mut() = state;
            if let Some(iface) = find_wifi_iface() {
                if !is_demo_wifi() {
                    let val = if state { "on" } else { "off" };
                    let _ = Command::new("iwctl")
                        .args(["device", &iface, "set-property", "Powered", val])
                        .status();
                } else if !state {
                    DEMO_NETS.with(|d| {
                        for n in d.borrow_mut().iter_mut() {
                            n.connected = false;
                        }
                    });
                }
            }
            if let Some(f) = ref_c.borrow().as_ref() {
                f();
            }
            glib::Propagation::Proceed
        });
    }
    {
        let hid_c = Rc::clone(&hidden_join_mode);
        let pw_b = wifi_pw_box.clone();
        let pw_t = wifi_pw_title.clone();
        let ss_e = wifi_ssid_entry.clone();
        let pw_e = wifi_pw_entry.clone();
        wifi_other_btn.connect_clicked(move |_| {
            *hid_c.borrow_mut() = true;
            pw_t.set_text("Join Hidden Network");
            ss_e.set_text("");
            ss_e.set_visible(true);
            pw_e.set_text("");
            pw_b.set_visible(true);
            ss_e.grab_focus();
        });
    }
    {
        let pop_c = pop.clone();
        wifi_settings_btn.connect_clicked(move |_| {
            pop_c.popdown();
            spawn_cmd("slick-settings");
        });
    }
    {
        let pw_box_c = wifi_pw_box.clone();
        wifi_cancel_btn.connect_clicked(move |_| pw_box_c.set_visible(false));
    }
    {
        let sel_c = Rc::clone(&selected_net);
        let hid_c = Rc::clone(&hidden_join_mode);
        let ss_ent = wifi_ssid_entry.clone();
        let pw_ent = wifi_pw_entry.clone();
        let pw_box_c = wifi_pw_box.clone();
        let status_c = wifi_status_lbl.clone();
        let ref_c = Rc::clone(&refresh_wifi_fn);
        let connect_action = move || {
            let Some(iface) = find_wifi_iface() else {
                return;
            };
            let ssid = if *hid_c.borrow() {
                ss_ent.text().trim().to_string()
            } else if let Some(net) = sel_c.borrow().clone() {
                net.ssid
            } else {
                return;
            };
            if ssid.is_empty() {
                return;
            }
            let pass = pw_ent.text().to_string();
            status_c.set_text(&format!("Connecting to {ssid}..."));
            status_c.set_visible(true);
            let ok = if is_demo_wifi() {
                if pass.len() >= 4 || pass.is_empty() && *hid_c.borrow() {
                    DEMO_NETS.with(|d| {
                        let mut list = d.borrow_mut();
                        for n in list.iter_mut() {
                            n.connected = n.ssid == ssid;
                            if n.ssid == ssid {
                                n.saved = true;
                            }
                        }
                        if !list.iter().any(|n| n.ssid == ssid) {
                            list.push(WifiNet {
                                ssid: ssid.clone(),
                                security: "psk".into(),
                                connected: true,
                                saved: true,
                            });
                        }
                    });
                    true
                } else {
                    false
                }
            } else if pass.is_empty() {
                Command::new("iwctl")
                    .args(["station", &iface, "connect-hidden", &ssid])
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
            } else {
                Command::new("iwctl")
                    .args(["--passphrase", &pass, "station", &iface, "connect", &ssid])
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false)
            };
            if ok {
                pw_box_c.set_visible(false);
                status_c.set_visible(false);
                if let Some(f) = ref_c.borrow().as_ref() {
                    f();
                }
            } else {
                status_c.set_text("Connection failed. Check password and try again.");
                status_c.set_visible(true);
            }
        };
        let ca1 = connect_action.clone();
        wifi_conn_btn.connect_clicked(move |_| ca1());
        wifi_pw_entry.connect_activate(move |_| connect_action());
    }

    let bt_powered = Rc::new(RefCell::new(false));
    {
        let bt_powered_c = Rc::clone(&bt_powered);
        let bt_btn_c = bt_btn.clone();
        let bt_sub_c = bt_sub.clone();
        bt_btn.connect_clicked(move |_| {
            if read_bt_powered().is_none() {
                spawn_cmd("slick-settings");
                return;
            }
            let next = !*bt_powered_c.borrow();
            *bt_powered_c.borrow_mut() = next;
            let arg = if next { "on" } else { "off" };
            let _ = Command::new("bluetoothctl").args(["power", arg]).spawn();
            if next {
                bt_btn_c.add_css_class("active");
                bt_sub_c.set_text("On");
            } else {
                bt_btn_c.remove_css_class("active");
                bt_sub_c.set_text("Off");
            }
        });
    }

    let power_mode_state = Rc::new(RefCell::new(read_power_mode()));
    {
        let pm_c = Rc::clone(&power_mode_state);
        let mode_sub_c = mode_sub.clone();
        mode_btn.connect_clicked(move |_| {
            let next = next_power_mode(&pm_c.borrow());
            *pm_c.borrow_mut() = next.to_string();
            apply_power_mode(next);
            let bat = read_battery_short();
            mode_sub_c.set_text(&format!("{next} ({bat})"));
        });
    }

    {
        let lbl_c = vol_pct_lbl.clone();
        vol_scale.connect_value_changed(move |s| {
            let v = s.value().round() as u32;
            lbl_c.set_text(&format!("{v}%"));
            let _ = Command::new("wpctl")
                .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &format!("{v}%")])
                .spawn();
        });
        mute_btn.connect_clicked(move |_| {
            let _ = Command::new("wpctl")
                .args(["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"])
                .spawn();
        });
    }

    // Refresh live state every time the Control Center opens.
    let stack_open = stack.clone();
    let sys_c = sys_lbl.clone();
    let wifi_btn_c = wifi_btn.clone();
    let wifi_sub_c = wifi_sub.clone();
    let bt_btn_c = bt_btn.clone();
    let bt_sub_c = bt_sub.clone();
    let bt_pow_c = Rc::clone(&bt_powered);
    let pm_open = Rc::clone(&power_mode_state);
    let mode_sub_open = mode_sub.clone();
    let cal_sub_open = cal_sub.clone();
    let cal_title_open = cal_title.clone();
    let vol_scale_c = vol_scale.clone();
    let vol_lbl_c = vol_pct_lbl.clone();
    let bri_scale_c = bri_scale.clone();
    let bri_lbl_c = bri_pct_lbl.clone();
    let bl_ref = Rc::clone(&backlight);
    let pwr_drawer_open = pwr_drawer.clone();
    let bw_open = bar_win.clone();
    let pop_c = pop.clone();
    let wifi_enabled_open = Rc::clone(&wifi_enabled);
    let wifi_sw_open = wifi_switch.clone();
    anchor.connect_clicked(move |_| {
        bw_open.set_keyboard_mode(KeyboardMode::OnDemand);
        stack_open.set_visible_child_name("controls");
        pwr_drawer_open.set_visible(false);
        sys_c.set_text(&read_ram_fn());
        cal_sub_open.set_text(&Local::now().format("%a, %b %d").to_string());
        cal_title_open.set_text(&Local::now().format("%B %Y").to_string());

        let wf_on = *wifi_enabled_open.borrow();
        wifi_sw_open.set_active(wf_on);
        if !wf_on {
            wifi_btn_c.remove_css_class("active");
            wifi_sub_c.set_text("Off");
        } else {
            let (net_up, net_name) = read_net_summary();
            wifi_sub_c.set_text(&net_name);
            if net_up {
                wifi_btn_c.add_css_class("active");
            } else {
                wifi_btn_c.remove_css_class("active");
            }
        }

        match read_bt_powered() {
            Some(true) => {
                *bt_pow_c.borrow_mut() = true;
                bt_btn_c.add_css_class("active");
                bt_sub_c.set_text("On");
            }
            Some(false) => {
                *bt_pow_c.borrow_mut() = false;
                bt_btn_c.remove_css_class("active");
                bt_sub_c.set_text("Off");
            }
            None => {
                *bt_pow_c.borrow_mut() = false;
                bt_btn_c.remove_css_class("active");
                bt_sub_c.set_text("Unavailable");
            }
        }

        let cur_mode = read_power_mode();
        *pm_open.borrow_mut() = cur_mode.clone();
        let bat = read_battery_short();
        mode_sub_open.set_text(&format!("{cur_mode} ({bat})"));

        let (vpct, muted) = read_volume_pct();
        vol_scale_c.set_value(vpct as f64);
        let v_str = if muted {
            "Mute".to_string()
        } else {
            format!("{vpct}%")
        };
        vol_lbl_c.set_text(&v_str);

        if let Some((ref path, max)) = *bl_ref {
            let bpct = read_brightness_pct(path, max);
            bri_scale_c.set_value(bpct as f64);
            bri_lbl_c.set_text(&format!("{bpct}%"));
        }

        pop_c.popup();
    });

    pop
}
