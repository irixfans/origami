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
fn a_hidden_view_gets_the_first_picture_of_each_mode_and_no_more() {
    let later = Arc::new(AtomicBool::new(false));
    let go = later.clone();
    let p = Producer::start(move |_, c: &mut Conn| {
        c.path(1, 0, 0, "");
        c.shm_slot(3);
        c.ready(3, 1);
        let r = c.first_request();
        c.send(frame(3, r.frame_seen + 1, 1), None);
        until("the test to go on", || go.load(Ordering::SeqCst));
        // The guest changes mode, and draws twice when asked once.
        c.send(head(3, 2, W / 2), None);
        c.first_request();
        c.send(frame(3, r.frame_seen + 2, 2), None);
        c.send(frame(3, r.frame_seen + 3, 2), None);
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
    until("a wake for the new mode's picture", || {
        wakes.load(Ordering::SeqCst) > 1
    });
    assert!(a.heads()[0].active);
    assert_eq!(a.heads()[0].width, W / 2);
    let _ = p.sample_now();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(wakes.load(Ordering::SeqCst), 2);
    assert!(p.notes.try_recv().is_err(), "it asked for another frame");
    drop(a);
}

/// A view hidden before its producer has described a head.
fn hidden(p: &Producer) -> Arc<Attached> {
    p.hold_welcome.store(true, Ordering::SeqCst);
    let a = Attached::connect(p.path.clone(), None, MachineId(1), Arc::new(|_| {}), || {
        true
    })
    .unwrap();
    let _ = p.hello();
    a.set_visible(false);
    p.hold_welcome.store(false, Ordering::SeqCst);
    a
}

#[test]
fn a_hidden_head_asks_again_for_a_dropped_first_frame() {
    let p = Producer::start(|_, c: &mut Conn| {
        c.path(1, 0, 0, "");
        c.shm_slot(3);
        c.ready(3, 2);
        c.first_request();
        c.send(frame(3, 1, 1), None);
        c.first_request();
        c.send(frame(3, 2, 2), None);
        while c.next().is_some() {}
    });
    let a = hidden(&p);
    until("the picture", || {
        a.heads().first().is_some_and(|h| h.active)
    });
}

#[test]
fn a_hidden_head_gives_up_on_frames_it_cannot_use() {
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    let p = Producer::start(move |_, c: &mut Conn| {
        c.path(1, 0, 0, "");
        c.shm_slot(3);
        c.ready(3, 2);
        while let Some(m) = c.next() {
            if matches!(m, ToProducer::Request(r) if r.kinds & wire::REQ_FRAME != 0) {
                let n = count.fetch_add(1, Ordering::SeqCst) + 1;
                c.send(frame(3, n as u64, 1), None);
            }
        }
    });
    let _a = hidden(&p);
    until("the retries", || asked.load(Ordering::SeqCst) >= 5);
    std::thread::sleep(Duration::from_millis(200));
    let settled = asked.load(Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(asked.load(Ordering::SeqCst), settled);
    assert!(settled < 20, "asked {settled} times");
}
