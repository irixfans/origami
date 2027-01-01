//! What a hidden view asks of the producer, against a scripted one.
#![cfg(target_os = "linux")]

mod common;

use common::*;
use origami_display::v4::attach::Attached;
use origami_display::v4::wire::{self, ToProducer};
use origami_engine::{Frame, FrameSource, MachineId};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[test]
fn a_view_hidden_while_starting_gets_its_first_picture_and_then_no_more() {
    let later = Arc::new(AtomicBool::new(false));
    let go = later.clone();
    let p = Producer::start(move |_, c: &mut Conn| {
        c.path(1, 0, 0, "");
        c.shm_slot(3);
        c.ready(3, 1);
        let r = c.first_request();
        c.send(frame(3, r.frame_seen + 1, 1), None);
        until("the test to go on", || go.load(Ordering::SeqCst));
        // The guest changes mode and draws again.
        c.send(head(3, 2, W / 2), None);
        c.send(frame(3, r.frame_seen + 2, 2), None);
        while let Some(m) = c.next() {
            if matches!(m, ToProducer::Request(r) if r.kinds & wire::REQ_FRAME != 0) {
                c.tx.send(Note::Request { sample_now: false }).unwrap();
            }
        }
    });
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = wakes.clone();
    p.hold_welcome.store(true, Ordering::SeqCst);
    let a = Attached::connect(
        p.path.clone(),
        None,
        MachineId(1),
        Arc::new(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
        }),
        || true,
    )
    .unwrap();
    let _ = p.hello();
    // Another machine is selected before this one has described its screen.
    a.set_visible(false);
    p.hold_welcome.store(false, Ordering::SeqCst);
    until("a wake for the first picture", || {
        wakes.load(Ordering::SeqCst) > 0
    });
    let mut px = Vec::new();
    assert!(matches!(a.take_frame(0, &mut px), Some(Frame::Rows(_))));
    let _ = p.sample_now();

    later.store(true, Ordering::SeqCst);
    until("the new mode", || a.heads()[0].width == W / 2);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    assert!(p.notes.try_recv().is_err(), "it asked for another frame");
    drop(a);
}
