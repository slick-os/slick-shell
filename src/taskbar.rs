use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, event_created_child};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self, ZwlrForeignToplevelHandleV1},
    zwlr_foreign_toplevel_manager_v1::{self, ZwlrForeignToplevelManagerV1},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowEntry {
    pub id: u32,
    pub title: String,
    pub app_id: String,
    pub activated: bool,
    pub minimized: bool,
}

pub enum TaskbarAction {
    Toggle(u32),
}

struct TrackedWindow {
    id: u32,
    handle: ZwlrForeignToplevelHandleV1,
    title: String,
    app_id: String,
    activated: bool,
    minimized: bool,
}

struct WlState {
    seat: Option<wl_seat::WlSeat>,
    manager: Option<ZwlrForeignToplevelManagerV1>,
    windows: Vec<TrackedWindow>,
    next_id: u32,
    dirty: bool,
}

impl Dispatch<wl_registry::WlRegistry, ()> for WlState {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            if interface == "wl_seat" && state.seat.is_none() {
                state.seat = Some(registry.bind::<wl_seat::WlSeat, _, _>(name, version.min(7), qh, ()));
            } else if interface == "zwlr_foreign_toplevel_manager_v1" && state.manager.is_none() {
                state.manager = Some(registry.bind::<ZwlrForeignToplevelManagerV1, _, _>(
                    name,
                    version.min(3),
                    qh,
                    (),
                ));
            }
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for WlState {
    fn event(
        _: &mut Self,
        _: &wl_seat::WlSeat,
        _: wl_seat::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for WlState {
    fn event(
        state: &mut Self,
        _: &ZwlrForeignToplevelManagerV1,
        event: zwlr_foreign_toplevel_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_foreign_toplevel_manager_v1::Event::Toplevel { toplevel } = event {
            let id = state.next_id;
            state.next_id = state.next_id.wrapping_add(1);
            state.windows.push(TrackedWindow {
                id,
                handle: toplevel,
                title: String::new(),
                app_id: String::new(),
                activated: false,
                minimized: false,
            });
            state.dirty = true;
        }
    }

    event_created_child!(WlState, ZwlrForeignToplevelManagerV1, [
        zwlr_foreign_toplevel_manager_v1::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for WlState {
    fn event(
        state: &mut Self,
        handle: &ZwlrForeignToplevelHandleV1,
        event: zwlr_foreign_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_foreign_toplevel_handle_v1::Event::Title { title } => {
                if let Some(w) = state.windows.iter_mut().find(|w| &w.handle == handle) {
                    w.title = title;
                }
            }
            zwlr_foreign_toplevel_handle_v1::Event::AppId { app_id } => {
                if let Some(w) = state.windows.iter_mut().find(|w| &w.handle == handle) {
                    w.app_id = app_id;
                }
            }
            zwlr_foreign_toplevel_handle_v1::Event::State { state: raw } => {
                if let Some(w) = state.windows.iter_mut().find(|w| &w.handle == handle) {
                    let mut act = false;
                    let mut min = false;
                    for chunk in raw.chunks_exact(4) {
                        let code = u32::from_ne_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                        if let WEnum::Value(st) = zwlr_foreign_toplevel_handle_v1::State::try_from(code)
                            .map(WEnum::Value)
                            .unwrap_or(WEnum::Unknown(code))
                        {
                            match st {
                                zwlr_foreign_toplevel_handle_v1::State::Activated => act = true,
                                zwlr_foreign_toplevel_handle_v1::State::Minimized => min = true,
                                _ => {}
                            }
                        }
                    }
                    w.activated = act;
                    w.minimized = min;
                }
            }
            zwlr_foreign_toplevel_handle_v1::Event::Done => {
                state.dirty = true;
            }
            zwlr_foreign_toplevel_handle_v1::Event::Closed => {
                state.windows.retain(|w| &w.handle != handle);
                handle.destroy();
                state.dirty = true;
            }
            _ => {}
        }
    }
}

pub fn start_taskbar_watcher() -> (Receiver<Vec<WindowEntry>>, Sender<TaskbarAction>) {
    let (snap_tx, snap_rx) = mpsc::channel();
    let (act_tx, act_rx) = mpsc::channel::<TaskbarAction>();

    thread::spawn(move || {
        let Ok(conn) = Connection::connect_to_env() else {
            return;
        };
        let display = conn.display();
        let mut queue = conn.new_event_queue();
        let qh = queue.handle();
        let _registry = display.get_registry(&qh, ());

        let mut state = WlState {
            seat: None,
            manager: None,
            windows: Vec::new(),
            next_id: 1,
            dirty: false,
        };
        let _ = queue.roundtrip(&mut state);
        let _ = queue.roundtrip(&mut state);

        loop {
            while let Ok(act) = act_rx.try_recv() {
                match act {
                    TaskbarAction::Toggle(id) => {
                        if let Some(w) = state.windows.iter().find(|w| w.id == id) {
                            if w.minimized || !w.activated {
                                w.handle.unset_minimized();
                                if let Some(ref seat) = state.seat {
                                    w.handle.activate(seat);
                                }
                            } else {
                                w.handle.set_minimized();
                            }
                            let _ = conn.flush();
                        }
                    }
                }
            }

            let _ = queue.dispatch_pending(&mut state);
            let _ = conn.flush();
            if let Some(guard) = conn.prepare_read() {
                let _ = guard.read();
            }
            let _ = queue.dispatch_pending(&mut state);

            if state.dirty {
                state.dirty = false;
                let snapshot: Vec<WindowEntry> = state
                    .windows
                    .iter()
                    .filter(|w| !w.app_id.starts_with("slick-shell") && !w.title.is_empty())
                    .map(|w| WindowEntry {
                        id: w.id,
                        title: w.title.clone(),
                        app_id: w.app_id.clone(),
                        activated: w.activated,
                        minimized: w.minimized,
                    })
                    .collect();
                let _ = snap_tx.send(snapshot);
            }

            thread::sleep(Duration::from_millis(40));
        }
    });

    (snap_rx, act_tx)
}
