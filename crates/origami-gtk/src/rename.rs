//! The Rename and Clone dialog: one name field, the core's words about it and,
//! for a clone, the progress of the copy.

use crate::app::{self, App};
use crate::library::Entry;
use crate::window::{self, Win};
use adw::prelude::*;
use gtk::glib;
use origami_core::facade::{OperationState, UiString, WindowId};
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
pub enum Ask {
    Rename,
    Clone,
}

pub fn present(app: &Rc<App>, w: &Rc<Win>, entry: Entry, ask: Ask) {
    let key = entry.dir.to_string_lossy().into_owned();
    let words = match ask {
        Ask::Rename => app.core.rename_dialog(&key),
        Ask::Clone => app.core.clone_dialog(&key),
    };
    let words = match words {
        Ok(words) => words,
        Err(e) => {
            let d = adw::AlertDialog::new(Some(&e.message), e.detail.as_deref());
            d.add_response("ok", UiString::Ok.text());
            d.present(Some(&w.win));
            return;
        }
    };
    let group = adw::PreferencesGroup::new();
    let name = adw::EntryRow::builder()
        .title(UiString::Name.text())
        .text(&words.name)
        .build();
    name.set_widget_name("name.entry");
    group.add(&name);
    let note = words.note.as_deref().map(gtk::glib::markup_escape_text);
    group.set_description(note.as_deref());
    let (dialog, go, bar, line, stop, err) =
        crate::settings::edit_dialog(&words.title, &words.confirm, &[&group]);
    dialog.set_widget_name("name.dialog");
    go.set_widget_name("name.go");
    err.set_widget_name("name.error");
    stop.set_widget_name("name.cancel");

    let check = {
        let (app, key, go, err) = (app.clone(), key.clone(), go.clone(), err.clone());
        move |name: &adw::EntryRow| {
            let text = name.text();
            let problem = match ask {
                Ask::Rename => app.core.rename_problem(&key, &text),
                Ask::Clone => app.core.clone_problem(&text),
            };
            err.set_label(problem.as_deref().unwrap_or_default());
            err.set_visible(problem.is_some());
            go.set_sensitive(match ask {
                Ask::Rename => app.core.can_rename(&key, &text),
                Ask::Clone => problem.is_none(),
            });
        }
    };
    check(&name);
    name.connect_changed(check);
    name.connect_entry_activated({
        let go = go.clone();
        move |_| {
            if go.is_sensitive() {
                go.emit_clicked();
            }
        }
    });

    // Closing the dialog gives up the copy.
    let copying = Rc::new(RefCell::new(None::<origami_core::facade::Operation>));
    dialog.connect_closed({
        let copying = copying.clone();
        move |_| {
            if let Some(op) = copying.borrow().as_ref() {
                op.cancel();
            }
        }
    });
    go.connect_clicked({
        let (app, w, dialog, name) = (app.clone(), w.clone(), dialog.clone(), name.clone());
        move |go| {
            go.set_sensitive(false);
            name.set_sensitive(false);
            err.set_visible(false);
            let fail = {
                let (go, name, err) = (go.clone(), name.clone(), err.clone());
                move |message: &str| {
                    err.set_label(message);
                    err.set_visible(true);
                    go.set_sensitive(true);
                    name.set_sensitive(true);
                }
            };
            let (app, w, dialog, key, typed) = (
                app.clone(),
                w.clone(),
                dialog.clone(),
                key.clone(),
                name.text().to_string(),
            );
            match ask {
                Ask::Rename => {
                    glib::spawn_future_local(async move {
                        let (core, old) = (app.core.clone(), key.clone());
                        let renamed =
                            gtk::gio::spawn_blocking(move || core.rename_machine(&old, &typed))
                                .await;
                        match renamed {
                            Ok(Ok(new)) => {
                                if let Some(m) = app::by_key(&app, &key) {
                                    window::drop_machine(&app, &m);
                                }
                                dialog.close();
                                app.prefs.borrow_mut().renamed(&key, &new);
                                app.prefs.borrow().save();
                                show(&app, &w, &new);
                            }
                            Ok(Err(e)) => fail(&e.message),
                            Err(_) => {}
                        }
                    });
                }
                Ask::Clone => match app.core.clone_machine(&key, &typed) {
                    Ok(op) => {
                        *copying.borrow_mut() = Some(op.clone());
                        bar.set_visible(true);
                        line.set_visible(true);
                        stop.set_visible(true);
                        let finished = op.clone();
                        let copying = copying.clone();
                        let heading = typed.trim().to_string();
                        crate::disks::follow(op, &bar, &line, &stop, move |state| {
                            copying.borrow_mut().take();
                            match state {
                                OperationState::Failed(e) => fail(&e.message),
                                OperationState::Succeeded => {
                                    dialog.close();
                                    if let Some(new) = finished.result_machine() {
                                        show(&app, &w, &new);
                                    }
                                    if let Some(notice) = finished.notice() {
                                        tell(&w, &heading, &notice);
                                    }
                                }
                                _ => {
                                    dialog.close();
                                }
                            }
                        });
                    }
                    Err(e) => fail(&e.message),
                },
            }
        }
    });
    dialog.present(Some(&w.win));
    name.grab_focus();
}

/// What a finished clone left out.
fn tell(w: &Win, heading: &str, notice: &str) {
    let d = adw::AlertDialog::new(Some(heading), Some(notice));
    d.set_widget_name("alert.dialog");
    d.add_response("ok", UiString::Ok.text());
    d.set_default_response(Some("ok"));
    d.set_close_response("ok");
    d.present(Some(&w.win));
}

/// List the library again and select the machine at `key`.
fn show(app: &Rc<App>, w: &Rc<Win>, key: &str) {
    app::rescan(app);
    if app.workspace.select(WindowId::LIBRARY, key).is_some() {
        window::show_selection(app, w);
    }
}
