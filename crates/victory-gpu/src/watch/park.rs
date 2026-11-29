//! Write-watched title memory that nothing writes, left out of the
//! submissions' askings (`VICTORY_WATCH_PARK`).
//!
//! An asking's cost grows with the memory it walks, written or not: some
//! 0.45 to 1.4 ms per GiB a call, measured on several CPUs (xcl-dev/xcl
//! issue #582: 1.15 us + 0.45 ms per GiB on a 9950X; its cold-block scheme,
//! `XCL_SPARSE_COOL`, went from 1,780 to 951 MB watched and from 8.98 to
//! 7.10 ms a look on an i9-9900K). A submission here asks once about every
//! range its lists refresh ([`super::ask_once`]), several GB, sixteen times a
//! frame.
//!
//! A 64 KiB block of such a range that no asking has found written for the
//! last `N` submissions is parked: made read-only, its bit set in
//! [`PARKED`], and asked about once more after that (what was written
//! between the submission's asking and the protection is noted then). From
//! then on the askings leave it out ([`ask`]), in runs of at least
//! [`run`] blocks: a call costs some tens of microseconds whatever its
//! length, and only a long hole pays for the call it adds.
//!
//! Why no write is missed:
//! - The title's own writes fault. The handler ([`fault`]) takes the bit,
//!   sets [`WOKEN`] and gives write access back; the write then lands, and
//!   the kernel's write watch sees it too. The next asking takes the block's
//!   `WOKEN` bit and notes it written whatever the kernel says. A write the
//!   title makes before a submission has faulted before that submission's
//!   asking, so the asking includes the block again.
//! - Writes that do not fault into our handler are told first: the kernel's
//!   (file reads into title memory, [`super::kernel_writing`],
//!   [`super::writing`]), ours through the kernel (copy-back,
//!   `NtWriteVirtualMemory`), the title's own `VirtualProtect`,
//!   `VirtualAlloc` and `VirtualFree` (`victory-hle` xmem). Those blocks are
//!   unparked, noted written, and spoiled ([`SPOILED`]): never parked again
//!   (they are what the kernel and the card write; a free forgets the mark).
//! - A pass every [`SWEEP`] submissions asks about every parked run anyway:
//!   a write found there slipped past all of the above, is noted, counted
//!   in the log line, and its block unparked.
//!
//! Only private memory, committed read-write as one region, is parked
//! (views are guarded by the parent module's own scheme). Off by default.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::{Relaxed, SeqCst}};
use std::sync::Mutex;

use super::{BLOCK, Bits, WHOLE};

/// Parked: read-only by our hand, and left out of the askings.
static PARKED: Bits = Bits::new();
/// Unparked since the last asking that took the bit: noted written then.
static WOKEN: Bits = Bits::new();
/// A fault is giving write access back right now.
static WAKING: Bits = Bits::new();
/// Written by the kernel or by the runtime's own calls: never parked again
/// (until freed).
static SPOILED: Bits = Bits::new();

/// Blocks parked now (each counted when parked and when unparked).
static COUNT: AtomicUsize = AtomicUsize::new(0);
/// Whether some `WOKEN` bit may be set.
static ANY_WOKEN: AtomicBool = AtomicBool::new(false);
/// A pass is choosing and parking blocks ([`unpark`] says why).
static PASSING: AtomicBool = AtomicBool::new(false);

/// What only one pass or one unparking does at a time.
struct State {
    /// Runs parked, as parked (some of their blocks may be unparked since).
    runs: Vec<(usize, usize)>,
    /// The latest asking at each of the last submissions, oldest first.
    ring: std::collections::VecDeque<u64>,
    /// Submissions seen.
    passes: u64,
}

static STATE: Mutex<State> = Mutex::new(State { runs: Vec::new(), ring: std::collections::VecDeque::new(), passes: 0 });

