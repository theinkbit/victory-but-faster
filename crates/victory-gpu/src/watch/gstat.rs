//! What the guards' changes of protection and their lock cost, counted in
//! every build, and `VICTORY_GUARD_BATCH`.
//!
//! Each `VirtualProtect` of ours on guarded memory goes through [`call`],
//! which counts it, the blocks it covered and the time it took, by what it
//! was for ([`Why`]). Waits for the guards' lock are counted by the line of
//! `watch.rs` that asked for it ([`waited_at`]), alone or shared, so the
//! frame line says who queues the title's faults behind them.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// What a change of protection was for.
#[derive(Clone, Copy)]
pub(super) enum Why {
    /// A refresh made blocks read-only.
    Guard = 0,
    /// Another view of a guarded page made read-only.
    Alias = 1,
    /// Write access given back (a fault, our own write, a change).
    Open = 2,
    /// One 4 KiB step of a block opened by a fault (`VICTORY_GUARD_4K`).
    Step = 3,
    /// A block opened in steps made read-only whole again.
    Reguard = 4,
    /// A protection that was not ours put back.
    Undo = 5,
}

const WHYS: usize = 6;
const NAMES: [&str; WHYS] = ["to guard", "for other views", "to open", "to open a 4 KiB step", "to close steps", "put back"];

/// Per [`Why`]: calls, 64 KiB blocks covered, nanoseconds.
static CALLS: [[AtomicU64; 3]; WHYS] = [const { [const { AtomicU64::new(0) }; 3] }; WHYS];

/// `VirtualProtect(at, len, protection, old)`, counted as `why`: whether it
/// succeeded.
pub(super) fn call(why: Why, at: usize, len: usize, protection: u32, old: &mut u32) -> bool {
    use windows_sys::Win32::System::Memory::VirtualProtect;
    let began = std::time::Instant::now();
    // SAFETY: the caller's: memory of the title's whose protection we keep.
    let done = unsafe { VirtualProtect(at as *const _, len, protection, old) } != 0;
    let c = &CALLS[why as usize];
    c[0].fetch_add(1, Relaxed);
    c[1].fetch_add(len.div_ceil(super::BLOCK) as u64, Relaxed);
    c[2].fetch_add(began.elapsed().as_nanos() as u64, Relaxed);
    done
}

/// Waits for the guards' lock by the line of `watch.rs` that asked: count
/// and nanoseconds, alone (`false`) and shared. Only waits are noted here,
/// each already slow, so the one lock of this costs nothing to speak of.
static SITES: Mutex<Vec<(u32, bool, u64, u64)>> = Mutex::new(Vec::new());

/// A wait for the guards' lock of `ns` nanoseconds, asked for at `at`.
pub(super) fn waited_at(at: &'static std::panic::Location<'static>, shared: bool, ns: u64) {
    let line = at.line();
    let mut sites = SITES.lock().unwrap_or_else(|e| e.into_inner());
    match sites.iter_mut().find(|s| s.0 == line && s.1 == shared) {
        Some(s) => {
            s.2 += 1;
            s.3 += ns;
        }
        None => sites.push((line, shared, 1, ns)),
    }
}

/// Whether the guards' lock is taken alone less often, with
/// `VICTORY_PORT_GUARD` (`VICTORY_GUARD_BATCH=1`; off unless asked for).
///
/// Under `VICTORY_PORT_GUARD` faults and refreshes take the lock shared, but
/// a few paths still took it alone, and one waiting to hold it alone holds
/// up every thread that comes to take it shared after it (a slim
/// reader-writer lock queues them): 204 waits a frame to hold it alone,
/// 89 ms of all threads' time, and 197 shared waits behind them, 62 ms
/// (log foxhound-20261129-072008, heavy scenes). With the switch:
///
/// - our own writes into title memory ([`super::writing`]) and the bytes
///   DirectStorage put through the runtime's views
///   ([`super::title_memory_written`]) open what is guarded of their range
///   with the lock shared and the claims of every block of the range and of
///   its pages' other views, waited for in ascending order, as a fault holds
///   them for its block ([`super::open_range_shared`]); a range of more
///   blocks than that is worth, or one a fault opened without the lock, goes
///   the old way;
/// - the bytes DirectStorage put where nothing is guarded take no lock at
///   all, as [`super::writing`] already did;
/// - a refresh that finds holes it knew of filled again notes them so under
///   the lock shared, with each block's claim held, unless one of them is
///   no view any more (that note needs the lock alone).
///
/// Off without `VICTORY_PORT_GUARD`, which the claims belong to.
pub(super) fn batch() -> bool {
    #[cfg(test)]
    if BATCH_IN_TEST.get() {
        return super::port_guard();
    }
    crate::asked_for!("VICTORY_GUARD_BATCH") && super::port_guard()
}

