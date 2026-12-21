use gtk4::gdk::Texture;
use gtk4::glib;
use gtk4::prelude::*;
use gtk4::{
    Align, Application, ApplicationWindow, Box as GtkBox, Button, Entry, Fixed, GestureClick,
    GestureDrag, Image, Label, Orientation, Popover, Separator, Window,
};
use gtk4_layer_shell::{Edge, KeyboardMode, Layer, LayerShell};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::time::SystemTime;

const ICON_FOLDER: &[u8] = include_bytes!("../assets/folder_tile.png");
const ICON_DOC: &[u8] = include_bytes!("../assets/file_doc.png");
const ICON_IMG: &[u8] = include_bytes!("../assets/file_img.png");

const TILE_W: f64 = 92.0;
const TILE_H: f64 = 96.0;
const GRID_STEP_X: f64 = 108.0;
const GRID_STEP_Y: f64 = 110.0;
const MARGIN_START: f64 = 20.0;

#[derive(Clone)]
struct DesktopItem {
    key: String,
    name: String,
    path: PathBuf,
    is_dir: bool,
    exec_cmd: Option<String>,
    icon_name: Option<String>,
}

#[derive(Clone)]
struct PlacedTile {
    item: DesktopItem,
    tile: GtkBox,
    pos: Rc<Cell<(f64, f64)>>,
}

fn desktop_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/slick".to_string());
    let dir = PathBuf::from(home).join("Desktop");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn layout_file() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/home/slick".to_string());
    let dir = PathBuf::from(home).join(".config/slickos");
    let _ = fs::create_dir_all(&dir);
    dir.join("desktop-layout.conf")
}

fn load_layout() -> HashMap<String, (f64, f64)> {
    let mut map = HashMap::new();
    let Ok(text) = fs::read_to_string(layout_file()) else {
        return map;
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some((key, coords)) = line.rsplit_once('=') {
            if let Some((xs, ys)) = coords.split_once(',') {
                if let (Ok(x), Ok(y)) = (xs.trim().parse::<f64>(), ys.trim().parse::<f64>()) {
                    map.insert(key.to_string(), (x, y));
                }
            }
        }
    }
    map
}

fn save_layout(map: &HashMap<String, (f64, f64)>) {
    let mut lines: Vec<String> = map
        .iter()
        .map(|(k, (x, y))| format!("{k}={:.0},{:.0}", x, y))
        .collect();
    lines.sort();
    let _ = fs::write(layout_file(), lines.join("\n"));
}

fn find_free_slot(occupied: &[(f64, f64)], max_h: f64) -> (f64, f64) {
    let rows = ((max_h - MARGIN_START * 2.0) / GRID_STEP_Y).floor().max(1.0) as usize;
    for col in 0..32 {
        for row in 0..rows {
            let x = MARGIN_START + (col as f64) * GRID_STEP_X;
            let y = MARGIN_START + (row as f64) * GRID_STEP_Y;
            let overlaps = occupied
                .iter()
                .any(|(ox, oy)| (ox - x).abs() < TILE_W * 0.75 && (oy - y).abs() < TILE_H * 0.75);
            if !overlaps {
                return (x, y);
            }
        }
    }
    (MARGIN_START, MARGIN_START)
}

fn snap_to_grid(x: f64, y: f64, max_w: f64, max_h: f64) -> (f64, f64) {
    let max_col = ((max_w - TILE_W - MARGIN_START) / GRID_STEP_X).floor().max(0.0);
    let max_row = ((max_h - TILE_H - MARGIN_START) / GRID_STEP_Y).floor().max(0.0);
    let col = ((x - MARGIN_START) / GRID_STEP_X).round().clamp(0.0, max_col);
    let row = ((y - MARGIN_START) / GRID_STEP_Y).round().clamp(0.0, max_row);
    (
        MARGIN_START + col * GRID_STEP_X,
        MARGIN_START + row * GRID_STEP_Y,
    )
}