/// Since the last line: blocks parked, woken by a fault, unparked by the
/// runtime's word, slipped (found written by the sweep), refused (not
/// private read-write memory, or the protection failed); KiB left out of
/// askings; kernel askings, their nanoseconds and KiB; nanoseconds of the
/// passes.
static STATS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];
const PARKED_N: usize = 0;
const WOKEN_N: usize = 1;
const HOOKED_N: usize = 2;
const SLIPPED_N: usize = 3;
const REFUSED_N: usize = 4;
const SKIPPED_KIB: usize = 5;
const ASKS: usize = 6;
const ASK_NS: usize = 7;
const ASK_KIB: usize = 8;
const PASS_NS: usize = 9;

/// A pass over the submission's ranges every this many submissions: looking
/// at each block costs, and a block parks a few frames late at worst.
const EVERY: u64 = 16;
/// Every parked run is asked about every this many submissions.
const SWEEP: u64 = 512;

/// `VICTORY_WATCH_PARK`: the submissions a block must go unwritten before it
/// is parked. Unset or `0`: off. `1`: 64 (four frames at sixteen
/// submissions a frame). Any larger number: that many.
fn idle() -> Option<usize> {
    static N: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    *N.get_or_init(|| {
        let n = match std::env::var("VICTORY_WATCH_PARK").ok()?.trim().parse::<usize>().ok()? {
            0 => return None,
            1 => 64,
            n => n,
        };
        if !super::dirty_on() || !super::once() {
            tracing::warn!("VICTORY_WATCH_PARK needs VICTORY_DIRTY_BITMAP and VICTORY_ASK_ONCE on: parking stays off");
            return None;
        }
        tracing::info!(submissions = n, run = run(), "write-watched blocks nothing writes are parked read-only and left out of askings (VICTORY_WATCH_PARK)");
        Some(n)
    })
}

/// Whether parking is on.
pub(super) fn on() -> bool {
    idle().is_some()
}

/// `VICTORY_WATCH_PARK_RUN`: the fewest blocks parked, or left out of an
/// asking, in one run (32: 2 MiB, at 0.5-1.4 ms per GiB some 1-3 us of
/// walking, against a call's 1-70 us).
fn run() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("VICTORY_WATCH_PARK_RUN").ok().and_then(|v| v.trim().parse().ok()).filter(|&n| n > 0).unwrap_or(32))
}

/// The kernel's asking about pages `[first, last)`, timed for the line.
pub(super) fn timed(first: usize, last: usize) -> Option<Vec<(usize, u16)>> {
    let started = std::time::Instant::now();
    let pages = super::kernel_written_raw(first, last);
    STATS[ASKS].fetch_add(1, Relaxed);
    STATS[ASK_NS].fetch_add(started.elapsed().as_nanos() as u64, Relaxed);
    STATS[ASK_KIB].fetch_add(((last - first) * (BLOCK >> 10)) as u64, Relaxed);
    pages
}

/// The runs of `[first, last)` whose bits are set in `bits`.
fn runs_of(bits: &Bits, first: usize, last: usize) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut open: Option<usize> = None;
    let mut block = first;
    while block < last {
        let w = block / 64;
        let until = ((w + 1) * 64).min(last);
        let word = bits.word(w);
        if word == 0 {
            if let Some(from) = open.take() {
                runs.push((from, block));
            }
        } else if word == u64::MAX {
            open.get_or_insert(block);
        } else {
            for b in block..until {
                match (word >> (b % 64) & 1 != 0, open) {
                    (true, None) => open = Some(b),
                    (false, Some(from)) => {
                        runs.push((from, b));
                        open = None;
                    }
                    _ => {}
                }
            }
        }
        block = until;
    }
    if let Some(from) = open {
        runs.push((from, last));
    }
    runs
}

