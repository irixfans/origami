//! The windows of a machine with several screens. The machine's page shows the
//! one the core names; View, Monitors opens each of the others in a window.

use crate::app::App;
use crate::machine::{HeadView, MachineUi};
use crate::view_scale::ViewScale;
use crate::{commands, display, input, window};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use origami_core::facade::{monitors, Monitor, UiString};
use std::rc::Rc;

pub struct Window {
    pub win: adw::ApplicationWindow,
    pub view: Rc<HeadView>,
    pub toasts: adw::ToastOverlay,
    title: adw::WindowTitle,
    monitor_items: gio::Menu,
}

/// The commands a monitor's window has, under the machine window's identifiers and shortcuts.
const COMMANDS: [&str; 7] = [
    "machine.screenshot",
    "view.full-screen",
    "view.fit",
    "view.actual-size",
    "view.scale-1x",
    "view.scale-2x",
    "machine.release-keys",
];

/// Fill a View menu's section with the machine's monitors, or nothing for a machine with one.
pub fn fill_menu(section: &gio::Menu, all: &[Monitor]) {
    section.remove_all();
    if all.is_empty() {
        return;
    }
    let sub = gio::Menu::new();
    for m in all {
        let item = gio::MenuItem::new(Some(&m.name), None);
        item.set_action_and_target_value(Some("win.view.monitor"), Some(&m.head.to_variant()));
        sub.append_item(&item);
    }
    section.append_submenu(Some(UiString::Monitors.text()), &sub);
}

/// Give `win` the action the Monitors menu calls.
pub fn add_action(win: &adw::ApplicationWindow, choose: impl Fn(u32) + 'static) {
    let act = gio::SimpleAction::new("view.monitor", Some(glib::VariantTy::UINT32));
    act.connect_activate(move |_, head| {
        if let Some(head) = head.and_then(|v| v.get::<u32>()) {
            choose(head);
        }
    });
    win.add_action(&act);
}

/// Bring the monitor of `head` forward: the machine's page, or a window of its own.
pub fn present(app: &Rc<App>, m: &Rc<MachineUi>, head: u32) {
    let all = monitors(&m.machine.view());
    let Some(monitor) = all.iter().find(|x| x.head == head) else {
        return;
    };
    if monitor.shown {
        if let Some(w) = m.root.root().and_downcast::<gtk::Window>() {
            w.present();
        }
        if m.console_alone() {
            m.choose(origami_core::facade::Surface::Screen);
            window::refresh(app);
        }
        return;
    }
    let open = m.monitors.borrow();
    if let Some(w) = open.iter().find(|w| w.view.head.get() == head) {
        w.win.present();
        return;
    }
    drop(open);
    let w = build(app, m, monitor);
    m.monitors.borrow_mut().push(w.clone());
    window::refresh(app);
    w.win.present();
    w.view.screen.grab_focus();
    if let Some(tex) = kept(m, head) {
        display::restore(&w.view, &tex);
    }
    display::pump(app, m);
}

fn kept(m: &MachineUi, head: u32) -> Option<gdk::Texture> {
    m.machine
        .take_kept_picture(head)?
        .downcast()
        .ok()
        .map(|t| *t)
}

fn build(app: &Rc<App>, m: &Rc<MachineUi>, monitor: &Monitor) -> Rc<Window> {
    let view = HeadView::new(
        &m.machine,
        &monitor.title,
        monitor.head,
        m.pointer.clone(),
        &monitor.title,
    );
    view.screen.add_overlay(&view.status);
    input::wire(app, &view);
    let menu = gio::Menu::new();
    let items = gio::Menu::new();
    for c in app
        .commands
        .iter()
        .filter(|c| COMMANDS.contains(&c.id.as_str()))
    {
        items.append(Some(&c.title), Some(&commands::action(&c.id)));
    }
    menu.append_section(None, &items);
    let monitor_items = gio::Menu::new();
    menu.append_section(None, &monitor_items);
    let title = adw::WindowTitle::new(&monitor.title, "");
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&title));
    header.pack_end(
        &gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .menu_model(&menu)
            .primary(true)
            .tooltip_text(UiString::OpenTheMainMenu.text())
            .build(),
    );
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&header);
    tv.set_content(Some(&view.letterbox));
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&tv));
    let win = adw::ApplicationWindow::builder()
        .application(&app.app)
        .title(&monitor.title)
        .default_width(640)
        .default_height(560)
        .content(&toasts)
        .build();
    view.set_page(&toasts);
    let w = Rc::new(Window {
        win: win.clone(),
        view,
        toasts,
        title,
        monitor_items,
    });
    for id in COMMANDS {
        let act = gio::SimpleAction::new(id, None);
        let (app, m, weak) = (app.clone(), Rc::downgrade(m), Rc::downgrade(&w));
        act.connect_activate(move |_, _| {
            if let (Some(m), Some(w)) = (m.upgrade(), weak.upgrade()) {
                run(&app, &m, &w, id);
            }
        });
        win.add_action(&act);
    }
    {
        let (app, m) = (app.clone(), Rc::downgrade(m));
        add_action(&win, move |head| {
            if let Some(m) = m.upgrade() {
                present(&app, &m, head);
            }
        });
    }
    let visible = |on: bool| {
        let v = w.view.clone();
        move |_: &adw::ToastOverlay| {
            let _ = v.machine.set_visible(v.head.get(), on);
        }
    };
    w.toasts.connect_map(visible(true));
    w.toasts.connect_unmap(visible(false));
    let (app, m, weak) = (app.clone(), Rc::downgrade(m), Rc::downgrade(&w));
    win.connect_close_request(move |_| {
        if let (Some(m), Some(w)) = (m.upgrade(), weak.upgrade()) {
            put_away(&app, &m, &w);
        }
        glib::Propagation::Proceed
    });
    w
}

fn run(app: &Rc<App>, m: &Rc<MachineUi>, w: &Window, id: &str) {
    match id {
        "machine.screenshot" => window::screenshot(&w.win, &w.toasts, m, &w.view),
        "machine.release-keys" => input::release_all(app, &w.view),
        "view.full-screen" => w.win.set_fullscreened(!w.win.is_fullscreen()),
        id => {
            if let Some(scale) = ViewScale::from_command(id) {
                w.view.resize_window(scale);
            }
        }
    }
}

/// The window is closing. The machine runs on, and the picture waits for the next view.
fn put_away(app: &Rc<App>, m: &MachineUi, w: &Rc<Window>) {
    m.monitors.borrow_mut().retain(|x| !Rc::ptr_eq(x, w));
    input::release_all(app, &w.view);
    keep_picture(&w.view);
}

/// Leave the picture for the next view of this head; the core refuses one of an ended run.
pub fn keep_picture(v: &HeadView) {
    if let Some(tex) = v.texture() {
        v.machine
            .keep_picture(v.run.get(), v.head.get(), Box::new(tex));
    }
}

pub fn close_all(m: &MachineUi) {
    let open = m.monitors.borrow().clone();
    for w in open {
        w.win.close();
    }
}

/// Close what no longer has a monitor of its own to show, and bring the rest up to date.
pub fn sync(m: &MachineUi) {
    if !m.state.get().is_up() {
        close_all(m);
        return;
    }
    let all = monitors(&m.machine.view());
    let open = m.monitors.borrow().clone();
    for w in open {
        // The machine's page took this head over.
        if w.view.head.get() == m.head.get() {
            w.win.close();
            continue;
        }
        w.title.set_subtitle(m.label().word);
        fill_menu(&w.monitor_items, &all);
    }
}
