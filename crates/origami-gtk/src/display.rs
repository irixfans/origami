//! Getting the machine's picture onto the screen.
//!
//! Imported path: the engine names rows of memory the GPU already holds; we
//! copy only the lines that changed into a ring of dma-buf images on the GPU
//! and hand the newest to GTK as a `GdkDmabufTexture` inside a
//! `GtkGraphicsOffload`. No CPU touches a pixel. Fallback path (no Vulkan
//! device, or `--no-import`): the engine copies the changed lines out of
//! shared memory and the picture is a memory texture.

use crate::app::{App, Msg};
use crate::machine::{HeadView, MachineUi};
use crate::vk;
use adw::prelude::*;
use gtk::{gdk, glib};
use origami_engine::{Frame, ImportedUpdate};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Samples kept for the percentiles; older ones fall off.
const SAMPLES: usize = 4096;

pub fn push_capped(v: &mut Vec<u32>, x: u32) {
    if v.len() >= SAMPLES {
        v.drain(..SAMPLES / 2);
    }
    v.push(x);
}

pub fn dmabuf_modifiers(win: &impl IsA<gtk::Widget>) -> Vec<u64> {
    let display = win.display();
    let formats = display.dmabuf_formats();
    (0..formats.n_formats())
        .map(|i| formats.format(i))
        .filter(|(fourcc, _)| *fourcc == vk::DRM_FORMAT_XRGB8888)
        .map(|(_, m)| m)
        .collect()
}

/// Take whatever the machine has drawn since last time and show it.
pub fn pump(app: &Rc<App>, m: &Rc<MachineUi>) {
    m.wake_pending
        .store(false, std::sync::atomic::Ordering::Release);
    let heads = m.machine.heads();
    let active = |head: u32| heads.get(head as usize).is_some_and(|h| h.active);
    m.lit_heads.set(heads.iter().filter(|h| h.active).count());
    let head = heads.iter().find(|h| h.shown).map_or(0, |h| h.index);
    let before = m.head.replace(head);
    if before != head {
        // Each head counts its own pictures.
        m.seq.set(0);
        let _ = m.machine.set_visible(before, false);
        let _ = m.machine.set_visible(head, m.on_screen());
    }
    if active(head) {
        pump_view(app, m);
    } else {
        m.size.set((0, 0));
        m.apply_state();
    }
    let windows = m.monitors.borrow().clone();
    for w in windows.iter().filter(|w| active(w.view.head.get())) {
        pump_view(app, &w.view);
    }
}

/// Reset `seq` and `size` on a change from a known earlier run; an initial
/// same-run pump (e.g. after `restore`) keeps the restored size.
fn reset_for_run(
    seen: &Cell<Option<u64>>,
    run: u64,
    seq: &Cell<u64>,
    size: &Cell<(u32, u32)>,
) -> bool {
    let prev = seen.replace(Some(run));
    if prev == Some(run) {
        return false;
    }
    seq.set(0);
    if prev.is_some() {
        size.set((0, 0));
        return true;
    }
    false
}

fn pump_view(app: &Rc<App>, m: &Rc<HeadView>) {
    let run = m.machine.run_serial();
    if reset_for_run(&m.seq_run, run, &m.seq, &m.size) {
        *m.last.borrow_mut() = None;
        m.drawn();
    }
    let mut pixels = m.pixels.borrow_mut();
    let frame = match m.machine.take_frame(m.head.get() as usize, &mut pixels) {
        Ok(f) => f,
        Err(e) => {
            m.status.set_label(&format!("Display error: {e}"));
            m.status.set_visible(true);
            return;
        }
    };
    #[cfg(feature = "selftest")]
    if frame.is_some() && test_no_draw(m) {
        return;
    }
    if frame.is_some() && m.undrawn_since.get().is_none() {
        m.undrawn_since.set(Some(Instant::now()));
    }
    match frame {
        Some(Frame::Imported(f)) => {
            drop(pixels);
            if let Some(so) = m.scanout.borrow_mut().as_mut() {
                so.mark_dirty(&f.update.runs, f.update.resized);
            }
            *m.last.borrow_mut() = Some(f.clone());
            present_imported(app, m, &f, run);
        }
        Some(Frame::Rows(u)) => {
            // The copying fallback: rows into a full-frame buffer, then a
            // memory texture. This is the CPU path the import avoids.
            let (w, h) = (u.width as usize, u.height as usize);
            let mut full = m.fallback.borrow_mut();
            if u.resized || full.len() != w * h * 4 {
                full.clear();
                full.resize(w * h * 4, 0);
            }
            let mut at = 0;
            for &(y0, y1) in &u.runs {
                let n = (y1 - y0) as usize * w * 4;
                full[y0 as usize * w * 4..][..n].copy_from_slice(&pixels[at..at + n]);
                at += n;
                m.stats.borrow_mut().copied_rows += u64::from(y1 - y0);
            }
            drop(pixels);
            let bytes = glib::Bytes::from(&full[..]);
            let tex = gdk::MemoryTexture::new(
                w as i32,
                h as i32,
                gdk::MemoryFormat::B8g8r8x8,
                &bytes,
                w * 4,
            );
            m.set_texture(tex.upcast_ref());
            shown(m, u.width, u.height, u.seq, run);
        }
        None => {}
    }
}