/// What [`super::kernel_written`] answers with parking on: the kernel is
/// asked about `[first, last)` less the parked runs of at least [`run`]
/// blocks, and the blocks woken since are added as written whole. `None`
/// as the whole asking would fail: a piece did (then the whole range is not
/// one write-watched reservation); what the other pieces found and reset
/// is noted in the journal before that.
pub(super) fn ask(first: usize, last: usize) -> Option<Vec<(usize, u16)>> {
    let skip: Vec<(usize, usize)> = if COUNT.load(Relaxed) == 0 {
        Vec::new()
    } else {
        runs_of(&PARKED, first, last).into_iter().filter(|r| r.1 - r.0 >= run()).collect()
    };
    let mut pages: Vec<(usize, u16)> = Vec::new();
    if skip.is_empty() {
        pages = timed(first, last)?;
    } else {
        let mut failed = false;
        let mut at = first;
        for &(a, b) in skip.iter().chain(std::iter::once(&(last, last))) {
            if a > at {
                match timed(at, a) {
                    Some(found) => pages.extend(found),
                    None => failed = true,
                }
            }
            at = at.max(b);
        }
        let skipped: usize = skip.iter().map(|r| r.1 - r.0).sum();
        STATS[SKIPPED_KIB].fetch_add((skipped * (BLOCK >> 10)) as u64, Relaxed);
        if failed {
            super::note_found(&pages);
            return None;
        }
    }
    if ANY_WOKEN.load(SeqCst) {
        let woken: Vec<usize> = runs_of(&WOKEN, first, last).into_iter().flat_map(|(a, b)| a..b).filter(|&b| WOKEN.take(b)).collect();
        if !woken.is_empty() {
            for &block in &woken {
                match pages.binary_search_by_key(&block, |p| p.0) {
                    Ok(i) => pages[i].1 = WHOLE,
                    Err(i) => pages.insert(i, (block, WHOLE)),
                }
            }
        }
    }
    Some(pages)
}

/// The region `at` lies in, if private memory committed read-write: its end.
fn private_rw_end(at: usize) -> Option<usize> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, VirtualQuery};
    // SAFETY: plain data filled in by the query.
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a valid out pointer of the right size.
    let n = unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) };
    (n != 0 && info.State == MEM_COMMIT && info.Type == MEM_PRIVATE && info.Protect == PAGE_READWRITE)
        .then(|| (info.BaseAddress as usize).saturating_add(info.RegionSize))
}

/// Gives write access back to blocks `[a, b)` (taken out of [`PARKED`]),
/// in one call where it can, block by block where that fails.
fn give_back(a: usize, b: usize) {
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
    let mut old = 0;
    // SAFETY: blocks we made read-only; only their protection changes.
    if unsafe { VirtualProtect((a * BLOCK) as *const _, (b - a) * BLOCK, PAGE_READWRITE, &mut old) } != 0 {
        return;
    }
    for block in a..b {
        // SAFETY: as above (one that is gone fails, and is no more ours).
        unsafe { VirtualProtect((block * BLOCK) as *const _, BLOCK, PAGE_READWRITE, &mut old) };
    }
}

