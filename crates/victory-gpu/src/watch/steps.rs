//! Guarded view memory opened by the 4 KiB step (`VICTORY_GUARD_4K`; off
//! unless asked for). After PalmVI pull request #406 (`VICTORY_STEP_WATCH`),
//! fitted to `VICTORY_PORT_GUARD`'s claims and to the bits that answer for
//! clean blocks without the lock.
//!
//! Memory written through the title's physical-page views is known only to
//! the guards, 64 KiB at a time: a write of one byte had the next refresh
//! copy the whole block. In heavy scenes that was 1,536 whole blocks a
//! frame, 91 MB, of "graphics" memory, against none taken by its 4 KiB parts
//! (log foxhound-20261129-072008). With the switch a write fault on a clean
//! block that is guarded alone (no other view of its page guarded with it)
//! gives write access back to the 4 KiB step written and leaves the rest of
//! the block read-only. The next asking that finds the block makes it
//! read-only whole again and reports it written in those steps, which the
//! journal keeps by the part (`VICTORY_PAGE_PARTS`), so a refresh copies
//! the steps and not the block.
//!
//! A title that fills a block faults once a step: after [`limit`] faults of
//! one block in a frame (`VICTORY_GUARD_4K=N`, 2 to 16; 4 with `=1`) the
//! block is opened whole, as without the switch, and is opened whole at its
//! first fault for [`DENSE_FRAMES`] frames after that.
//!
//! Why nothing written is missed, and nothing half open looks clean (the
//! code is in `watch.rs`, under the block's claim): the fault sets
//! [`super::STEPPED`] and clears [`super::PUBLISHED`] before the step is
//! writable. A block with the bit is neither published ([`super::published`])
//! nor known clean to an asking (its word), so every asking reports it; the
//! one that closes it makes it read-only whole first, then clears the bit,
//! then reports the steps the fault noted, which hold every write since the
//! block was last clean (a write elsewhere in the block faults). Whatever
//! opens the block whole, forgets it, or guards another view of its page
//! with it closes its steps first. Bytes put in beside the guard
//! ([`super::put_beside`]) are not in any step: a block with those is
//! reported whole.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// `VICTORY_GUARD_4K`: 0 off; 1 on with a limit of 4 faults per block and
/// frame; 2 to 16 on with that limit.
fn setting() -> u32 {
    static SET: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *SET.get_or_init(|| {
        let set = std::env::var("VICTORY_GUARD_4K").ok().and_then(|v| v.trim().parse::<u32>().ok()).map_or(0, |n| n.min(16));
        if set != 0 {
            tracing::info!(limit = limit_of(set), "guarded view memory opens by the 4 KiB step (VICTORY_GUARD_4K)");
        }
        set
    })
}

fn limit_of(set: u32) -> u32 {
    if set <= 1 { 4 } else { set }
}

/// Whether a write fault opens a 4 KiB step (with `VICTORY_PORT_GUARD`,
/// whose claims the opening holds; the caller checks that).
pub(super) fn on() -> bool {
    #[cfg(test)]
    if ON_IN_TEST.get() {
        return true;
    }
    setting() != 0
}

#[cfg(test)]
thread_local! {
    /// [`on`], for this thread's faults.
    pub(super) static ON_IN_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Faults of one block in a frame past which it opens whole.
pub(super) fn limit() -> u32 {
    #[cfg(test)]
    if ON_IN_TEST.get() {
        return 4;
    }
    limit_of(setting())
}

/// Frames a block that went past the [`limit`] opens whole at its first
/// fault.
const DENSE_FRAMES: u64 = 8;

/// By a few bits of the block's number: the frame of its last step fault
/// and how many there were in it (`frame << 8 | count`), and the frame until
/// which it opens whole. Two blocks that share a slot are each opened whole
/// sooner: never a step too many.
const SLOTS: usize = 1 << 12;
static FAULTS: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];
static DENSE_UNTIL: [AtomicU64; SLOTS] = [const { AtomicU64::new(0) }; SLOTS];

fn slot(block: usize) -> usize {
    (block ^ block >> 12) % SLOTS
}

/// A write fault in `block` would open a step: whether it may, by the faults
/// of the block this frame (counted here) and its recent past.
pub(super) fn may_step(block: usize) -> bool {
    let frame = crate::frame::current();
    let s = slot(block);
    if DENSE_UNTIL[s].load(Relaxed) > frame {
        COUNTS[WHOLE_DENSE].fetch_add(1, Relaxed);
        return false;
    }
    let was = FAULTS[s].load(Relaxed);
    let n = if was >> 8 == frame { (was & 0xff) + 1 } else { 1 };
    FAULTS[s].store(frame << 8 | n.min(0xff), Relaxed);
    if n > u64::from(limit()) {
        DENSE_UNTIL[s].store(frame + DENSE_FRAMES, Relaxed);
        COUNTS[WHOLE_LIMIT].fetch_add(1, Relaxed);
        return false;
    }
    true
}

/// Since the last line: steps opened by a fault; faults on a step another
/// had opened; blocks opened whole past the limit, and for having gone past
/// it lately; blocks closed and reported in steps, and their steps; blocks
/// with steps reported whole (bytes put in beside the guard, or the block
/// opened whole, aliased or forgotten meanwhile).
pub(super) static COUNTS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
pub(super) const OPENED: usize = 0;
pub(super) const AGAIN: usize = 1;
pub(super) const WHOLE_LIMIT: usize = 2;
pub(super) const WHOLE_DENSE: usize = 3;
pub(super) const CLOSED: usize = 4;
pub(super) const CLOSED_STEPS: usize = 5;
pub(super) const CLOSED_WHOLE: usize = 6;
pub(super) const FORGOTTEN: usize = 7;

pub(super) fn count(what: usize, n: u64) {
    COUNTS[what].fetch_add(n, Relaxed);
}

/// The line, per frame over `frames` frames; none when off and nothing was
/// counted.
pub(super) fn line(frames: f64) {
    let c: [u64; 8] = std::array::from_fn(|i| COUNTS[i].swap(0, Relaxed));
    if !on() && c.iter().all(|&n| n == 0) {
        return;
    }
    let f = |i: usize| c[i] as f64 / frames.max(1.0);
    let faults = c[OPENED] + c[AGAIN] + c[WHOLE_LIMIT] + c[WHOLE_DENSE];
    tracing::info!(
        "guarded blocks by the 4 KiB step per frame (VICTORY_GUARD_4K, limit {} faults a block a frame): {:.0} steps opened by a \
         fault, {:.1} faults on a step already open, {:.1} blocks opened whole past the limit and {:.1} for having gone past it \
         lately; {:.0} blocks closed and reported in {:.0} steps ({:.1} MB, {:.1} steps a block, {:.2} faults a block), {:.1} \
         reported whole for bytes put beside the guard, {:.1} closed by an opening, alias or change",
        limit(),
        f(OPENED),
        f(AGAIN),
        f(WHOLE_LIMIT),
        f(WHOLE_DENSE),
        f(CLOSED),
        f(CLOSED_STEPS),
        f(CLOSED_STEPS) * 4096.0 / 1e6,
        if c[CLOSED] == 0 { 0.0 } else { c[CLOSED_STEPS] as f64 / c[CLOSED] as f64 },
        if c[CLOSED] + c[CLOSED_WHOLE] + c[FORGOTTEN] == 0 { 0.0 } else { faults as f64 / (c[CLOSED] + c[CLOSED_WHOLE] + c[FORGOTTEN]) as f64 },
        f(CLOSED_WHOLE),
        f(FORGOTTEN),
    );
}