/// Stand-ins for a computer that cannot draw, which CI has no GPU to be: `drop` loses every
/// picture, `give-up` also stops trying, `none` is a machine that has sent none yet.
#[cfg(feature = "selftest")]
fn test_no_draw(m: &HeadView) -> bool {
    let Ok(how) = std::env::var("ORIGAMI_TEST_NO_DRAW") else {
        return false;
    };
    if how != "none" && m.undrawn_since.get().is_none() {
        m.undrawn_since.set(Some(Instant::now()));
    }
    if how == "give-up" {
        give_up(m, "test: drawing gave up");
    }
    true
}

fn give_up(m: &HeadView, why: &str) {
    m.gave_up.set(true);
    *m.draw_error.borrow_mut() = Some(why.into());
}

/// One picture landing outside a frame wake, as a GPU copy does, and then nothing more.
#[cfg(feature = "selftest")]
pub fn test_draw_once(m: &crate::machine::MachineUi) {
    if let Some(hook) = m.hook.take() {
        m.machine.remove_frame_hook(hook);
    }
    let bytes = glib::Bytes::from_owned(vec![0x80; 64 * 64 * 4]);
    let tex = gdk::MemoryTexture::new(64, 64, gdk::MemoryFormat::B8g8r8x8, &bytes, 64 * 4);
    m.set_texture(tex.upcast_ref());
    shown(m, 64, 64, m.seq.get(), m.machine.run_serial());
}

/// Drawing gives up on a machine whose picture had been showing.
#[cfg(feature = "selftest")]
pub fn test_give_up(m: &Rc<crate::machine::MachineUi>) {
    give_up(m, "test: drawing gave up");
    // A machine event builds the card before the next refresh can.
    m.apply_state();
    crate::window::rebuild_hero(m);
}

/// Show `tex` as the picture, before the machine sends another.
pub fn restore(m: &HeadView, tex: &gtk::gdk::Texture) {
    // The copying path updates changed rows into this buffer, so it holds the whole restored picture.
    let mut down = gdk::TextureDownloader::new(tex);
    down.set_format(gdk::MemoryFormat::B8g8r8x8);
    let (bytes, stride) = down.download_bytes();
    if stride == tex.width() as usize * 4 {
        *m.fallback.borrow_mut() = bytes.to_vec();
    }
    m.set_texture(tex);
    shown(
        m,
        tex.width() as u32,
        tex.height() as u32,
        m.seq.get(),
        m.machine.run_serial(),
    );
}

fn shown(m: &HeadView, w: u32, h: u32, seq: u64, run: u64) {
    m.drawn();
    let before = m.size.replace((w, h));
    if before == (0, 0) {
        m.run.set(run);
        m.picture_appeared();
    }
    if before != (w, h) {
        m.screen.queue_allocate();
    }
    m.seq.set(seq);
    m.last_frame.set(Instant::now());
    m.stats.borrow_mut().presents += 1;
    if !m.on_screen() {
        m.stats.borrow_mut().presents_while_hidden += 1;
    }
    m.stats
        .borrow_mut()
        .first_picture
        .get_or_insert_with(Instant::now);
    m.status.set_visible(false);
}