/// At each submission's asking, after it ([`super::ask_once`]): `asked` are
/// the page ranges it asked about (write-watched memory, each one
/// reservation). Every [`EVERY`]th submission parks the blocks of them no
/// asking found written in the last [`idle`] submissions.
pub(super) fn after_asking(asked: &[(usize, usize)]) {
    let Some(idle) = idle() else {
        return;
    };
    let threshold = {
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        state.passes += 1;
        state.ring.push_back(super::ASKED.load(Relaxed));
        while state.ring.len() > idle {
            state.ring.pop_front();
        }
        if state.passes % SWEEP == 0 {
            drop(state);
            sweep();
            return;
        }
        if state.passes % EVERY != 0 || state.ring.len() < idle {
            return;
        }
        state.ring[0]
    };
    let started = std::time::Instant::now();
    let _all = super::Asking::hold_all();
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    // (Before any look at `SPOILED`: see `unpark`.)
    PASSING.store(true, SeqCst);
    let fewest = run();
    let mut found: Vec<(usize, u16)> = Vec::new();
    for &(first, last) in asked {
        // The runs of blocks neither parked, spoiled, woken, nor noted
        // written by an asking since `threshold`.
        let mut runs: Vec<(usize, usize)> = Vec::new();
        let mut open: Option<usize> = None;
        let mut block = first;
        while block < last {
            let w = block / 64;
            if block % 64 == 0 && block + 64 <= last && PARKED.word(w) == u64::MAX {
                if let Some(from) = open.take() {
                    runs.push((from, block));
                }
                block += 64;
                continue;
            }
            let idle = !PARKED.any(block, block + 1)
                && !SPOILED.any(block, block + 1)
                && !WOKEN.any(block, block + 1)
                && super::NOTED.load(block) < threshold;
            match (idle, open) {
                (true, None) => open = Some(block),
                (false, Some(from)) => {
                    runs.push((from, block));
                    open = None;
                }
                _ => {}
            }
            block += 1;
        }
        if let Some(from) = open {
            runs.push((from, last));
        }
        for (mut a, b) in runs.into_iter().filter(|r| r.1 - r.0 >= fewest) {
            while b - a >= fewest {
                let Some(end) = private_rw_end(a * BLOCK) else {
                    STATS[REFUSED_N].fetch_add(1, Relaxed);
                    break;
                };
                let to = (end / BLOCK).min(b);
                if to <= a {
                    break;
                }
                if to - a >= fewest {
                    park(a, to, &mut state, &mut found);
                }
                a = to;
            }
        }
    }
    PASSING.store(false, SeqCst);
    drop(state);
    // Written between the submission's asking and the protection: noted as
    // written after that asking, so the copies take them again.
    super::note_found(&found);
    STATS[PASS_NS].fetch_add(started.elapsed().as_nanos() as u64, Relaxed);
}

/// Parks blocks `[a, b)` (private read-write memory of one region), then
/// asks about them once more; what that finds goes into `found`.
fn park(a: usize, b: usize, state: &mut State, found: &mut Vec<(usize, u16)>) {
    use windows_sys::Win32::System::Memory::{PAGE_READONLY, PAGE_READWRITE, VirtualProtect};
    // Ahead of the protection: a write that faults finds its bit.
    (a..b).for_each(|block| PARKED.set(block));
    let mut old = 0;
    // SAFETY: write-watched title memory; only its protection changes.
    let done = unsafe { VirtualProtect((a * BLOCK) as *const _, (b - a) * BLOCK, PAGE_READONLY, &mut old) } != 0;
    if !done || old != PAGE_READWRITE {
        if done {
            // SAFETY: as above, back to what it was.
            unsafe { VirtualProtect((a * BLOCK) as *const _, (b - a) * BLOCK, old, &mut old) };
        }
        (a..b).for_each(|block| PARKED.clear(block));
        STATS[REFUSED_N].fetch_add(1, Relaxed);
        return;
    }
    match super::kernel_written_raw(a, b) {
        Some(pages) => {
            found.extend(pages);
            COUNT.fetch_add(b - a, SeqCst);
            STATS[PARKED_N].fetch_add((b - a) as u64, Relaxed);
            state.runs.push((a, b));
        }
        None => {
            // Not write-watched after all: as it was.
            let taken: Vec<usize> = (a..b).filter(|&block| PARKED.take(block)).collect();
            if taken.len() == b - a {
                give_back(a, b);
            } else {
                taken.into_iter().for_each(|block| give_back(block, block + 1));
            }
            STATS[REFUSED_N].fetch_add(1, Relaxed);
        }
    }
}

