use chrono::Local;
use gtk4::gdk::Texture;
use gtk4::gio::ApplicationFlags;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Application, ApplicationWindow, Box as GtkBox, Button, ContentFit, CssProvider, Image,
    Label, Orientation, Overlay, PasswordEntry, Picture, Popover,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

const LOCK_CSS: &str = include_str!("lock.css");
const ICON_LOGO: &[u8] = include_bytes!("../assets/logo.png");
const ICON_WIFI: &[u8] = include_bytes!("../assets/lock_wifi.png");
const ICON_WIFI_OFF: &[u8] = include_bytes!("../assets/tray_net_off.png");
const ICON_BATTERY: &[u8] = include_bytes!("../assets/lock_battery.png");
const ICON_GEAR: &[u8] = include_bytes!("../assets/lock_gear.png");
const ICON_POWER: &[u8] = include_bytes!("../assets/lock_power.png");

fn read_wallpaper_path() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/slick".into());
    let cfg = PathBuf::from(&home).join(".config/slickos/wallpaper");
    if let Ok(raw) = fs::read_to_string(cfg) {
        let p = PathBuf::from(raw.trim());
        if p.is_file() {
            return p;
        }
    }
    PathBuf::from("/usr/share/slickos/wallpaper.png")
}

fn read_battery_text() -> String {
    if let Ok(entries) = fs::read_dir("/sys/class/power_supply") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("BAT") {
                if let Ok(cap) = fs::read_to_string(entry.path().join("capacity")) {
                    return format!("{}%", cap.trim());
                }
            }
        }
    }
    "100%".to_string()
}

fn read_net_online() -> bool {
    let Ok(entries) = fs::read_dir("/sys/class/net") else {
        return false;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name == "lo" {
            continue;
        }
        if let Ok(state) = fs::read_to_string(entry.path().join("operstate")) {
            if state.trim() == "up" {
                return true;
            }
        }
    }
    false
}

fn image_from_png(bytes: &'static [u8], size: i32) -> Image {
    let img = Image::new();
    img.set_pixel_size(size);
    img.set_halign(Align::Center);
    img.set_valign(Align::Center);
    if let Ok(tex) = Texture::from_bytes(&glib::Bytes::from_static(bytes)) {
        img.set_paintable(Some(&tex));
    }
    img
}

fn lock_marker_path() -> PathBuf {
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/user/1000".into());
    PathBuf::from(dir).join("slick-lock.active")
}

fn verify_password(user: &str, password: &str) -> bool {
    let Ok(mut child) = Command::new("doas")
        .args(["slick-check-pw", user])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = writeln!(stdin, "{password}");
    }
    child.wait().map(|s| s.success()).unwrap_or(false)
}