/// Arm a timer for `run`; a pending older run's timer does not block it.
fn schedule_retry(pending: &Cell<Option<u64>>, run: u64) -> bool {
    pending.replace(Some(run)) != Some(run)
}

/// Claim `run`'s armed timer, or leave state untouched for another run's timer.
fn fire_retry(pending: &Cell<Option<u64>>, run: u64) -> bool {
    if pending.get() != Some(run) {
        return false;
    }
    pending.set(None);
    true
}

fn present_imported(app: &Rc<App>, m: &Rc<HeadView>, f: &ImportedUpdate, run: u64) {
    if run != m.machine.run_serial() {
        return;
    }
    let Some(live) = &app.dev else { return };
    if let Some(why) = &app.gpu_loss.borrow().broken {
        give_up(m, why);
        return;
    }
    let dev = live.get();
    let (w, h) = (f.update.width, f.update.height);
    let made = {
        let mut so = m.scanout.borrow_mut();
        if so.as_ref().is_none_or(|s| (s.width, s.height) != (w, h)) {
            *so = None;
            match vk::Scanout::new(&dev, w, h, 4, &app.gtk_mods.borrow()) {
                Ok(s) => {
                    eprintln!(
                        "origami-gtk: {}: scanout {w}x{h}: {}",
                        m.name, s.modifier_note
                    );
                    *so = Some(s);
                    None
                }
                Err(e) => Some(e),
            }
        } else {
            None
        }
    };
    if let Some(e) = made {
        m.status.set_label(&format!("Cannot export dma-bufs: {e}"));
        m.status.set_visible(true);
        eprintln!("origami-gtk: scanout failed: {e}");
        gpu_trouble(app, m, &format!("scanout: {e}"));
        return;
    }
    let presented = m.scanout.borrow_mut().as_mut().unwrap().present(f);
    let pending = match presented {
        Ok(r) => r,
        Err(e) => {
            eprintln!("origami-gtk: present: {e}");
            gpu_trouble(app, m, &format!("present: {e}"));
            return;
        }
    };
    let Some(p) = pending else {
        // GTK or the compositor holds every image; try again shortly. The
        // picture is in the machine's memory, so nothing is lost by waiting.
        if schedule_retry(&m.retry_run, run) {
            m.stats.borrow_mut().retries += 1;
            let (app, m) = (app.clone(), m.clone());
            glib::timeout_add_local_once(Duration::from_millis(4), move || {
                if !fire_retry(&m.retry_run, run) {
                    return;
                }
                let last = m.last.borrow().clone();
                if let Some(f) = last {
                    present_imported(&app, &m, &f, run);
                }
            });
        }
        return;
    };
    // The copy holds the frame's lease now; the producer waits for it (credit 1).
    m.last.borrow_mut().take();
    // The GPU copy is waited for on a worker thread, so the UI thread never
    // blocks on a fence.
    worker()
        .send(Job {
            pending: p,
            key: m.machine.key().into(),
            run,
            tx: app.tx.clone(),
        })
        .ok();
}

struct Job {
    pending: vk::Pending,
    key: Arc<str>,
    run: u64,
    tx: async_channel::Sender<Msg>,
}

fn worker() -> &'static std::sync::mpsc::Sender<Job> {
    static W: std::sync::OnceLock<std::sync::mpsc::Sender<Job>> = std::sync::OnceLock::new();
    W.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        std::thread::Builder::new()
            .name("gpu-copy-wait".into())
            .spawn(move || {
                for mut j in rx {
                    let r = j.pending.wait();
                    let _ =
                        j.tx.send_blocking(Msg::CopyDone(j.key, j.run, j.pending, r));
                }
            })
            .expect("spawn gpu wait thread");
        tx
    })
}

#[derive(Debug, PartialEq, Eq)]
enum CopyDecision {
    Show,
    Discard,
    Fail,
}

