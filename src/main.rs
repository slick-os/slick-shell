use chrono::Local;
use gtk4::gdk::Texture;
use gtk4::gio::ApplicationFlags;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Application, ApplicationWindow, Box as GtkBox, Button, CenterBox, CssProvider, Entry,
    FlowBox, Image, Label, Orientation, ScrolledWindow, SelectionMode, Separator,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::time::Duration;

mod control_center;
mod desktop;
mod taskbar;

const APP_ID: &str = "org.slickos.shell";

const LOGO_PNG: &[u8] = include_bytes!("../assets/logo.png");
const ICON_TERMINAL: &[u8] = include_bytes!("../assets/terminal.png");
const ICON_EDITOR: &[u8] = include_bytes!("../assets/editor.png");
const ICON_MONITOR: &[u8] = include_bytes!("../assets/monitor.png");
const ICON_SYSTEM: &[u8] = include_bytes!("../assets/system.png");
const ICON_TRAY_NET: &[u8] = include_bytes!("../assets/tray_net.png");
const ICON_TRAY_NET_OFF: &[u8] = include_bytes!("../assets/tray_net_off.png");
const ICON_TRAY_VOL: &[u8] = include_bytes!("../assets/tray_vol.png");
const ICON_TRAY_SYS: &[u8] = include_bytes!("../assets/tray_sys.png");
const ICON_TRAY_NET_DARK: &[u8] = include_bytes!("../assets/tray_net_dark.png");
const ICON_TRAY_NET_OFF_DARK: &[u8] = include_bytes!("../assets/tray_net_off_dark.png");
const ICON_TRAY_VOL_DARK: &[u8] = include_bytes!("../assets/tray_vol_dark.png");
const ICON_TRAY_SYS_DARK: &[u8] = include_bytes!("../assets/tray_sys_dark.png");
const ICON_SEARCH: &[u8] = include_bytes!("../assets/search.png");
const ICON_SEARCH_DARK: &[u8] = include_bytes!("../assets/search_dark.png");
const ICON_POWER: &[u8] = include_bytes!("../assets/power.png");
const ICON_POWER_DARK: &[u8] = include_bytes!("../assets/power_dark.png");
const ICON_GEAR: &[u8] = include_bytes!("../assets/gear.png");
const ICON_GEAR_DARK: &[u8] = include_bytes!("../assets/gear_dark.png");
const ICON_TERM_SM: &[u8] = include_bytes!("../assets/term_sm.png");
const ICON_TERM_SM_DARK: &[u8] = include_bytes!("../assets/term_sm_dark.png");
const ICON_SETTINGS_APP: &[u8] = include_bytes!("../assets/settings_app.png");
const ICON_INSTALL_APP: &[u8] = include_bytes!("../assets/install_app.png");
const ICON_FILES_APP: &[u8] = include_bytes!("../assets/files_app.png");
const ICON_STORE_APP: &[u8] = include_bytes!("../assets/store_app.png");

struct DockApp {
    name: &'static str,
    desc: &'static str,
    category: &'static str,
    cmd: &'static str,
    icon: &'static [u8],
}

const DOCK_APPS: &[DockApp] = &[
    DockApp {
        name: "Files",
        desc: "Browse files and folders",
        category: "Accessories",
        cmd: "slick-files",
        icon: ICON_FILES_APP,
    },
    DockApp {
        name: "Slick Store",
        desc: "Browse and install apps from Flathub",
        category: "System",
        cmd: "slick-store",
        icon: ICON_STORE_APP,
    },
    DockApp {
        name: "Terminal",
        desc: "Foot Wayland terminal (Super+Enter)",
        category: "Accessories",
        cmd: "foot",
        icon: ICON_TERMINAL,
    },
    DockApp {
        name: "Editor",
        desc: "Nano text editor",
        category: "Accessories",
        cmd: "foot --app-id=slick-editor -e nano",
        icon: ICON_EDITOR,
    },
    DockApp {
        name: "Monitor",
        desc: "htop process viewer",
        category: "System",
        cmd: "foot --app-id=slick-monitor -e htop",
        icon: ICON_MONITOR,
    },
    DockApp {
        name: "System Info",
        desc: "SlickOS system info (fastfetch)",
        category: "System",
        cmd: "foot --app-id=slick-sysinfo -e sh -c 'fastfetch; exec sh'",
        icon: ICON_SYSTEM,
    },
    DockApp {
        name: "Settings",
        desc: "Appearance, Sound & System settings",
        category: "System",
        cmd: "slick-settings",
        icon: ICON_SETTINGS_APP,
    },
    DockApp {
        name: "Install",
        desc: "Install SlickOS to a disk",
        category: "System",
        cmd: "slick-install-gui",
        icon: ICON_INSTALL_APP,
    },
];

fn spawn_cmd(cmd: &str) {
    let _ = Command::new("/bin/sh").arg("-c").arg(cmd).spawn();
}