fn build_lock_ui(app: &Application) {
    let provider = CssProvider::new();
    provider.load_from_data(LOCK_CSS);
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    let win = ApplicationWindow::builder()
        .application(app)
        .decorated(false)
        .title("SlickOS Lock")
        .build();
    win.add_css_class("lock-window");
    win.init_layer_shell();
    win.set_layer(Layer::Overlay);
    win.set_exclusive_zone(-1);
    win.set_keyboard_mode(KeyboardMode::Exclusive);
    win.set_namespace("slick-lock");
    win.set_anchor(Edge::Top, true);
    win.set_anchor(Edge::Bottom, true);
    win.set_anchor(Edge::Left, true);
    win.set_anchor(Edge::Right, true);

    let root_overlay = Overlay::new();
    root_overlay.set_hexpand(true);
    root_overlay.set_vexpand(true);

    let wp_path = read_wallpaper_path();
    let bg = Picture::for_filename(&wp_path);
    bg.set_content_fit(ContentFit::Cover);
    bg.set_hexpand(true);
    bg.set_vexpand(true);
    root_overlay.set_child(Some(&bg));

    let scrim = GtkBox::new(Orientation::Vertical, 0);
    scrim.add_css_class("lock-scrim");
    scrim.set_hexpand(true);
    scrim.set_vexpand(true);

    // Top row: Date/Clock on left, Wi-Fi/Battery pill on right
    let top_row = GtkBox::new(Orientation::Horizontal, 12);
    top_row.set_margin_top(44);
    top_row.set_margin_start(52);
    top_row.set_margin_end(52);

    let clock_box = GtkBox::new(Orientation::Vertical, 0);
    clock_box.set_halign(Align::Start);
    clock_box.set_hexpand(true);

    let date_lbl = Label::new(Some(&Local::now().format("%A, %B %-d").to_string()));
    date_lbl.add_css_class("lock-date");
    date_lbl.set_halign(Align::Start);

    let time_lbl = Label::new(Some(&Local::now().format("%H:%M").to_string()));
    time_lbl.add_css_class("lock-clock");
    time_lbl.set_halign(Align::Start);

    clock_box.append(&date_lbl);
    clock_box.append(&time_lbl);
    top_row.append(&clock_box);

    let status_pill = GtkBox::new(Orientation::Horizontal, 10);
    status_pill.add_css_class("lock-status-pill");
    status_pill.set_valign(Align::Start);
    let net_ic = image_from_png(if read_net_online() { ICON_WIFI } else { ICON_WIFI_OFF }, 22);
    let bat_ic = image_from_png(ICON_BATTERY, 22);
    let bat_lbl = Label::new(Some(&read_battery_text()));
    bat_lbl.add_css_class("lock-status-label");
    status_pill.append(&net_ic);
    status_pill.append(&bat_ic);
    status_pill.append(&bat_lbl);
    top_row.append(&status_pill);

    scrim.append(&top_row);

    // Spacer
    let spacer = GtkBox::new(Orientation::Vertical, 0);
    spacer.set_vexpand(true);
    scrim.append(&spacer);

    // Bottom area: left button, center user + password, right power button
    let bottom_row = GtkBox::new(Orientation::Horizontal, 16);
    bottom_row.set_margin_bottom(34);
    bottom_row.set_margin_start(36);
    bottom_row.set_margin_end(36);
    bottom_row.set_valign(Align::End);

    let settings_btn = Button::new();
    settings_btn.add_css_class("lock-circle-btn");
    settings_btn.set_child(Some(&image_from_png(ICON_GEAR, 20)));
    settings_btn.set_valign(Align::End);
    settings_btn.set_tooltip_text(Some("SlickOS Lock"));
    bottom_row.append(&settings_btn);

    let center_box = GtkBox::new(Orientation::Vertical, 14);
    center_box.set_hexpand(true);
    center_box.set_halign(Align::Center);
    center_box.set_valign(Align::End);

    let username = std::env::var("USER").unwrap_or_else(|_| "slick".into());
    let user_row = GtkBox::new(Orientation::Horizontal, 10);
    user_row.set_halign(Align::Center);
    let avatar = image_from_png(ICON_LOGO, 34);
    avatar.add_css_class("lock-avatar");
    let user_lbl = Label::new(Some(&username));
    user_lbl.add_css_class("lock-username");
    user_row.append(&avatar);
    user_row.append(&user_lbl);
    center_box.append(&user_row);

    let pw_entry = PasswordEntry::new();
    pw_entry.add_css_class("lock-pw-entry");
    pw_entry.set_show_peek_icon(true);
    pw_entry.set_placeholder_text(Some("Enter password"));
    pw_entry.set_size_request(360, 50);
    pw_entry.set_halign(Align::Center);
    center_box.append(&pw_entry);

    let err_lbl = Label::new(None);
    err_lbl.add_css_class("lock-error");
    err_lbl.set_halign(Align::Center);
    err_lbl.set_visible(false);
    center_box.append(&err_lbl);

    bottom_row.append(&center_box);

    let power_btn = Button::new();
    power_btn.add_css_class("lock-circle-btn");
    power_btn.set_child(Some(&image_from_png(ICON_POWER, 20)));
    power_btn.set_valign(Align::End);

    let p_pop = Popover::new();
    p_pop.set_parent(&power_btn);
    let p_list = GtkBox::new(Orientation::Vertical, 4);
    p_list.add_css_class("lock-power-menu");
    for (lbl_txt, cmd) in [("Reboot", "doas reboot"), ("Power Off", "doas poweroff")] {
        let item = Button::with_label(lbl_txt);
        item.add_css_class("lock-power-item");
        let pop_c = p_pop.clone();
        item.connect_clicked(move |_| {
            pop_c.popdown();
            let _ = Command::new("/bin/sh").args(["-c", cmd]).spawn();
        });
        p_list.append(&item);
    }
    p_pop.set_child(Some(&p_list));
    let p_pop_btn = p_pop.clone();
    power_btn.connect_clicked(move |_| p_pop_btn.popup());

    bottom_row.append(&power_btn);
    scrim.append(&bottom_row);

    root_overlay.add_overlay(&scrim);
    win.set_child(Some(&root_overlay));

    let marker = lock_marker_path();
    let _ = fs::write(&marker, "1");

    let user_c = username.clone();
    let err_c = err_lbl.clone();
    let win_c = win.clone();
    let marker_c = marker.clone();
    pw_entry.connect_activate(move |entry| {
        let pw = entry.text().to_string();
        if verify_password(&user_c, &pw) {
            let _ = fs::remove_file(&marker_c);
            win_c.close();
        } else {
            entry.add_css_class("error");
            entry.set_text("");
            err_c.set_text("Incorrect password");
            err_c.set_visible(true);
        }
    });

    let err_chg = err_lbl.clone();
    pw_entry.connect_changed(move |entry| {
        entry.remove_css_class("error");
        err_chg.set_visible(false);
    });

    let d_lbl = date_lbl.clone();
    let t_lbl = time_lbl.clone();
    let b_lbl = bat_lbl.clone();
    let n_ic = net_ic.clone();
    glib::timeout_add_seconds_local(2, move || {
        let now = Local::now();
        d_lbl.set_text(&now.format("%A, %B %-d").to_string());
        t_lbl.set_text(&now.format("%H:%M").to_string());
        b_lbl.set_text(&read_battery_text());
        n_ic.set_opacity(if read_net_online() { 1.0 } else { 0.45 });
        glib::ControlFlow::Continue
    });

    let marker_close = marker.clone();
    win.connect_close_request(move |_| {
        let _ = fs::remove_file(&marker_close);
        glib::Propagation::Proceed
    });

    win.present();
    pw_entry.grab_focus();
}

fn main() {
    let app = Application::builder()
        .application_id("org.slickos.lock")
        .flags(ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(build_lock_ui);
    app.run();
}