#[cfg(test)]
thread_local! {
    /// [`batch`], for what this thread does.
    pub(super) static BATCH_IN_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Since the last line: blocks the guards told as written (view memory,
/// which no write watch sees), whole, and in 4 KiB steps
/// (`VICTORY_GUARD_4K`) with their steps.
static FOUND: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// The guards told the blocks `written` as written, each in the parts given.
pub(super) fn found(written: &[(usize, u16)]) {
    let (mut whole, mut stepped, mut parts) = (0, 0, 0);
    for &(_, p) in written {
        if p == u16::MAX {
            whole += 1;
        } else {
            stepped += 1;
            parts += u64::from(p.count_ones());
        }
    }
    FOUND[0].fetch_add(whole, Relaxed);
    FOUND[1].fetch_add(stepped, Relaxed);
    FOUND[2].fetch_add(parts, Relaxed);
}

/// With [`batch`], since the last line: ranges opened with the lock shared,
/// the blocks they opened, and those that went the old way; refreshes that
/// noted filled holes shared.
pub(super) static BATCHED: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];

/// The line, per frame over `frames` frames: protection calls by what for,
/// the lock's waits by where, and [`batch`]'s counts.
pub(super) fn line(frames: f64) {
    let frames = frames.max(1.0);
    let calls: [[u64; 3]; WHYS] = std::array::from_fn(|w| std::array::from_fn(|i| CALLS[w][i].swap(0, Relaxed)));
    let mut sites = std::mem::take(&mut *SITES.lock().unwrap_or_else(|e| e.into_inner()));
    let batched: [u64; 4] = std::array::from_fn(|i| BATCHED[i].swap(0, Relaxed));
    let found: [f64; 3] = std::array::from_fn(|i| FOUND[i].swap(0, Relaxed) as f64 / frames);
    if found.iter().any(|&n| n != 0.0) {
        tracing::info!(
            "blocks the guards told as written per frame: {:.0} whole ({:.1} MB), {:.0} in 4 KiB steps (VICTORY_GUARD_4K): {:.1} MB \
             of their {:.1} MB, {:.1} steps a block",
            found[0],
            found[0] * super::BLOCK as f64 / 1e6,
            found[1],
            found[2] * super::KERNEL_PAGE as f64 / 1e6,
            found[1] * super::BLOCK as f64 / 1e6,
            if found[1] == 0.0 { 0.0 } else { found[2] / found[1] },
        );
    }
    if calls.iter().all(|c| c[0] == 0) && sites.is_empty() {
        return;
    }
    let (n, ns): (u64, u64) = calls.iter().fold((0, 0), |(n, ns), c| (n + c[0], ns + c[2]));
    let each: Vec<String> = calls
        .iter()
        .zip(NAMES)
        .filter(|(c, _)| c[0] != 0)
        .map(|(c, name)| {
            format!("{:.0} {name} ({:.0} blocks, {:.2} ms)", c[0] as f64 / frames, c[1] as f64 / frames, c[2] as f64 / 1e6 / frames)
        })
        .collect();
    sites.sort_unstable_by_key(|s| std::cmp::Reverse(s.3));
    let at: Vec<String> = sites
        .iter()
        .take(6)
        .map(|s| {
            format!(
                "watch.rs:{} {} {:.1} waits {:.2} ms",
                s.0,
                if s.1 { "shared" } else { "alone" },
                s.2 as f64 / frames,
                s.3 as f64 / 1e6 / frames
            )
        })
        .collect();
    tracing::info!(
        "guards' protection calls per frame: {:.0} in {:.2} ms (all threads; {:.2} us each): {}; waits for the guards' lock by \
         where it was asked for, the longest first: {}; VICTORY_GUARD_BATCH is {}: {:.1} ranges opened with the lock shared \
         ({:.1} blocks), {:.1} the old way, {:.1} filled holes noted shared",
        n as f64 / frames,
        ns as f64 / 1e6 / frames,
        if n == 0 { 0.0 } else { ns as f64 / 1e3 / n as f64 },
        if each.is_empty() { "none".to_string() } else { each.join(", ") },
        if at.is_empty() { "none".to_string() } else { at.join(", ") },
        if batch() { "on" } else { "off" },
        batched[0] as f64 / frames,
        batched[1] as f64 / frames,
        batched[2] as f64 / frames,
        batched[3] as f64 / frames,
    );
}