/// Every parked run asked about once: what was written there was not seen
/// by the fault handler nor told. Noted, counted, and unparked.
fn sweep() {
    if COUNT.load(Relaxed) == 0 {
        return;
    }
    let started = std::time::Instant::now();
    let _all = super::Asking::hold_all();
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    let mut found: Vec<(usize, u16)> = Vec::new();
    let mut kept = Vec::new();
    for (a, b) in std::mem::take(&mut state.runs) {
        for (from, to) in runs_of(&PARKED, a, b) {
            match super::kernel_written_raw(from, to) {
                Some(pages) => {
                    for &(block, _) in &pages {
                        if PARKED.take(block) {
                            WOKEN.set(block);
                            ANY_WOKEN.store(true, SeqCst);
                            give_back(block, block + 1);
                            COUNT.fetch_sub(1, SeqCst);
                        }
                    }
                    STATS[SLIPPED_N].fetch_add(pages.len() as u64, Relaxed);
                    found.extend(pages);
                    kept.push((from, to));
                }
                None => {
                    // Gone with nobody telling: nothing of ours there now.
                    for block in from..to {
                        if PARKED.take(block) {
                            COUNT.fetch_sub(1, SeqCst);
                        }
                    }
                    STATS[SLIPPED_N].fetch_add((to - from) as u64, Relaxed);
                }
            }
        }
    }
    state.runs = kept;
    drop(state);
    super::note_found(&found);
    STATS[PASS_NS].fetch_add(started.elapsed().as_nanos() as u64, Relaxed);
}

/// A write to `at` faulted: if its block is parked, write access is given
/// back and the block noted written at the next asking. Whether the access
/// can be made again.
pub(super) fn fault(at: usize) -> bool {
    use windows_sys::Win32::System::Memory::{PAGE_READONLY, PAGE_READWRITE, VirtualProtect};
    let block = at / BLOCK;
    if COUNT.load(Relaxed) == 0 && !WAKING.any(block, block + 1) {
        return false;
    }
    if PARKED.take(block) {
        WAKING.set(block);
        // Before the block can be written.
        WOKEN.set(block);
        ANY_WOKEN.store(true, SeqCst);
        let mut old = 0;
        // SAFETY: a block we made read-only.
        let done = unsafe { VirtualProtect((block * BLOCK) as *const _, BLOCK, PAGE_READWRITE, &mut old) } != 0;
        if done && !matches!(old, PAGE_READONLY | PAGE_READWRITE) {
            // Not what we left there: other memory's, which keeps its own.
            // SAFETY: as above.
            unsafe { VirtualProtect((block * BLOCK) as *const _, BLOCK, old, &mut old) };
        }
        WAKING.clear(block);
        COUNT.fetch_sub(1, SeqCst);
        STATS[WOKEN_N].fetch_add(1, Relaxed);
        return done;
    }
    // Another thread is waking it: writable in a moment, and the access is
    // made again (a block still read-only then faults once more).
    if !WAKING.any(block, block + 1) {
        return false;
    }
    let began = std::time::Instant::now();
    while WAKING.any(block, block + 1) && began.elapsed().as_millis() < 2 {
        std::hint::spin_loop();
    }
    true
}

/// `[at, at + len)` is about to be written in a way that does not fault
/// into our handler, or to change what it is: its parked blocks are given
/// write access back and noted written at the next asking; `spoil`: and
/// never parked again (until freed).
pub(super) fn unpark(at: usize, len: usize, spoil: bool) {
    if len == 0 || !on() {
        return;
    }
    let (first, last) = (at / BLOCK, at.saturating_add(len).div_ceil(BLOCK));
    if spoil {
        (first..last).for_each(|block| SPOILED.set(block));
    }
    // A pass that has not looked at `SPOILED` yet sees the bits set above;
    // one that has holds the state, which is waited for here.
    if !PASSING.load(SeqCst) && (COUNT.load(SeqCst) == 0 || !PARKED.any(first, last)) {
        return;
    }
    let _state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    for (a, b) in runs_of(&PARKED, first, last) {
        let taken: Vec<usize> = (a..b).filter(|&block| PARKED.take(block)).collect();
        for &block in &taken {
            WOKEN.set(block);
        }
        ANY_WOKEN.store(true, SeqCst);
        if taken.len() == b - a {
            give_back(a, b);
        } else {
            taken.iter().for_each(|&block| give_back(block, block + 1));
        }
        COUNT.fetch_sub(taken.len(), SeqCst);
        STATS[HOOKED_N].fetch_add(taken.len() as u64, Relaxed);
    }
}