/// `seq` only orders pictures within one run; another run's copy is dropped (and
/// its slot freed) before any error handling, whatever its `seq`.
fn select_copy(
    copy_run: u64,
    current_run: u64,
    seq: u64,
    shown_seq: u64,
    ok: bool,
) -> CopyDecision {
    if copy_run != current_run {
        CopyDecision::Discard
    } else if !ok {
        CopyDecision::Fail
    } else if seq < shown_seq {
        CopyDecision::Discard
    } else {
        CopyDecision::Show
    }
}

/// A queued copy has finished on the GPU: show it, unless a newer picture is
/// already on screen, it belongs to another run or the images were replaced meanwhile.
pub fn copy_done(app: &Rc<App>, m: &MachineUi, run: u64, p: vk::Pending, r: Result<(), String>) {
    let of = |v: &Rc<HeadView>| {
        v.scanout
            .borrow()
            .as_ref()
            .is_some_and(|s| s.id == p.scanout)
    };
    let Some(m) = &m.views().into_iter().find(of) else {
        return;
    };
    let mut guard = m.scanout.borrow_mut();
    let Some(so) = guard.as_mut().filter(|s| s.id == p.scanout) else {
        return;
    };
    if select_copy(run, m.machine.run_serial(), p.seq, m.seq.get(), r.is_ok())
        == CopyDecision::Discard
    {
        so.discard(p.slot);
        return;
    }
    if let Err(e) = r {
        // The GPU may still be using the image; wait it out, and make every
        // image take a full copy next time.
        so.fail(p.slot);
        drop(guard);
        eprintln!("origami-gtk: gpu copy: {e}");
        gpu_trouble(app, m, &format!("copy: {e}"));
        return;
    }
    let ready = so.complete(&p);
    let (w, h) = (so.width, so.height);
    drop(guard);
    show_ready(app, m, ready, w, h, p.seq, run);
}

fn show_ready(app: &Rc<App>, m: &Rc<HeadView>, r: vk::Ready, w: u32, h: u32, seq: u64, run: u64) {
    let (free, keep) = (r.free.clone(), r.fd.clone());
    let display = m.picture.display();
    // SAFETY: the fd stays open (`keep`) until GTK drops the texture, and the
    // release function only flips a flag.
    let tex = unsafe {
        gdk::DmabufTextureBuilder::new()
            .set_display(&display)
            .set_fourcc(vk::DRM_FORMAT_XRGB8888)
            .set_modifier(r.modifier)
            .set_width(w)
            .set_height(h)
            .set_n_planes(1)
            .set_fd(0, std::os::fd::AsRawFd::as_raw_fd(&*r.fd))
            .set_stride(0, r.stride)
            .set_offset(0, r.offset)
            .build_with_release_func(move || {
                free.store(true, std::sync::atomic::Ordering::Release);
                drop(keep);
            })
    };
    match tex {
        Ok(t) => {
            m.set_texture(t.upcast_ref());
            m.shown_slot.set(Some(r.slot));
            shown(m, w, h, seq, run);
            let mut s = m.stats.borrow_mut();
            s.imported += 1;
            push_capped(&mut s.copy_us, r.gpu_time.as_micros() as u32);
        }
        Err(e) => {
            r.free.store(true, std::sync::atomic::Ordering::Release);
            m.status.set_label(&format!("GDK refused the dma-buf: {e}"));
            m.status.set_visible(true);
            eprintln!("origami-gtk: dmabuf texture: {e}");
            gpu_trouble(app, m, &format!("dmabuf texture: {e}"));
        }
    }
}

/// How often the app's GPU has been lost, and why it stopped being rebuilt.
#[derive(Default)]
pub struct GpuLoss {
    losses: origami_display::Losses,
    /// Set once the GPU is given up on: every view then shows this cause.
    pub broken: Option<String>,
}

