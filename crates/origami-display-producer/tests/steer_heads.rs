//! Follow mode reads the steering block of the head the viewer shows, not
//! head 0's, on a machine with several heads.

use origami_display::v4::sys::{UnixListener, UnixStream};
use origami_display::v4::viewer::Viewer;
use origami_display::v4::wire;
use origami_display_producer::reference::PullHost;
use origami_display_producer::{Config, HeadSpec, InputEvent as Heard, Producer};
use origami_engine::{InputEvent, PointerButton};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(10), "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_shown_heads_block_is_followed() {
    let dir = std::env::temp_dir().join(format!("steer-heads-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("d.sock");
    let cfg = Config {
        steering: true,
        ..Default::default()
    };
    let p = Producer::start(
        cfg,
        UnixListener::bind(&path).unwrap(),
        Box::new(PullHost::new()),
        Producer::waker().unwrap(),
    )
    .unwrap();
    let spec = HeadSpec {
        pointer_mode: wire::POINTER_STEERED,
        ..Default::default()
    };
    p.with(|e| {
        for _ in 0..3 {
            e.add_head(spec.clone()).unwrap();
        }
    });
    let h = p.handle();
    h.steer(0, 0, 7, 7);
    h.steer(1, 1, 111, 222);
    h.steer(2, 1, 333, 444);

    let viewer = Arc::new(Viewer::new());
    let stream = UnixStream::connect(&path).unwrap();
    let thread = {
        let v = viewer.clone();
        std::thread::spawn(move || {
            let _ = v.run(stream, &|| {});
        })
    };
    // Each call re-aims the viewer at the first head with a picture.
    let touch = || {
        let _ = viewer.send_input(&[InputEvent::PointerAt {
            head: 0,
            x: 1,
            y: 1,
        }]);
        viewer.followed_cursor().map(|(_, x, y)| (x, y))
    };
    until("three heads", || viewer.heads().len() == 3);
    assert_eq!(touch(), None);
    p.with(|e| e.remove_head(0));
    until("head 1 followed", || touch() == Some((111, 222)));
    p.with(|e| e.remove_head(1));
    until("head 2 followed", || touch() == Some((333, 444)));

    viewer.close();
    thread.join().unwrap();
    p.stop();
    let _ = std::fs::remove_dir_all(&dir);
}

/// A tablet ignores relative steps, so a cursor reported on its head is not followed.
#[test]
fn a_head_that_takes_positions_is_sent_them() {
    let dir = std::env::temp_dir().join(format!("steer-tablet-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("d.sock");
    let cfg = Config {
        steering: true,
        ..Default::default()
    };
    let host = PullHost::new();
    let heard = host.events.clone();
    let p = Producer::start(
        cfg,
        UnixListener::bind(&path).unwrap(),
        Box::new(host),
        Producer::waker().unwrap(),
    )
    .unwrap();
    p.with(|e| {
        e.add_head(HeadSpec {
            pointer_mode: wire::POINTER_STEERED,
            ..Default::default()
        })
        .unwrap();
    });
    p.handle().steer(0, 1, 100, 100);

    let viewer = Arc::new(Viewer::new());
    let stream = UnixStream::connect(&path).unwrap();
    let thread = {
        let v = viewer.clone();
        std::thread::spawn(move || {
            let _ = v.run(stream, &|| {});
        })
    };
    // The heads arrive a moment before follow mode does.
    until("follow mode", || viewer.followed_cursor().is_some());
    let at = InputEvent::PointerAt {
        head: 0,
        x: 50,
        y: 40,
    };
    let press = |down| InputEvent::Button {
        button: PointerButton::Left,
        down,
    };
    let has = |want: &dyn Fn(&Heard) -> bool| heard.lock().unwrap().iter().any(want);
    let button = |d| move |e: &Heard| matches!(e, Heard::Button { down, .. } if *down == d);

    // An ordinary head is followed, and the press waits for the cursor.
    viewer.send_input(&[at, press(true)]).unwrap();
    until("a step", || has(&|e| matches!(e, Heard::Rel { .. })));

    // The guest's tablet appears: what waited is released.
    p.with(|e| e.set_pointer_mode(0, wire::POINTER_ABSOLUTE));
    until("the held press", || has(&button(1)));
    until("the new mode", || {
        viewer.send_input(&[at]).unwrap();
        has(&|e| matches!(e, Heard::Abs { .. }))
    });
    heard.lock().unwrap().clear();

    viewer.send_input(&[at, press(false)]).unwrap();
    until("the release", || has(&button(0)));
    let got = heard.lock().unwrap().clone();
    // The position comes first, and there is no step anywhere.
    assert!(
        !got.iter().any(|e| matches!(e, Heard::Rel { .. })),
        "{got:?}"
    );
    assert!(
        matches!(
            got[..],
            [
                ..,
                Heard::Abs { x: 50, y: 40, .. },
                Heard::ReportEnd,
                Heard::Button { down: 0, .. },
                Heard::ReportEnd
            ]
        ),
        "{got:?}"
    );
    // Where the cursor is stays known.
    assert_eq!(
        viewer.followed_cursor().map(|(_, x, y)| (x, y)),
        Some((100, 100))
    );

    viewer.close();
    thread.join().unwrap();
    p.stop();
    let _ = std::fs::remove_dir_all(&dir);
}