/// The title is about to free or decommit `[at, at + len)` (with no
/// length, the whole allocation at `at`): its parked blocks go, and so does
/// what was noted of them.
pub(super) fn freed(at: usize, len: usize) {
    if !on() {
        return;
    }
    let len = if len != 0 { len } else { super::allocation_end(at, at).saturating_sub(at) };
    unpark(at, len, false);
    let (first, last) = (at / BLOCK, at.saturating_add(len).div_ceil(BLOCK));
    SPOILED.clear_all(first, last);
}

/// The line, once a second: the write watch's askings, and with parking on
/// what it did.
pub(crate) fn line(frames: f64) {
    let s: [f64; 10] = std::array::from_fn(|i| STATS[i].swap(0, Relaxed) as f64 / frames);
    let Some(idle) = idle() else {
        if s[ASKS] > 0.0 {
            tracing::info!(
                "write watch per frame: {:.0} kernel askings over {:.0} MB, {:.2} ms (VICTORY_WATCH_PARK is off)",
                s[ASKS],
                s[ASK_KIB] / 1024.0,
                s[ASK_NS] / 1e6
            );
        }
        return;
    };
    let now = COUNT.load(Relaxed);
    tracing::info!(
        "write watch per frame: {:.0} kernel askings over {:.0} MB, {:.2} ms; {:.0} MB left out as parked (VICTORY_WATCH_PARK={idle}, runs of \
         {} blocks or more); blocks parked {:.0}, woken by a write {:.1}, unparked by the runtime {:.1}, slipped {:.2}, refused runs {:.1}; \
         {now} parked now ({:.0} MB); {:.2} ms parking and sweeping",
        s[ASKS],
        s[ASK_KIB] / 1024.0,
        s[ASK_NS] / 1e6,
        s[SKIPPED_KIB] / 1024.0,
        run(),
        s[PARKED_N],
        s[WOKEN_N],
        s[HOOKED_N],
        s[SLIPPED_N],
        s[REFUSED_N],
        (now * BLOCK) as f64 / f64::from(1 << 20),
        s[PASS_NS] / 1e6,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc, VirtualFree};

    /// A block parked read-only is left out of the asking, and a write to it
    /// faults, wakes it and is reported by the next asking as the whole block.
    #[test]
    fn a_write_to_a_parked_block_is_reported() {
        const MEM_WRITE_WATCH: u32 = 0x20_0000;
        const BLOCKS: usize = 64;
        super::super::install();
        // SAFETY: a fresh write-watched allocation, freed at the end.
        let p = unsafe { VirtualAlloc(std::ptr::null(), BLOCKS * BLOCK, MEM_RESERVE | MEM_COMMIT | MEM_WRITE_WATCH, PAGE_READWRITE) } as usize;
        assert_ne!(p, 0);
        let (first, last) = (p / BLOCK, p / BLOCK + BLOCKS);
        // SAFETY: inside the allocation.
        unsafe { ((p + 3 * BLOCK) as *mut u8).write_volatile(1) };
        let mut found = Vec::new();
        park(first, last, &mut STATE.lock().unwrap(), &mut found);
        // What was written before the protection is found by its asking.
        assert_eq!(found.iter().map(|f| f.0).collect::<Vec<_>>(), [first + 3]);
        assert_eq!(ask(first, last), Some(Vec::new()));
        // SAFETY: inside the allocation; the fault gives write access back.
        unsafe { ((p + 5 * BLOCK + 8) as *mut u8).write_volatile(2) };
        assert_eq!(ask(first, last), Some(vec![(first + 5, WHOLE)]));
        // The rest stays parked; free it as the title would.
        assert!(PARKED.any(first, first + 5) && !PARKED.any(first + 5, first + 6));
        for block in first..last {
            if PARKED.take(block) {
                COUNT.fetch_sub(1, SeqCst);
            }
        }
        // SAFETY: ours.
        unsafe { VirtualFree(p as *mut _, 0, MEM_RELEASE) };
    }
}