/// The GPU lost its device or could not draw a lent picture: open a new one and reconnect. Past
/// the limit, or if none opens, the cause stays on the view.
fn gpu_trouble(app: &Rc<App>, m: &Rc<HeadView>, why: &str) {
    let Some(live) = &app.dev else { return };
    m.last.borrow_mut().take();
    let old = m.scanout.borrow_mut().take();
    // Images left on a device that was already replaced are the same loss.
    let stale = old.is_some_and(|s| !Arc::ptr_eq(s.device(), &live.get()));
    *m.draw_error.borrow_mut() = Some(why.into());
    let mut loss = app.gpu_loss.borrow_mut();
    if let Some(broken) = &loss.broken {
        give_up(m, broken);
        return;
    }
    eprintln!("origami-gtk: the view's GPU failed ({why})");
    if !stale {
        let why = if !loss.losses.note(Instant::now()) {
            Some(origami_display::Losses::gave_up(why))
        } else {
            match reopen(app) {
                Ok(dev) => {
                    live.set(dev);
                    None
                }
                Err(e) => Some(format!("{why}; the rebuild failed: {e}")),
            }
        };
        if let Some(why) = why {
            eprintln!("origami-gtk: the view stops rebuilding its GPU ({why})");
            m.status
                .set_label(&format!("The GPU cannot show the picture: {why}"));
            m.status.set_visible(true);
            give_up(m, &why);
            loss.broken = Some(why);
            return;
        }
    }
    drop(loss);
    m.machine.display_device_lost(why);
}

fn reopen(app: &App) -> Result<Arc<vk::Dev>, String> {
    let d = vk::Dev::open(app.cfg.vk_device.as_deref())?;
    if d.dev_type == ash::vk::PhysicalDeviceType::CPU || !d.dma_buf_export {
        return Err(format!("{} cannot export dma-bufs", d.describe()));
    }
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_run_seq_one_is_admitted_after_old_run_eighty_four() {
        let seq = Cell::new(0);
        let size = Cell::new((0, 0));
        let seq_run = Cell::new(None);
        reset_for_run(&seq_run, 1, &seq, &size);
        seq.set(84);
        size.set((1280, 1024));
        assert_eq!(
            select_copy(1, 1, 83, seq.get(), true),
            CopyDecision::Discard
        );
        assert_eq!(select_copy(1, 1, 84, seq.get(), true), CopyDecision::Show);

        // Switching to run 2: fresh seq 1 must be admitted before any state check.
        reset_for_run(&seq_run, 2, &seq, &size);
        assert_eq!(select_copy(2, 2, 1, seq.get(), true), CopyDecision::Show);
        assert_eq!(seq.get(), 0);
        assert_eq!(size.get(), (0, 0));
        seq.set(1);
        size.set((1280, 1024));

        // Late run 1 copies and errors are discarded before error handling.
        assert_eq!(
            select_copy(1, 2, 85, seq.get(), true),
            CopyDecision::Discard
        );
        assert_eq!(
            select_copy(1, 2, 0, seq.get(), false),
            CopyDecision::Discard
        );
        assert_eq!(seq.get(), 1);

        // Same-run error handling and ordering are unchanged.
        assert_eq!(select_copy(2, 2, 0, seq.get(), false), CopyDecision::Fail);
        assert_eq!(select_copy(2, 2, 2, seq.get(), true), CopyDecision::Show);
        seq.set(2);
        assert_eq!(select_copy(2, 2, 1, seq.get(), true), CopyDecision::Discard);

        // Initial pump after restore (take_frame -> None) keeps restored size.
        let restored_seq = Cell::new(0);
        let restored_size = Cell::new((1280, 1024));
        let restored_run = Cell::new(None);
        reset_for_run(&restored_run, 3, &restored_seq, &restored_size);
        assert_eq!(restored_size.get(), (1280, 1024));
    }

    #[test]
    fn stale_retry_timer_neither_blocks_nor_clears_new_run_retry() {
        let retry_run = Cell::new(None);
        assert!(schedule_retry(&retry_run, 1));
        // Run 2 finds every image held before run 1's delayed timer fires.
        assert!(schedule_retry(&retry_run, 2));
        assert!(!schedule_retry(&retry_run, 2));

        // Run 1's late timer neither clears nor retries run 2's armed state.
        assert!(!fire_retry(&retry_run, 1));
        assert_eq!(retry_run.get(), Some(2));

        // Run 2's own timer claims and cleans up its state, allowing a re-arm.
        assert!(fire_retry(&retry_run, 2));
        assert_eq!(retry_run.get(), None);
        assert!(schedule_retry(&retry_run, 2));
        assert!(!fire_retry(&retry_run, 1));
        assert_eq!(retry_run.get(), Some(2));
    }
}