fn image_from_png(bytes: &'static [u8], size: i32) -> Image {
    let img = Image::new();
    img.set_pixel_size(size);
    if let Ok(tex) = Texture::from_bytes(&glib::Bytes::from_static(bytes)) {
        img.set_paintable(Some(&tex));
    }
    img
}

fn read_memory_usage() -> String {
    let Ok(content) = fs::read_to_string("/proc/meminfo") else {
        return "RAM --".to_string();
    };
    let mut total_kb: u64 = 0;
    let mut avail_kb: u64 = 0;
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kb = rest.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kb = rest.split_whitespace().next().and_then(|v| v.parse().ok()).unwrap_or(0);
        }
    }
    if total_kb == 0 {
        return "RAM --".to_string();
    }
    let used_mib = total_kb.saturating_sub(avail_kb) / 1024;
    format!("RAM {} MiB", used_mib)
}

fn read_network_status() -> String {
    let Ok(entries) = fs::read_dir("/sys/class/net") else {
        return "Offline".to_string();
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str == "lo" {
            continue;
        }
        let state_path = entry.path().join("operstate");
        if let Ok(state) = fs::read_to_string(state_path) {
            if state.trim() == "up" {
                return name_str.to_string();
            }
        }
    }
    "Offline".to_string()
}

fn read_theme() -> String {
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/home/slick".into()))
                .join(".config")
        });
    match fs::read_to_string(base.join("slickos/theme")).unwrap_or_default().trim() {
        "light" => "light".into(),
        _ => "dark".into(),
    }
}

fn apply_shell_theme(provider: &CssProvider, theme: &str) {
    if let Some(settings) = gtk4::Settings::default() {
        settings.set_gtk_application_prefer_dark_theme(theme == "dark");
    }
    provider.load_from_string(if theme == "dark" {
        include_str!("style.css")
    } else {
        include_str!("style_light.css")
    });
}