fn image_from_bytes(bytes: &'static [u8], size: i32) -> Image {
    let img = Image::new();
    img.set_pixel_size(size);
    if let Ok(tex) = Texture::from_bytes(&glib::Bytes::from_static(bytes)) {
        img.set_paintable(Some(&tex));
    }
    img
}

fn is_image_ext(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| {
            matches!(
                e.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "svg" | "gif" | "bmp"
            )
        })
        .unwrap_or(false)
}

fn parse_desktop_file(path: &Path) -> (Option<String>, Option<String>, Option<String>) {
    let Ok(content) = fs::read_to_string(path) else {
        return (None, None, None);
    };
    let mut in_entry = false;
    let mut name = None;
    let mut exec = None;
    let mut icon = None;
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "Name" if name.is_none() => name = Some(v.trim().to_string()),
                "Exec" if exec.is_none() => exec = Some(v.trim().to_string()),
                "Icon" if icon.is_none() => icon = Some(v.trim().to_string()),
                _ => {}
            }
        }
    }
    (name, exec, icon)
}

fn scan_desktop_items() -> Vec<DesktopItem> {
    let dir = desktop_dir();
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let file_name = entry.file_name().to_string_lossy().to_string();
        if file_name.starts_with('.') {
            continue;
        }
        let is_dir = path.is_dir();
        if !is_dir && path.extension().and_then(|e| e.to_str()) == Some("desktop") {
            let (dname, dexec, dicon) = parse_desktop_file(&path);
            items.push(DesktopItem {
                key: file_name.clone(),
                name: dname.unwrap_or_else(|| {
                    file_name
                        .strip_suffix(".desktop")
                        .unwrap_or(&file_name)
                        .to_string()
                }),
                path,
                is_dir: false,
                exec_cmd: dexec,
                icon_name: dicon,
            });
        } else {
            items.push(DesktopItem {
                key: file_name.clone(),
                name: file_name,
                path,
                is_dir,
                exec_cmd: None,
                icon_name: None,
            });
        }
    }
    items.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    items
}

fn desktop_signature() -> Vec<(String, bool, Option<SystemTime>)> {
    let dir = desktop_dir();
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut sig = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') {
            continue;
        }
        let meta = entry.metadata().ok();
        let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
        let modified = meta.and_then(|m| m.modified().ok());
        sig.push((name, is_dir, modified));
    }
    sig.sort_by(|a, b| a.0.cmp(&b.0));
    sig
}