fn load_css() -> (CssProvider, String) {
    let provider = CssProvider::new();
    let theme = read_theme();
    apply_shell_theme(&provider, &theme);
    if let Some(display) = gtk4::gdk::Display::default() {
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
    (provider, theme)
}

fn set_img_png(img: &Image, bytes: &'static [u8]) {
    if let Ok(tex) = Texture::from_bytes(&glib::Bytes::from_static(bytes)) {
        img.set_paintable(Some(&tex));
    }
}

type ThemeIconEntry = (Image, &'static [u8], &'static [u8]);

fn apply_icon_theme(entries: &[ThemeIconEntry], theme: &str) {
    let is_dark = theme == "dark";
    for (img, light_bytes, dark_bytes) in entries {
        set_img_png(img, if is_dark { dark_bytes } else { light_bytes });
    }
}

struct LauncherState {
    window: ApplicationWindow,
    entry: Entry,
    grid: FlowBox,
    active_cat: Rc<RefCell<String>>,
}

struct DesktopApp {
    name: String,
    desc: String,
    category: &'static str,
    cmd: String,
    icon_path: Option<PathBuf>,
}

fn is_decodable_image(path: &std::path::Path) -> bool {
    if path.extension().and_then(|e| e.to_str()) == Some("svg") {
        return true;
    }
    gtk4::gdk::Texture::from_file(&gtk4::gio::File::for_path(path)).is_ok()
}

fn image_from_svg(path: &std::path::Path, px: i32) -> Option<Image> {
    let data = fs::read(path).ok()?;
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(&data, &opt).ok()?;
    let sz = (px * 2).max(64) as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(sz, sz)?;
    let tree_sz = tree.size();
    let sx = sz as f32 / tree_sz.width().max(1.0);
    let sy = sz as f32 / tree_sz.height().max(1.0);
    let scale = sx.min(sy);
    let tx = (sz as f32 - tree_sz.width() * scale) * 0.5;
    let ty = (sz as f32 - tree_sz.height() * scale) * 0.5;
    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(tx, ty);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    let bytes = glib::Bytes::from_owned(pixmap.take());
    let tex = gtk4::gdk::MemoryTexture::new(
        sz as i32,
        sz as i32,
        gtk4::gdk::MemoryFormat::R8g8b8a8Premultiplied,
        &bytes,
        (sz * 4) as usize,
    );
    let img = Image::from_paintable(Some(&tex));
    img.set_pixel_size(px);
    Some(img)
}

fn find_flatpak_icon(icon_name: &str) -> Option<PathBuf> {
    if icon_name.is_empty() {
        return None;
    }
    let p = PathBuf::from(icon_name);
    if p.is_file() && is_decodable_image(&p) {
        return Some(p);
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/slick".into());
    let bases = [
        PathBuf::from(&home).join(".local/share/flatpak/exports/share/icons/hicolor"),
        PathBuf::from("/var/lib/flatpak/exports/share/icons/hicolor"),
    ];
    for base in bases {
        for sz in ["128x128", "256x256", "512x512", "64x64", "48x48", "scalable"] {
            for ext in ["png", "svg"] {
                let candidate = base.join(sz).join("apps").join(format!("{icon_name}.{ext}"));
                if candidate.is_file() && is_decodable_image(&candidate) {
                    return Some(candidate);
                }
            }
        }
    }
    for ext in ["png", "svg"] {
        let candidate = PathBuf::from("/usr/share/pixmaps").join(format!("{icon_name}.{ext}"));
        if candidate.is_file() && is_decodable_image(&candidate) {
            return Some(candidate);
        }
    }
    None
}

fn clean_exec(raw: &str) -> String {
    raw.split_whitespace()
        .filter(|tok| !tok.starts_with('%'))
        .collect::<Vec<_>>()
        .join(" ")
}

fn scan_flatpak_apps() -> Vec<DesktopApp> {
    let mut apps = Vec::new();
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/slick".into());
    let dirs = [
        PathBuf::from("/var/lib/flatpak/exports/share/applications"),
        PathBuf::from(&home).join(".local/share/flatpak/exports/share/applications"),
    ];

    for dir in dirs {
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                continue;
            }
            let Ok(raw) = fs::read_to_string(&path) else {
                continue;
            };
            let mut in_main = false;
            let mut name = String::new();
            let mut exec = String::new();
            let mut comment = String::new();
            let mut icon = String::new();
            let mut cats = String::new();
            let mut no_display = false;

            for line in raw.lines().map(str::trim) {
                if line.starts_with('[') {
                    in_main = line == "[Desktop Entry]";
                    continue;
                }
                if !in_main {
                    continue;
                }
                if let Some(v) = line.strip_prefix("Name=") {
                    if name.is_empty() {
                        name = v.to_string();
                    }
                } else if let Some(v) = line.strip_prefix("Exec=") {
                    if exec.is_empty() {
                        exec = clean_exec(v);
                    }
                } else if let Some(v) = line.strip_prefix("Comment=") {
                    if comment.is_empty() {
                        comment = v.to_string();
                    }
                } else if let Some(v) = line.strip_prefix("Icon=") {
                    if icon.is_empty() {
                        icon = v.to_string();
                    }
                } else if let Some(v) = line.strip_prefix("Categories=") {
                    cats = v.to_string();
                } else if line == "NoDisplay=true" || line == "Hidden=true" {
                    no_display = true;
                }
            }

            if no_display || name.is_empty() || exec.is_empty() {
                continue;
            }
            let has_cat = |targets: &[&str]| {
                cats.split(';')
                    .any(|c| targets.iter().any(|t| c.eq_ignore_ascii_case(t)))
            };
            let category = if has_cat(&["Game", "Simulation", "ActionGame", "AdventureGame", "ArcadeGame", "BoardGame", "CardGame", "LogicGame", "RolePlaying", "SportsGame", "StrategyGame"]) {
                "Games"
            } else if has_cat(&["AudioVideo", "Audio", "Video", "Music", "Player", "Recorder", "AudioVideoEditing"]) {
                "Audio & Video"
            } else if has_cat(&["Graphics", "Photography", "2DGraphics", "3DGraphics", "VectorGraphics", "RasterGraphics"]) {
                "Graphics"
            } else if has_cat(&["Network", "WebBrowser", "Email", "Chat", "InstantMessaging", "FileTransfer", "IRCClient", "News", "P2P"]) {
                "Internet"
            } else if has_cat(&["Office", "WordProcessor", "Spreadsheet", "Presentation", "Viewer", "Publishing", "Calendar", "ContactManagement"]) {
                "Office"
            } else if has_cat(&["Development", "IDE", "GUIDesigner", "Debugger", "RevisionControl", "WebDevelopment"]) {
                "Development"
            } else if has_cat(&["System", "Settings", "Monitor", "PackageManager", "HardwareSettings", "DesktopSettings"]) {
                "System"
            } else {
                "Accessories"
            };
            apps.push(DesktopApp {
                name,
                desc: comment,
                category,
                cmd: exec,
                icon_path: find_flatpak_icon(&icon),
            });
        }
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps
}

fn add_launcher_tile(
    grid: &FlowBox,
    name: &str,
    icon_widget: gtk4::Widget,
    cmd: String,
    win: &ApplicationWindow,
) {
    let tile = GtkBox::new(Orientation::Vertical, 6);
    tile.set_halign(Align::Center);
    tile.set_valign(Align::Start);

    let icon_wrap = GtkBox::new(Orientation::Vertical, 0);
    icon_wrap.add_css_class("launcher-icon-wrap");
    icon_wrap.set_halign(Align::Center);
    icon_wrap.append(&icon_widget);

    let name_lbl = Label::new(Some(name));
    name_lbl.add_css_class("launcher-grid-label");
    name_lbl.set_justify(gtk4::Justification::Center);
    name_lbl.set_wrap(true);
    name_lbl.set_max_width_chars(11);
    name_lbl.set_halign(Align::Center);

    tile.append(&icon_wrap);
    tile.append(&name_lbl);

    let btn = Button::new();
    btn.add_css_class("launcher-grid-btn");
    btn.set_child(Some(&tile));
    let win_weak = win.downgrade();
    btn.connect_clicked(move |_| {
        spawn_cmd(&cmd);
        if let Some(w) = win_weak.upgrade() {
            w.set_visible(false);
        }
    });
    grid.insert(&btn, -1);
}

fn populate_launcher_grid(
    grid: &FlowBox,
    query: &str,
    category: &str,
    win: &ApplicationWindow,
) {
    while let Some(child) = grid.first_child() {
        grid.remove(&child);
    }
    let q = query.trim().to_lowercase();
    for item in DOCK_APPS {
        if category != "All Apps" && item.category != category {
            continue;
        }
        if !q.is_empty()
            && !item.name.to_lowercase().contains(&q)
            && !item.desc.to_lowercase().contains(&q)
        {
            continue;
        }
        add_launcher_tile(
            grid,
            item.name,
            image_from_png(item.icon, 52).upcast(),
            item.cmd.to_string(),
            win,
        );
    }

    for item in scan_flatpak_apps() {
        if category != "All Apps" && item.category != category {
            continue;
        }
        if !q.is_empty()
            && !item.name.to_lowercase().contains(&q)
            && !item.desc.to_lowercase().contains(&q)
        {
            continue;
        }
        let widget: gtk4::Widget = if let Some(p) = &item.icon_path {
            if p.extension().and_then(|e| e.to_str()) == Some("svg") {
                if let Some(im) = image_from_svg(p, 52) {
                    im.upcast()
                } else {
                    let ch = item.name.chars().next().unwrap_or('A').to_uppercase().to_string();
                    let badge = Label::new(Some(&ch));
                    badge.add_css_class("launcher-letter-badge");
                    badge.set_size_request(52, 52);
                    badge.set_halign(Align::Center);
                    badge.set_valign(Align::Center);
                    badge.upcast()
                }
            } else {
                let im = Image::from_file(p);
                im.set_pixel_size(52);
                im.upcast()
            }
        } else {
            let ch = item
                .name
                .chars()
                .next()
                .unwrap_or('A')
                .to_uppercase()
                .to_string();
            let badge = Label::new(Some(&ch));
            badge.add_css_class("launcher-letter-badge");
            badge.set_size_request(52, 52);
            badge.set_halign(Align::Center);
            badge.set_valign(Align::Center);
            badge.upcast()
        };
        add_launcher_tile(grid, &item.name, widget, item.cmd, win);
    }
}

pub fn monitor_size() -> (i32, i32) {
    if let Some(display) = gtk4::gdk::Display::default() {
        let monitors = display.monitors();
        if let Some(obj) = monitors.item(0) {
            if let Ok(mon) = obj.downcast::<gtk4::gdk::Monitor>() {
                let geom = mon.geometry();
                if geom.width() > 0 && geom.height() > 0 {
                    return (geom.width(), geom.height());
                }
            }
        }
    }
    (1280, 720)
}

fn build_launcher(
    app: &Application,
    theme_icons: &Rc<RefCell<Vec<ThemeIconEntry>>>,
) -> LauncherState {
    let win = ApplicationWindow::builder()
        .application(app)
        .decorated(false)
        .visible(false)
        .build();
    win.add_css_class("slick-launcher");

    win.init_layer_shell();
    win.set_layer(Layer::Top);
    win.set_keyboard_mode(KeyboardMode::OnDemand);
    win.set_anchor(Edge::Bottom, true);
    win.set_anchor(Edge::Left, true);
    win.set_margin(Edge::Bottom, 0);
    win.set_margin(Edge::Left, 0);

    let (mon_w, mon_h) = monitor_size();
    let card = GtkBox::new(Orientation::Vertical, 10);
    card.add_css_class("launcher-card");
    card.set_size_request((mon_w * 42 / 100).clamp(480, 660), -1);

    // Search bar
    let search_box = GtkBox::new(Orientation::Horizontal, 8);
    search_box.add_css_class("launcher-search-box");
    let search_ic = image_from_png(ICON_SEARCH_DARK, 16);
    theme_icons
        .borrow_mut()
        .push((search_ic.clone(), ICON_SEARCH_DARK, ICON_SEARCH));
    let entry = Entry::builder()
        .placeholder_text("Search apps or commands...")
        .hexpand(true)
        .build();
    entry.add_css_class("launcher-entry");
    search_box.append(&search_ic);
    search_box.append(&entry);

    // 2-column body: vertical categories rail (left) + app grid (right)
    let active_cat = Rc::new(RefCell::new("All Apps".to_string()));
    let cat_rail = GtkBox::new(Orientation::Vertical, 3);
    cat_rail.add_css_class("launcher-cat-rail");
    cat_rail.set_valign(Align::Start);
    let categories = [
        "All Apps",
        "Accessories",
        "Internet",
        "Graphics",
        "Audio & Video",
        "Office",
        "Development",
        "Games",
        "System",
    ];
    let mut cat_btns: Vec<(String, Button)> = Vec::new();
    for &cat in &categories {
        let b = Button::with_label(cat);
        b.add_css_class("launcher-cat-btn");
        if let Some(l) = b.child().and_then(|w| w.downcast::<Label>().ok()) {
            l.set_xalign(0.0);
        }
        if cat == "All Apps" {
            b.add_css_class("active");
        }
        cat_rail.append(&b);
        cat_btns.push((cat.to_string(), b));
    }

    let vsep = Separator::new(Orientation::Vertical);
    vsep.add_css_class("launcher-vsep");

    let grid = FlowBox::new();
    grid.set_max_children_per_line(3);
    grid.set_min_children_per_line(3);
    grid.set_row_spacing(10);
    grid.set_column_spacing(10);
    grid.set_homogeneous(true);
    grid.set_selection_mode(SelectionMode::None);
    grid.set_valign(Align::Start);

    populate_launcher_grid(&grid, "", "All Apps", &win);

    let scroll = ScrolledWindow::builder()
        .min_content_height((mon_h * 44 / 100).clamp(240, 480))
        .max_content_height((mon_h * 54 / 100).clamp(280, 560))
        .hexpand(true)
        .child(&grid)
        .build();
    scroll.set_policy(gtk4::PolicyType::Never, gtk4::PolicyType::Automatic);

    let body_row = GtkBox::new(Orientation::Horizontal, 12);
    body_row.append(&cat_rail);
    body_row.append(&vsep);
    body_row.append(&scroll);

    // Category click wiring
    let cat_btns_rc = Rc::new(cat_btns);
    for (cat_name, btn) in cat_btns_rc.iter() {
        let cname = cat_name.clone();
        let active_c = Rc::clone(&active_cat);
        let all_btns = Rc::clone(&cat_btns_rc);
        let grid_c = grid.clone();
        let entry_c = entry.clone();
        let win_w = win.downgrade();
        btn.connect_clicked(move |_| {
            *active_c.borrow_mut() = cname.clone();
            for (n, b) in all_btns.iter() {
                if n == &cname {
                    b.add_css_class("active");
                } else {
                    b.remove_css_class("active");
                }
            }
            if let Some(w) = win_w.upgrade() {
                populate_launcher_grid(&grid_c, &entry_c.text(), &cname, &w);
            }
        });
    }

    // Search wiring
    {
        let grid_c = grid.clone();
        let active_c = Rc::clone(&active_cat);
        let win_w = win.downgrade();
        entry.connect_changed(move |e| {
            if let Some(w) = win_w.upgrade() {
                populate_launcher_grid(&grid_c, &e.text(), &active_c.borrow(), &w);
            }
        });
    }

    let win_for_act = win.downgrade();
    entry.connect_activate(move |e| {
        let text = e.text().trim().to_string();
        if !text.is_empty() {
            let matched = DOCK_APPS
                .iter()
                .find(|a| a.name.to_lowercase().contains(&text.to_lowercase()));
            if let Some(app_item) = matched {
                spawn_cmd(app_item.cmd);
            } else {
                spawn_cmd(&text);
            }
            e.set_text("");
        }
        if let Some(w) = win_for_act.upgrade() {
            w.set_visible(false);
        }
    });

    // Footer bar inside launcher (avatar + username + quick actions)
    let foot_sep = Separator::new(Orientation::Horizontal);
    foot_sep.add_css_class("launcher-sep");

    let footer = CenterBox::new();
    footer.add_css_class("launcher-footer");

    let user_str = std::env::var("USER").unwrap_or_else(|_| "slick".into());
    let initial = user_str
        .chars()
        .next()
        .unwrap_or('S')
        .to_uppercase()
        .to_string();

    let user_box = GtkBox::new(Orientation::Horizontal, 8);
    let avatar = Label::new(Some(&initial));
    avatar.add_css_class("launcher-avatar");
    avatar.set_halign(Align::Center);
    avatar.set_valign(Align::Center);
    let user_lbl = Label::new(Some(&user_str));
    user_lbl.add_css_class("launcher-username");
    user_box.append(&avatar);
    user_box.append(&user_lbl);
    footer.set_start_widget(Some(&user_box));

    let quick_box = GtkBox::new(Orientation::Horizontal, 6);
    for (light_b, dark_b, cmd, tip) in [
        (ICON_GEAR_DARK, ICON_GEAR, "slick-settings", "Settings"),
        (ICON_TERM_SM_DARK, ICON_TERM_SM, "foot", "Terminal"),
        (ICON_POWER_DARK, ICON_POWER, "doas /sbin/poweroff", "Power Off"),
    ] {
        let b = Button::new();
        let img = image_from_png(light_b, 14);
        img.set_halign(Align::Center);
        img.set_valign(Align::Center);
        theme_icons.borrow_mut().push((img.clone(), light_b, dark_b));
        b.set_child(Some(&img));
        b.set_tooltip_text(Some(tip));
        b.add_css_class("launcher-foot-btn");
        let cmd_s = cmd.to_string();
        let win_w = win.downgrade();
        b.connect_clicked(move |_| {
            spawn_cmd(&cmd_s);
            if let Some(w) = win_w.upgrade() {
                w.set_visible(false);
            }
        });
        quick_box.append(&b);
    }
    footer.set_end_widget(Some(&quick_box));

    let was_active = Rc::new(Cell::new(false));
    let was_active_c = Rc::clone(&was_active);
    win.connect_is_active_notify(move |w| {
        if w.is_active() {
            was_active_c.set(true);
        } else if was_active_c.get() {
            was_active_c.set(false);
            w.set_visible(false);
        }
    });

    let key_ctrl = gtk4::EventControllerKey::new();
    let win_weak_key = win.downgrade();
    let was_active_key = Rc::clone(&was_active);
    key_ctrl.connect_key_pressed(move |_, key, _, _| {
        if key == gtk4::gdk::Key::Escape {
            was_active_key.set(false);
            if let Some(w) = win_weak_key.upgrade() {
                w.set_visible(false);
            }
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    win.add_controller(key_ctrl);

    card.append(&search_box);
    card.append(&body_row);
    card.append(&foot_sep);
    card.append(&footer);
    win.set_child(Some(&card));

    LauncherState {
        window: win,
        entry,
        grid,
        active_cat,
    }
}

fn toggle_launcher(state: &LauncherState) {
    let next = !state.window.is_visible();
    if next {
        state.entry.set_text("");
        populate_launcher_grid(
            &state.grid,
            "",
            &state.active_cat.borrow(),
            &state.window,
        );
        state.window.set_visible(true);
        state.window.present();
        state.entry.grab_focus();
    } else {
        state.window.set_visible(false);
    }
}

fn matches_dock_app(app_id: &str, _title: &str, item: &DockApp) -> bool {
    let low = app_id.to_lowercase();
    match item.name {
        "Terminal" => low == "foot",
        "Editor" => low == "slick-editor",
        "Monitor" => low == "slick-monitor",
        "System Info" => low == "slick-sysinfo",
        "Files" => low == "slick-files" || low.contains("slickos.files"),
        "Slick Store" => low == "slick-store" || low.contains("slickos.store"),
        "Settings" => low == "slick-settings" || low.contains("slickos.settings"),
        "Install" => low == "slick-install-gui" || low.contains("slickos.installer"),
        _ => false,
    }
}

fn dock_app_icon_widget(app_id: &str, title: &str, px: i32) -> gtk4::Widget {
    for item in DOCK_APPS {
        if matches_dock_app(app_id, title, item) {
            return image_from_png(item.icon, px).upcast();
        }
    }
    if let Some(p) = find_flatpak_icon(app_id) {
        if p.extension().and_then(|e| e.to_str()) == Some("svg") {
            if let Some(im) = image_from_svg(&p, px) {
                return im.upcast();
            }
        } else {
            let im = Image::from_file(&p);
            im.set_pixel_size(px);
            return im.upcast();
        }
    }
    let ch = title
        .chars()
        .next()
        .or_else(|| app_id.chars().next())
        .unwrap_or('A')
        .to_uppercase()
        .to_string();
    let lbl = Label::new(Some(&ch));
    lbl.add_css_class("launcher-letter-badge");
    lbl.set_size_request(px, px);
    lbl.set_halign(Align::Center);
    lbl.set_valign(Align::Center);
    lbl.upcast()
}

fn build_bottom_bar(
    app: &Application,
    launcher: Rc<RefCell<LauncherState>>,
    theme_icons: &Rc<RefCell<Vec<ThemeIconEntry>>>,
) {
    let win = ApplicationWindow::builder()
        .application(app)
        .decorated(false)
        .build();
    win.add_css_class("slick-bar");

    win.init_layer_shell();
    win.set_layer(Layer::Top);
    win.auto_exclusive_zone_enable();
    win.set_anchor(Edge::Bottom, true);
    win.set_anchor(Edge::Left, true);
    win.set_anchor(Edge::Right, true);
    win.set_margin(Edge::Bottom, 10);
    win.set_margin(Edge::Left, 16);
    win.set_margin(Edge::Right, 16);

    let root = CenterBox::new();
    root.add_css_class("bar-container");

    // Left: Brand logo + Separator + App Icons
    let left_box = GtkBox::new(Orientation::Horizontal, 4);

    let brand_btn = Button::new();
    brand_btn.set_child(Some(&image_from_png(LOGO_PNG, 32)));
    brand_btn.add_css_class("icon-btn");
    brand_btn.set_tooltip_text(Some("SlickOS Launcher"));
    let launcher_for_brand = Rc::clone(&launcher);
    brand_btn.connect_clicked(move |_| {
        toggle_launcher(&launcher_for_brand.borrow());
    });
    left_box.append(&brand_btn);

    let sep = Separator::new(Orientation::Vertical);
    sep.add_css_class("bar-separator");
    left_box.append(&sep);

    // Fedora/GNOME-style unified icon-only dock with running dots + dynamic open-app icons
    let (win_rx, win_tx) = taskbar::start_taskbar_watcher();
    let current_windows: Rc<RefCell<Vec<taskbar::WindowEntry>>> = Rc::new(RefCell::new(Vec::new()));
    let pinned_dots: Rc<RefCell<Vec<(&'static DockApp, GtkBox)>>> = Rc::new(RefCell::new(Vec::new()));

    for item in DOCK_APPS {
        let slot = GtkBox::new(Orientation::Vertical, 2);
        slot.set_valign(Align::Center);

        let btn = Button::new();
        btn.set_child(Some(&image_from_png(item.icon, 34)));
        btn.add_css_class("icon-btn");
        btn.set_tooltip_text(Some(item.name));

        let dot = GtkBox::new(Orientation::Horizontal, 0);
        dot.set_halign(Align::Center);
        dot.add_css_class("dock-dot");

        let cw = Rc::clone(&current_windows);
        let tx_c = win_tx.clone();
        let pop = gtk4::Popover::new();
        pop.set_parent(&btn);
        pop.set_has_arrow(false);
        pop.set_offset(0, -8);
        pop.add_css_class("cc-popover");

        let pop_c = pop.clone();
        btn.connect_clicked(move |_| {
            let matches: Vec<taskbar::WindowEntry> = cw
                .borrow()
                .iter()
                .filter(|w| matches_dock_app(&w.app_id, &w.title, item))
                .cloned()
                .collect();
            if matches.is_empty() {
                spawn_cmd(item.cmd);
            } else if matches.len() == 1 {
                let _ = tx_c.send(taskbar::TaskbarAction::Toggle(matches[0].id));
            } else {
                let list = GtkBox::new(Orientation::Vertical, 4);
                list.add_css_class("dock-win-list");
                for w in matches {
                    let wb = Button::with_label(&w.title);
                    wb.add_css_class("dock-win-item");
                    if w.activated {
                        wb.add_css_class("active");
                    }
                    if let Some(l) = wb.child().and_then(|c| c.downcast::<Label>().ok()) {
                        l.set_xalign(0.0);
                        l.set_ellipsize(gtk4::pango::EllipsizeMode::End);
                        l.set_max_width_chars(24);
                    }
                    let tx_w = tx_c.clone();
                    let wid = w.id;
                    let p_w = pop_c.clone();
                    wb.connect_clicked(move |_| {
                        let _ = tx_w.send(taskbar::TaskbarAction::Toggle(wid));
                        p_w.popdown();
                    });
                    list.append(&wb);
                }
                let new_b = Button::with_label("+ New Window");
                new_b.add_css_class("dock-win-item");
                let cmd_s = item.cmd;
                let p_n = pop_c.clone();
                new_b.connect_clicked(move |_| {
                    spawn_cmd(cmd_s);
                    p_n.popdown();
                });
                list.append(&new_b);
                pop_c.set_child(Some(&list));
                pop_c.popup();
            }
        });

        slot.append(&btn);
        slot.append(&dot);
        pinned_dots.borrow_mut().push((item, dot));
        left_box.append(&slot);
    }

    let running_sep = Separator::new(Orientation::Vertical);
    running_sep.add_css_class("bar-separator");
    running_sep.set_visible(false);
    left_box.append(&running_sep);

    let unpinned_box = GtkBox::new(Orientation::Horizontal, 4);
    left_box.append(&unpinned_box);
    root.set_start_widget(Some(&left_box));

    {
        let cw = Rc::clone(&current_windows);
        let pd = Rc::clone(&pinned_dots);
        let ub = unpinned_box.clone();
        let rs = running_sep.clone();
        let tx_u = win_tx.clone();
        glib::timeout_add_local(Duration::from_millis(80), move || {
            let mut latest = None;
            while let Ok(snap) = win_rx.try_recv() {
                latest = Some(snap);
            }
            if let Some(snap) = latest {
                if *cw.borrow() != snap {
                    *cw.borrow_mut() = snap.clone();

                    for (item, dot) in pd.borrow().iter() {
                        dot.remove_css_class("running");
                        dot.remove_css_class("active");
                        let matches: Vec<_> = snap
                            .iter()
                            .filter(|w| matches_dock_app(&w.app_id, &w.title, item))
                            .collect();
                        if !matches.is_empty() {
                            dot.add_css_class("running");
                            if matches.iter().any(|w| w.activated) {
                                dot.add_css_class("active");
                            }
                        }
                    }

                    while let Some(ch) = ub.first_child() {
                        ub.remove(&ch);
                    }
                    let unpinned: Vec<_> = snap
                        .iter()
                        .filter(|w| !DOCK_APPS.iter().any(|item| matches_dock_app(&w.app_id, &w.title, item)))
                        .collect();
                    rs.set_visible(!unpinned.is_empty());

                    for w in unpinned {
                        let slot = GtkBox::new(Orientation::Vertical, 2);
                        slot.set_valign(Align::Center);

                        let btn = Button::new();
                        btn.set_child(Some(&dock_app_icon_widget(&w.app_id, &w.title, 34)));
                        btn.add_css_class("icon-btn");
                        btn.set_tooltip_text(Some(&w.title));

                        let dot = GtkBox::new(Orientation::Horizontal, 0);
                        dot.set_halign(Align::Center);
                        dot.add_css_class("dock-dot");
                        dot.add_css_class("running");
                        if w.activated {
                            dot.add_css_class("active");
                        }

                        let tx_c = tx_u.clone();
                        let wid = w.id;
                        btn.connect_clicked(move |_| {
                            let _ = tx_c.send(taskbar::TaskbarAction::Toggle(wid));
                        });

                        slot.append(&btn);
                        slot.append(&dot);
                        ub.append(&slot);
                    }
                }
            }
            glib::ControlFlow::Continue
        });
    }

    // Right: unified status pill (icons + clock; click for details & power)
    let tray_btn = Button::new();
    tray_btn.add_css_class("tray-pill-btn");
    let tray_inner = GtkBox::new(Orientation::Horizontal, 8);
    let online = control_center::is_network_online();
    let tray_net = image_from_png(
        if online { ICON_TRAY_NET_DARK } else { ICON_TRAY_NET_OFF_DARK },
        16,
    );
    let tray_vol = image_from_png(ICON_TRAY_VOL_DARK, 16);
    let tray_sys = image_from_png(ICON_TRAY_SYS_DARK, 16);
    theme_icons.borrow_mut().extend([
        (tray_vol.clone(), ICON_TRAY_VOL_DARK, ICON_TRAY_VOL),
        (tray_sys.clone(), ICON_TRAY_SYS_DARK, ICON_TRAY_SYS),
    ]);
    tray_inner.append(&tray_net);
    tray_inner.append(&tray_vol);
    tray_inner.append(&tray_sys);

    let clock_label = Label::new(Some(&Local::now().format("%a %d %H:%M").to_string()));
    clock_label.add_css_class("tray-clock");
    tray_inner.append(&clock_label);
    tray_btn.set_child(Some(&tray_inner));

    let _cc_popover =
        control_center::build_control_center(&win, &tray_btn, &theme_icons, read_memory_usage);

    root.set_end_widget(Some(&tray_btn));

    let clock_clone = clock_label.clone();
    let tray_net_clone = tray_net.clone();
    glib::timeout_add_seconds_local(2, move || {
        clock_clone.set_text(&Local::now().format("%a %d %H:%M").to_string());
        let is_light = read_theme() == "light";
        let on = control_center::is_network_online();
        let bytes = match (on, is_light) {
            (true, true) => ICON_TRAY_NET_DARK,
            (true, false) => ICON_TRAY_NET,
            (false, true) => ICON_TRAY_NET_OFF_DARK,
            (false, false) => ICON_TRAY_NET_OFF,
        };
        if let Ok(tex) = Texture::from_bytes(&glib::Bytes::from_static(bytes)) {
            tray_net_clone.set_paintable(Some(&tex));
        }
        glib::ControlFlow::Continue
    });

    win.set_child(Some(&root));
    win.present();
}

fn main() {
    let app = Application::builder()
        .application_id(APP_ID)
        .flags(ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(|app| {
        let (provider, initial_theme) = load_css();
        let current_theme = Rc::new(RefCell::new(initial_theme.clone()));
        let theme_icons: Rc<RefCell<Vec<ThemeIconEntry>>> = Rc::new(RefCell::new(Vec::new()));
        let launcher = Rc::new(RefCell::new(build_launcher(app, &theme_icons)));
        desktop::build_desktop(app);
        build_bottom_bar(app, Rc::clone(&launcher), &theme_icons);
        apply_icon_theme(&theme_icons.borrow(), &initial_theme);

        let launcher_for_toggle = Rc::clone(&launcher);
        let runtime_dir = std::env::var("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("/run/user/1000"));
        let toggle_path = runtime_dir.join("slick-launcher.toggle");
        let lock_path = runtime_dir.join("slick-lock.active");
        glib::timeout_add_local(Duration::from_millis(80), move || {
            if lock_path.exists() {
                if toggle_path.exists() {
                    let _ = fs::remove_file(&toggle_path);
                }
                launcher_for_toggle.borrow().window.set_visible(false);
            } else if toggle_path.exists() {
                let _ = fs::remove_file(&toggle_path);
                toggle_launcher(&launcher_for_toggle.borrow());
            }
            glib::ControlFlow::Continue
        });

        let icons_for_theme = Rc::clone(&theme_icons);
        glib::timeout_add_local(Duration::from_millis(500), move || {
            let next = read_theme();
            if *current_theme.borrow() != next {
                apply_shell_theme(&provider, &next);
                apply_icon_theme(&icons_for_theme.borrow(), &next);
                *current_theme.borrow_mut() = next;
            }
            glib::ControlFlow::Continue
        });
    });
    app.run();
}