fn clean_exec_cmd(raw: &str) -> String {
    raw.split_whitespace()
        .filter(|tok| {
            !matches!(
                *tok,
                "%u" | "%U" | "%f" | "%F" | "%i" | "%c" | "%k" | "%d" | "%D" | "%n" | "%N"
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn open_desktop_item(item: &DesktopItem) {
    if let Some(ref exec) = item.exec_cmd {
        let cleaned = clean_exec_cmd(exec);
        if !cleaned.is_empty() {
            let _ = Command::new("/bin/sh").args(["-c", &cleaned]).spawn();
        }
    } else if item.is_dir {
        let _ = Command::new("slick-files").arg(&item.path).spawn();
    } else {
        let _ = Command::new("xdg-open").arg(&item.path).spawn();
    }
}

fn item_icon(item: &DesktopItem) -> Image {
    if item.is_dir {
        return image_from_bytes(ICON_FOLDER, 48);
    }
    if let Some(ref icon_name) = item.icon_name {
        if let Some(p) = crate::find_flatpak_icon(icon_name) {
            let img = Image::from_file(&p);
            img.set_pixel_size(48);
            return img;
        }
    }
    if is_image_ext(&item.path) {
        if let Ok(tex) = Texture::from_filename(&item.path) {
            let img = Image::new();
            img.set_pixel_size(48);
            img.set_paintable(Some(&tex));
            return img;
        }
        return image_from_bytes(ICON_IMG, 48);
    }
    image_from_bytes(ICON_DOC, 48)
}

fn prompt_name_dialog(
    title: &str,
    placeholder: &str,
    initial: &str,
    confirm_label: &str,
    on_submit: impl Fn(String) + 'static,
) {
    let win = Window::builder()
        .title(title)
        .default_width(320)
        .resizable(false)
        .build();
    win.add_css_class("desktop-dialog");

    let box_v = GtkBox::new(Orientation::Vertical, 12);
    box_v.set_margin_top(16);
    box_v.set_margin_bottom(16);
    box_v.set_margin_start(16);
    box_v.set_margin_end(16);

    let lbl = Label::new(Some(title));
    lbl.add_css_class("tray-title");
    lbl.set_halign(Align::Start);
    box_v.append(&lbl);

    let entry = Entry::new();
    entry.set_placeholder_text(Some(placeholder));
    if !initial.is_empty() {
        entry.set_text(initial);
    }
    box_v.append(&entry);

    let actions = GtkBox::new(Orientation::Horizontal, 8);
    actions.set_halign(Align::End);
    let cancel = Button::with_label("Cancel");
    let ok = Button::with_label(confirm_label);
    ok.add_css_class("primary-btn");
    actions.append(&cancel);
    actions.append(&ok);
    box_v.append(&actions);

    let win_c = win.clone();
    cancel.connect_clicked(move |_| win_c.close());

    let on_submit = Rc::new(on_submit);
    let win_ok = win.clone();
    let entry_ok = entry.clone();
    let sub_ok = Rc::clone(&on_submit);
    ok.connect_clicked(move |_| {
        let name = entry_ok.text().trim().to_string();
        if !name.is_empty() && !name.contains('/') {
            sub_ok(name);
        }
        win_ok.close();
    });

    let win_ent = win.clone();
    let sub_ent = Rc::clone(&on_submit);
    entry.connect_activate(move |e| {
        let name = e.text().trim().to_string();
        if !name.is_empty() && !name.contains('/') {
            sub_ent(name);
        }
        win_ent.close();
    });

    win.set_child(Some(&box_v));
    win.present();
    entry.grab_focus();
}

fn show_context_menu(
    anchor: &impl IsA<gtk4::Widget>,
    x: f64,
    y: f64,
    buttons: Vec<(&str, Box<dyn Fn()>)>,
) {
    let pop = Popover::new();
    pop.add_css_class("desktop-popover");
    pop.set_parent(anchor);
    pop.set_has_arrow(false);
    pop.set_pointing_to(Some(&gtk4::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));

    let list = GtkBox::new(Orientation::Vertical, 2);
    list.add_css_class("desktop-menu");
    list.set_margin_top(6);
    list.set_margin_bottom(6);
    list.set_margin_start(6);
    list.set_margin_end(6);

    for (label, cb) in buttons {
        if label == "---" {
            let sep = Separator::new(Orientation::Horizontal);
            sep.add_css_class("desktop-menu-sep");
            sep.set_margin_top(3);
            sep.set_margin_bottom(3);
            list.append(&sep);
            continue;
        }
        let btn = Button::with_label(label);
        btn.add_css_class("desktop-menu-item");
        btn.set_halign(Align::Fill);
        if let Some(child) = btn.child().and_then(|w| w.downcast::<Label>().ok()) {
            child.set_xalign(0.0);
        }
        let pop_c = pop.clone();
        btn.connect_clicked(move |_| {
            pop_c.popdown();
            cb();
        });
        list.append(&btn);
    }

    pop.set_child(Some(&list));
    let pop_un = pop.clone();
    pop.connect_closed(move |_| {
        let p = pop_un.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    pop.popup();
}

fn select_only(placed: &[PlacedTile], selected_key: Option<&str>) {
    for pt in placed {
        if Some(pt.item.key.as_str()) == selected_key {
            pt.tile.add_css_class("selected");
        } else {
            pt.tile.remove_css_class("selected");
        }
    }
}

fn find_folder_under(placed: &[PlacedTile], cx: f64, cy: f64, exclude_key: &str) -> Option<PlacedTile> {
    placed.iter().find(|pt| {
        if !pt.item.is_dir || pt.item.key == exclude_key {
            return false;
        }
        let (fx, fy) = pt.pos.get();
        cx >= fx && cx <= fx + TILE_W && cy >= fy && cy <= fy + TILE_H
    }).cloned()
}

pub fn build_desktop(app: &Application) {
    let win = ApplicationWindow::builder()
        .application(app)
        .decorated(false)
        .title("SlickOS Desktop")
        .build();
    win.add_css_class("desktop-window");
    win.init_layer_shell();
    win.set_layer(Layer::Bottom);
    win.set_exclusive_zone(0);
    win.set_keyboard_mode(KeyboardMode::OnDemand);
    win.set_namespace("slick-desktop");
    win.set_anchor(Edge::Top, true);
    win.set_anchor(Edge::Bottom, true);
    win.set_anchor(Edge::Left, true);
    win.set_anchor(Edge::Right, true);
    win.set_margin(Edge::Bottom, 0);

    let fixed = Fixed::new();
    fixed.set_hexpand(true);
    fixed.set_vexpand(true);

    let placed_state: Rc<RefCell<Vec<PlacedTile>>> = Rc::new(RefCell::new(Vec::new()));
    let layout_state: Rc<RefCell<HashMap<String, (f64, f64)>>> = Rc::new(RefCell::new(load_layout()));
    let last_sig = Rc::new(RefCell::new(desktop_signature()));

    let reload_cell: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let fixed_c = fixed.clone();
    let placed_c = Rc::clone(&placed_state);
    let layout_c = Rc::clone(&layout_state);
    let win_for_size = win.clone();
    let reload_ref_for_drag = Rc::clone(&reload_cell);

    let layout_cell: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let _ = &layout_cell;
    let reload_fn: Rc<dyn Fn()> = Rc::new(move || {
        while let Some(child) = fixed_c.first_child() {
            fixed_c.remove(&child);
        }
        placed_c.borrow_mut().clear();

        let items = scan_desktop_items();
        let mut layout = layout_c.borrow_mut();
        let max_h = (win_for_size.height() as f64).max(700.0);
        let max_w = (win_for_size.width() as f64).max(1200.0);
        let mut occupied: Vec<(f64, f64)> = items
            .iter()
            .filter_map(|it| layout.get(&it.key).copied())
            .collect();

        let mut layout_changed = false;
        for item in items {
            let (px, py) = if let Some(&pos) = layout.get(&item.key) {
                snap_to_grid(pos.0, pos.1, max_w, max_h)
            } else {
                let slot = find_free_slot(&occupied, max_h);
                occupied.push(slot);
                layout.insert(item.key.clone(), slot);
                layout_changed = true;
                slot
            };

            let tile = GtkBox::new(Orientation::Vertical, 6);
            tile.add_css_class("desktop-tile");
            tile.set_size_request(TILE_W as i32, TILE_H as i32);
            tile.set_halign(Align::Center);
            tile.set_valign(Align::Start);

            let icon = item_icon(&item);
            icon.set_halign(Align::Center);
            tile.append(&icon);

            let lbl = Label::new(Some(&item.name));
            lbl.add_css_class("desktop-label");
            lbl.set_justify(gtk4::Justification::Center);
            lbl.set_max_width_chars(12);
            lbl.set_lines(2);
            lbl.set_wrap(true);
            lbl.set_wrap_mode(gtk4::pango::WrapMode::WordChar);
            lbl.set_ellipsize(gtk4::pango::EllipsizeMode::End);
            tile.append(&lbl);

            fixed_c.put(&tile, px, py);

            let pos_cell = Rc::new(Cell::new((px, py)));
            placed_c.borrow_mut().push(PlacedTile {
                item,
                tile,
                pos: pos_cell,
            });
        }

        if layout_changed {
            save_layout(&layout);
        }
    });

    *reload_ref_for_drag.borrow_mut() = Some(Rc::clone(&reload_fn));
    reload_fn();

    // Left click (select / double-click open) + drag-to-grid on fixed container
    let drag = GestureDrag::new();
    drag.set_button(1);
    let drag_active: Rc<RefCell<Option<(PlacedTile, f64, f64)>>> = Rc::new(RefCell::new(None));
    let drag_moved = Rc::new(Cell::new(false));

    let placed_db = Rc::clone(&placed_state);
    let act_b = Rc::clone(&drag_active);
    let mov_b = Rc::clone(&drag_moved);
    drag.connect_drag_begin(move |_, sx, sy| {
        mov_b.set(false);
        let hit = placed_db
            .borrow()
            .iter()
            .find(|pt| {
                let (px, py) = pt.pos.get();
                sx >= px && sx <= px + TILE_W && sy >= py && sy <= py + TILE_H
            })
            .cloned();
        if let Some(pt) = hit {
            let (ox, oy) = pt.pos.get();
            select_only(&placed_db.borrow(), Some(&pt.item.key));
            *act_b.borrow_mut() = Some((pt, ox, oy));
        } else {
            select_only(&placed_db.borrow(), None);
            *act_b.borrow_mut() = None;
        }
    });

    let fixed_du = fixed.clone();
    let placed_du = Rc::clone(&placed_state);
    let act_u = Rc::clone(&drag_active);
    let mov_u = Rc::clone(&drag_moved);
    let win_du = win.clone();
    drag.connect_drag_update(move |_, dx, dy| {
        let Some((ref pt, ox, oy)) = *act_u.borrow() else {
            return;
        };
        if !mov_u.get() && (dx.abs() + dy.abs()) < 6.0 {
            return;
        }
        mov_u.set(true);
        let mw = (win_du.width() as f64).max(1200.0) - TILE_W - 8.0;
        let mh = (win_du.height() as f64).max(700.0) - TILE_H - 8.0;
        let nx = (ox + dx).clamp(8.0, mw.max(8.0));
        let ny = (oy + dy).clamp(8.0, mh.max(8.0));
        fixed_du.move_(&pt.tile, nx, ny);

        let list = placed_du.borrow();
        for other in list.iter() {
            other.tile.remove_css_class("drop-target");
        }
        if let Some(target) =
            find_folder_under(&list, nx + TILE_W / 2.0, ny + TILE_H / 2.0, &pt.item.key)
        {
            target.tile.add_css_class("drop-target");
        }
    });

    let fixed_de = fixed.clone();
    let placed_de = Rc::clone(&placed_state);
    let layout_de = Rc::clone(&layout_state);
    let act_e = Rc::clone(&drag_active);
    let mov_e = Rc::clone(&drag_moved);
    let reload_de = Rc::clone(&reload_fn);
    let win_de = win.clone();
    drag.connect_drag_end(move |_, dx, dy| {
        let Some((pt, ox, oy)) = act_e.borrow_mut().take() else {
            return;
        };
        for other in placed_de.borrow().iter() {
            other.tile.remove_css_class("drop-target");
        }
        if !mov_e.get() {
            return;
        }
        let max_w = (win_de.width() as f64).max(1200.0);
        let max_h = (win_de.height() as f64).max(700.0);
        let nx = (ox + dx).clamp(8.0, (max_w - TILE_W - 8.0).max(8.0));
        let ny = (oy + dy).clamp(8.0, (max_h - TILE_H - 8.0).max(8.0));

        let drop_target = {
            let list = placed_de.borrow();
            find_folder_under(&list, nx + TILE_W / 2.0, ny + TILE_H / 2.0, &pt.item.key)
        };

        if let Some(target) = drop_target {
            let dest = target.item.path.join(&pt.item.key);
            if !dest.exists() && fs::rename(&pt.item.path, &dest).is_ok() {
                let mut map = layout_de.borrow_mut();
                map.remove(&pt.item.key);
                save_layout(&map);
                drop(map);
                reload_de();
                return;
            }
            fixed_de.move_(&pt.tile, ox, oy);
            pt.pos.set((ox, oy));
            return;
        }

        let (sx, sy) = snap_to_grid(nx, ny, max_w, max_h);
        let occupied_by_other = placed_de.borrow().iter().any(|other| {
            if other.item.key == pt.item.key {
                return false;
            }
            let (px, py) = other.pos.get();
            (px - sx).abs() < TILE_W * 0.5 && (py - sy).abs() < TILE_H * 0.5
        });
        let (final_x, final_y) = if occupied_by_other { (ox, oy) } else { (sx, sy) };

        fixed_de.move_(&pt.tile, final_x, final_y);
        pt.pos.set((final_x, final_y));
        let mut map = layout_de.borrow_mut();
        map.insert(pt.item.key.clone(), (final_x, final_y));
        save_layout(&map);
    });
    fixed.add_controller(drag);

    let click_left = GestureClick::new();
    click_left.set_button(1);
    let placed_cl = Rc::clone(&placed_state);
    click_left.connect_pressed(move |_, n_press, x, y| {
        let hit = placed_cl
            .borrow()
            .iter()
            .find(|pt| {
                let (px, py) = pt.pos.get();
                x >= px && x <= px + TILE_W && y >= py && y <= py + TILE_H
            })
            .cloned();
        if let Some(pt) = hit {
            select_only(&placed_cl.borrow(), Some(&pt.item.key));
            if n_press == 2 {
                open_desktop_item(&pt.item);
            }
        } else {
            select_only(&placed_cl.borrow(), None);
        }
    });
    fixed.add_controller(click_left);

    let bg_click = GestureClick::new();
    bg_click.set_button(3);
    bg_click.set_propagation_phase(gtk4::PropagationPhase::Capture);
    let win_bg = win.clone();
    let placed_bg = Rc::clone(&placed_state);
    let layout_bg = Rc::clone(&layout_state);
    let reload_bg = Rc::clone(&reload_fn);
    bg_click.connect_pressed(move |g, _, x, y| {
        g.set_state(gtk4::EventSequenceState::Claimed);
        let hit = placed_bg
            .borrow()
            .iter()
            .find(|pt| {
                let (px, py) = pt.pos.get();
                x >= px && x <= px + TILE_W && y >= py && y <= py + TILE_H
            })
            .cloned();

        if let Some(pt) = hit {
            let item_ctx = pt.item;
            select_only(&placed_bg.borrow(), Some(&item_ctx.key));
            let it_open = item_ctx.clone();
            let it_ren = item_ctx.clone();
            let it_del = item_ctx.clone();
            let lay_r = Rc::clone(&layout_bg);
            let lay_d = Rc::clone(&layout_bg);
            let trig_r = Rc::clone(&reload_bg);
            let trig_d = Rc::clone(&reload_bg);
            show_context_menu(
                &win_bg,
                x,
                y,
                vec![
                    ("Open", Box::new(move || open_desktop_item(&it_open))),
                    (
                        "Rename...",
                        Box::new(move || {
                            let old = it_ren.path.clone();
                            let old_key = it_ren.key.clone();
                            let cur = old
                                .file_name()
                                .map(|s| s.to_string_lossy().to_string())
                                .unwrap_or_default();
                            let lay = Rc::clone(&lay_r);
                            let trig = Rc::clone(&trig_r);
                            prompt_name_dialog(
                                "Rename",
                                "New name",
                                &cur,
                                "Rename",
                                move |new_name| {
                                    if let Some(parent) = old.parent() {
                                        if fs::rename(&old, parent.join(&new_name)).is_ok() {
                                            let mut map = lay.borrow_mut();
                                            if let Some(pos) = map.remove(&old_key) {
                                                map.insert(new_name, pos);
                                                save_layout(&map);
                                            }
                                            drop(map);
                                            trig();
                                        }
                                    }
                                },
                            );
                        }),
                    ),
                    ("---", Box::new(|| {})),
                    (
                        "Delete",
                        Box::new(move || {
                            let ok = if it_del.is_dir {
                                fs::remove_dir_all(&it_del.path).is_ok()
                            } else {
                                fs::remove_file(&it_del.path).is_ok()
                            };
                            if ok {
                                let mut map = lay_d.borrow_mut();
                                map.remove(&it_del.key);
                                save_layout(&map);
                                drop(map);
                                trig_d();
                            }
                        }),
                    ),
                ],
            );
            return;
        }

        select_only(&placed_bg.borrow(), None);
        let trig_f = Rc::clone(&reload_bg);
        let trig_d = Rc::clone(&reload_bg);
        let trig_r = Rc::clone(&reload_bg);
        let lay_f = Rc::clone(&layout_bg);
        let lay_d = Rc::clone(&layout_bg);
        show_context_menu(
            &win_bg,
            x,
            y,
            vec![
                (
                    "New Folder...",
                    Box::new(move || {
                        let trig = Rc::clone(&trig_d);
                        let lay = Rc::clone(&lay_d);
                        prompt_name_dialog("New Folder", "Folder name", "", "Create", move |name| {
                            if fs::create_dir_all(desktop_dir().join(&name)).is_ok() {
                                lay.borrow_mut().insert(name, (x.max(8.0), y.max(8.0)));
                                save_layout(&lay.borrow());
                                trig();
                            }
                        });
                    }),
                ),
                (
                    "New File...",
                    Box::new(move || {
                        let trig = Rc::clone(&trig_f);
                        let lay = Rc::clone(&lay_f);
                        prompt_name_dialog("New File", "File name", "", "Create", move |name| {
                            let p = desktop_dir().join(&name);
                            if !p.exists() && fs::write(p, "").is_ok() {
                                lay.borrow_mut().insert(name, (x.max(8.0), y.max(8.0)));
                                save_layout(&lay.borrow());
                                trig();
                            }
                        });
                    }),
                ),
                ("---", Box::new(|| {})),
                (
                    "Open Terminal Here",
                    Box::new(|| {
                        let _ = Command::new("foot")
                            .arg("--working-directory")
                            .arg(desktop_dir())
                            .spawn();
                    }),
                ),
                (
                    "Open in Files",
                    Box::new(|| {
                        let _ = Command::new("slick-files").arg(desktop_dir()).spawn();
                    }),
                ),
                ("---", Box::new(|| {})),
                (
                    "Change Wallpaper...",
                    Box::new(|| {
                        let _ = Command::new("slick-settings").spawn();
                    }),
                ),
                ("Refresh", Box::new(move || trig_r())),
            ],
        );
    });
    win.add_controller(bg_click);

    let bg_left = GestureClick::new();
    bg_left.set_button(1);
    let placed_l = Rc::clone(&placed_state);
    bg_left.connect_pressed(move |_, _, _, _| {
        select_only(&placed_l.borrow(), None);
    });
    win.add_controller(bg_left);

    let reload_timer = Rc::clone(&reload_fn);
    glib::timeout_add_seconds_local(1, move || {
        let next = desktop_signature();
        if *last_sig.borrow() != next {
            *last_sig.borrow_mut() = next;
            reload_timer();
        }
        glib::ControlFlow::Continue
    });

    win.set_child(Some(&fixed));
    win.present();
}
