//! Title memory tracked by the title's own cache write-backs instead of the
//! guards (`VICTORY_CLWB_TRACK=1`; off by default).
//!
//! The 32-bit graphics heap (a no-access reservation with XMem flags 0x7,
//! filled with section views) is guarded: every 64 KiB block a refresh takes
//! is made read-only, the title's first write to it faults, and the next
//! refresh copies the whole block. In the open world that is some 1,100
//! guard opens a frame and 1,400 whole blocks copied. The title writes back
//! (`clwb`) every range it wants the GPU to see, some 15,000 4 KiB pages a
//! frame, all in that heap; `victory_hle`'s `clwb_count` hooks the eight
//! loops that do it, and each pass puts its range into the ring
//! `crate::clwbcount` drains.
//!
//! With the switch the allocations named by `VICTORY_CLWB_TRACK_AT` (by
//! default the one holding 0x10210000; with `VICTORY_CLWB_TRACK_FLAGS=<n>`
//! also every no-access reservation of XMem flags n) are not guarded. A
//! range written back marks its 4 KiB pages dirty here; a refresh's asking
//! (`crate::watch::writes`) takes the dirty pages of its blocks and notes
//! them in the journal as the guards' findings are noted, but by the 4 KiB
//! part, so the copy takes those parts and not whole blocks.
//!
//! Ordering. The hook puts a range into the ring after the title's stores to
//! it (they come first in its thread, and x86 keeps stores in order) and
//! before the write-back loop, so before the title tells the GPU about the
//! bytes, which is before the submission that reads them comes to us. A
//! refresh first drains the ring into the dirty bits (`prepare`), then takes
//! the bits of its blocks and notes them with the journal held to note in;
//! an asking that finds no bits looks with the journal held to read. So a
//! report is in the bits before an asking that must see it, a bit is cleared
//! only by the asking that notes it (no other asking can come between the
//! two and be told "nothing"), and the copy reads title memory after the
//! asking: a write reported after the bits were taken sets its bit again and
//! the next asking takes it. A slot of the ring taken by a writer and not
//! written yet is kept and read again at the next drain, not skipped (its
//! writer has not reached its write-back, so its bytes are not due), and the
//! drain is published as done only after its ranges are in the bits.
//!
//! What no write-back reports: our own writes into the memory (copies back,
//! file reads, remappings) are marked here when the guards would have been
//! opened, and again until two frames later; streaming stores (non-temporal
//! with `sfence`) are not written back at all. For those
//! `VICTORY_CLWB_TRACK_SWEEP=<frames>` (60; 0 off) compares the whole
//! memory with a copy of its own every so many frames: a page that changed
//! with no report is marked dirty, and counted as a mismatch (and logged once
//! with its address) unless its report comes within the next frame. A ring
//! that lost ranges marks the whole memory dirty, as the guards would find
//! it at their first asking, and is counted.

use std::collections::HashSet;
use std::sync::atomic::Ordering::{Relaxed, SeqCst};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize};
use std::sync::{Arc, Mutex, RwLock};

const KERNEL_PAGE: usize = 4096;
const BLOCK: usize = crate::watch::PAGE;
/// 4 KiB pages in a block.
const PARTS: usize = BLOCK / KERNEL_PAGE;

/// `VICTORY_CLWB_TRACK=1`. It needs the write-back loops hooked, which it
/// has installed as `VICTORY_CLWB_COUNT=1` does.
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_CLWB_TRACK").is_some_and(|v| v == "1"))
}

/// Set once every write-back loop is hooked: without that nothing is tracked.
static HOOKED: AtomicBool = AtomicBool::new(false);

/// The runtime hooked all of the title's write-back loops.
pub fn hooked() {
    HOOKED.store(true, SeqCst);
}

fn active() -> bool {
    on() && HOOKED.load(Relaxed)
}

/// `VICTORY_CLWB_TRACK_SWEEP`: frames between sweeps (0: none).
fn sweep_every() -> u64 {
    static N: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("VICTORY_CLWB_TRACK_SWEEP").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(60))
}

fn number(v: &str) -> Option<usize> {
    let v = v.trim();
    match v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")) {
        Some(hex) => usize::from_str_radix(hex, 16).ok(),
        None => v.parse().ok(),
    }
}

/// `VICTORY_CLWB_TRACK_AT`: addresses whose allocation is tracked
/// (0x10210000, the 32-bit graphics heap, unless given; `none`: none).
fn wanted_at() -> &'static [usize] {
    static AT: std::sync::OnceLock<Vec<usize>> = std::sync::OnceLock::new();
    AT.get_or_init(|| match std::env::var("VICTORY_CLWB_TRACK_AT") {
        Ok(v) => v.split(',').filter_map(number).collect(),
        Err(_) => vec![0x1021_0000],
    })
}

/// `VICTORY_CLWB_TRACK_FLAGS`: XMem flags of no-access reservations that are
/// tracked wherever they are.
fn wanted_flags() -> Option<u64> {
    static FLAGS: std::sync::OnceLock<Option<u64>> = std::sync::OnceLock::new();
    *FLAGS.get_or_init(|| std::env::var("VICTORY_CLWB_TRACK_FLAGS").ok().and_then(|v| number(&v)).map(|n| n as u64))
}

/// A tracked allocation: a bit per 4 KiB page in each of three sets.
pub(crate) struct Region {
    start: usize,
    end: usize,
    /// Written and not taken by an asking yet.
    dirty: Box<[AtomicU64]>,
    /// Of those, the ones a write-back reported.
    reported: Box<[AtomicU64]>,
    /// Reported, or written by us, since the sweep last looked at the page.
    told: Box<[AtomicU64]>,
    sweep: Mutex<Sweep>,
}

#[derive(Default)]
struct Sweep {
    /// The memory as the last sweep read it, and which pages it could read.
    copy: Vec<u8>,
    have: Vec<u64>,
    /// Pages found changed with no report, to be looked at a frame later.
    suspects: Vec<usize>,
    /// Pages logged as mismatches.
    said: HashSet<usize>,
}

fn bits(pages: usize) -> Box<[AtomicU64]> {
    (0..pages.div_ceil(64)).map(|_| AtomicU64::new(0)).collect()
}

/// Calls `f` with each word of bits `[first, last)` and the mask of those
/// bits in it.
fn each_word(first: usize, last: usize, mut f: impl FnMut(usize, u64)) {
    let mut i = first;
    while i < last {
        let word = i / 64;
        let until = ((word + 1) * 64).min(last);
        f(word, (u64::MAX >> (64 - (until - i))) << (i % 64));
        i = until;
    }
}

/// How a page came to be marked.
#[derive(Clone, Copy, PartialEq, Eq)]
enum How {
    /// A write-back of the title's.
    Report,
    /// A write of ours, or a mapping changed.
    Ours,
    /// The sweep found it changed, or the ring lost ranges.
    Found,
}

impl Region {
    fn new(start: usize, end: usize) -> Region {
        let pages = (end - start).div_ceil(KERNEL_PAGE);
        Region { start, end, dirty: bits(pages), reported: bits(pages), told: bits(pages), sweep: Mutex::new(Sweep::default()) }
    }

    fn pages(&self) -> usize {
        (self.end - self.start).div_ceil(KERNEL_PAGE)
    }

    /// Marks the pages of `[from, to)` (cut to the region); how many were
    /// not dirty before.
    fn mark(&self, from: usize, to: usize, how: How) -> u64 {
        let (from, to) = (from.max(self.start), to.min(self.end));
        if from >= to {
            return 0;
        }
        let (first, last) = ((from - self.start) / KERNEL_PAGE, (to - self.start).div_ceil(KERNEL_PAGE));
        let mut new = 0;
        each_word(first, last, |w, mask| {
            if how != How::Found {
                self.told[w].fetch_or(mask, SeqCst);
            }
            // (Before the dirty bit: who takes that one finds this.)
            if how == How::Report {
                self.reported[w].fetch_or(mask, SeqCst);
            }
            new += u64::from((self.dirty[w].fetch_or(mask, SeqCst) & mask ^ mask).count_ones());
        });
        new
    }

    /// The page bits of blocks `[first, last)`, which lie in the region.
    fn block_pages(&self, first: usize, last: usize) -> (usize, usize) {
        let base = self.start / BLOCK;
        ((first - base) * PARTS, ((last - base) * PARTS).min(self.pages()))
    }

    /// Whether a page of blocks `[first, last)` is dirty.
    pub(crate) fn any_dirty(&self, first: usize, last: usize) -> bool {
        let (from, to) = self.block_pages(first, last);
        let mut any = false;
        each_word(from, to, |w, mask| any |= self.dirty[w].load(SeqCst) & mask != 0);
        any
    }

    /// Takes the dirty pages of blocks `[first, last)`: `(block, parts)`, a
    /// bit per 4 KiB page, in order. The caller holds the journal to note
    /// them in.
    pub(crate) fn take(&self, first: usize, last: usize, out: &mut Vec<(usize, u16)>) {
        let (from, to) = self.block_pages(first, last);
        let base = self.start / BLOCK;
        let (mut pages, mut reported) = (0u64, 0u64);
        each_word(from, to, |w, mask| {
            let taken = self.dirty[w].fetch_and(!mask, SeqCst) & mask;
            if taken == 0 {
                return;
            }
            let by_report = self.reported[w].fetch_and(!taken, SeqCst) & taken;
            pages += u64::from(taken.count_ones());
            reported += u64::from(by_report.count_ones());
            for q in 0..64 / PARTS {
                let parts = (taken >> (q * PARTS)) as u16;
                if parts != 0 {
                    out.push((base + w * (64 / PARTS) + q, parts));
                }
            }
        });
        STATS[TAKEN].fetch_add(pages, Relaxed);
        STATS[TAKEN_REPORTED].fetch_add(reported, Relaxed);
        STATS[BLOCKS].fetch_add(out.len() as u64, Relaxed);
    }
}

static REGIONS: RwLock<Vec<Arc<Region>>> = RwLock::new(Vec::new());
/// The lowest start and highest end of them, for a quick "none".
static LO: AtomicUsize = AtomicUsize::new(usize::MAX);
static HI: AtomicUsize = AtomicUsize::new(0);

fn regions() -> std::sync::RwLockReadGuard<'static, Vec<Arc<Region>>> {
    REGIONS.read().unwrap_or_else(|e| e.into_inner())
}

fn near(start: usize, end: usize) -> bool {
    active() && end > LO.load(Relaxed) && start < HI.load(Relaxed)
}

fn bounds(all: &[Arc<Region>]) {
    LO.store(all.iter().map(|r| r.start).min().unwrap_or(usize::MAX), SeqCst);
    HI.store(all.iter().map(|r| r.end).max().unwrap_or(0), SeqCst);
}

/// Whether `[start, end)` overlaps tracked memory.
pub(crate) fn overlaps(start: usize, end: usize) -> bool {
    near(start, end) && regions().iter().any(|r| r.start < end && start < r.end)
}

/// The tracked region that holds all of blocks `[start, end)` (rounded out),
/// if one does. A range that crosses a region's edge is left to the guards
/// (counted).
pub(crate) fn whole(start: usize, end: usize) -> Option<Arc<Region>> {
    find(start, end).map_err(|edge| if edge { STATS[EDGE].fetch_add(1, Relaxed); }).ok()
}

/// [`whole`], uncounted: else whether the range crosses a region's edge.
fn find(start: usize, end: usize) -> Result<Arc<Region>, bool> {
    let (from, to) = (start / BLOCK * BLOCK, end.div_ceil(BLOCK) * BLOCK);
    if !near(from, to) {
        return Err(false);
    }
    let all = regions();
    match all.iter().find(|r| r.start <= from && to <= r.end) {
        Some(r) => Ok(r.clone()),
        None => Err(all.iter().any(|r| r.start < to && from < r.end)),
    }
}

/// Whether nothing of `[start, end)`, all of it tracked, was written since
/// an asking noted it: the ring holds nothing not handed on, no write of
/// ours is landing, and no page is dirty. As the guards' bits say for blocks
/// they hold read-only (`watch::published`). Takes no lock but the regions'
/// (the callers hold a copy's): with something to drain the answer is "not
/// known", and the asking that follows drains.
pub(crate) fn clean(start: usize, end: usize) -> bool {
    let Ok(r) = find(start, end) else { return false };
    crate::clwbcount::drained() && PENDING_N.load(SeqCst) == 0 && !r.any_dirty(start / BLOCK, end.div_ceil(BLOCK))
}

/// An asking of tracked memory: whether it found nothing dirty.
pub(crate) fn asked(clean: bool) {
    STATS[if clean { ASKS_CLEAN } else { ASKS }].fetch_add(1, Relaxed);
}

/// Before an asking: what the ring holds into the bits, and our own writes
/// that may still be landing marked again.
pub(crate) fn prepare() {
    crate::clwbcount::drain();
    if PENDING_N.load(SeqCst) == 0 {
        return;
    }
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    let now = crate::frame::current();
    // (Marked once more as they go: their bytes are there by then.)
    for &(from, to, _) in pending.iter() {
        dirty_range(from, to, How::Ours);
    }
    pending.retain(|&(_, _, frame)| frame + 2 > now);
    PENDING_N.store(pending.len(), SeqCst);
}

/// Our writes into tracked memory, marked at every [`prepare`] until two
/// frames after they began: (from, to, frame).
static PENDING: Mutex<Vec<(usize, usize, u64)>> = Mutex::new(Vec::new());
static PENDING_N: AtomicUsize = AtomicUsize::new(0);

/// Marks `[from, to)` and every other address the title shows its pages at.
fn dirty_range(from: usize, to: usize, how: How) -> u64 {
    if from >= to || !near(0, usize::MAX) {
        return 0;
    }
    let all = regions();
    let mut new = 0;
    for r in all.iter().filter(|r| r.start < to && from < r.end) {
        new += r.mark(from, to, how);
    }
    // (The other views of what lies in tracked memory: a write's length may
    // be the title's, saturated.)
    let (from, to) = (from.max(LO.load(Relaxed)), to.min(HI.load(Relaxed)));
    if how != How::Found && from < to {
        for (page, others) in crate::inplace::shown_elsewhere(from / BLOCK * BLOCK, to) {
            let (a, b) = (from.max(page) - page, to.min(page + BLOCK) - page);
            for other in others {
                for r in all.iter().filter(|r| r.start <= other && other < r.end) {
                    new += r.mark(other + a, other + b, how);
                }
            }
        }
    }
    new
}

/// Ranges the title wrote back, `(first line, last byte)`, from the ring.
pub(crate) fn reported(ranges: &[(usize, usize)]) {
    if !active() {
        return;
    }
    let (lo, hi) = (LO.load(Relaxed), HI.load(Relaxed));
    let (mut n, mut pages, mut new) = (0u64, 0u64, 0u64);
    for &(first, last) in ranges {
        let end = last.max(first).saturating_add(1);
        if end <= lo || first >= hi {
            continue;
        }
        n += 1;
        pages += (end.min(hi).div_ceil(KERNEL_PAGE)).saturating_sub(first.max(lo) / KERNEL_PAGE) as u64;
        new += dirty_range(first, end, How::Report);
    }
    STATS[REPORTS].fetch_add(n, Relaxed);
    STATS[REPORT_PAGES].fetch_add(pages, Relaxed);
    STATS[REPORT_NEW].fetch_add(new, Relaxed);
}

/// The ring lost `n` ranges: all tracked memory is marked dirty, as the
/// guards would find it at their first asking.
pub(crate) fn lost(n: u64) {
    if !active() {
        return;
    }
    STATS[LOST].fetch_add(n, Relaxed);
    STATS[LOST_TIMES].fetch_add(1, Relaxed);
    for r in regions().iter() {
        r.mark(r.start, r.end, How::Found);
    }
}

/// Title memory `[at, at + len)` was written by us, or shows something else
/// now: marked dirty.
pub(crate) fn marked(at: usize, len: usize) {
    let to = at.saturating_add(len);
    if len == 0 || !near(at, to) {
        return;
    }
    STATS[MARKED].fetch_add(dirty_range(at, to, How::Ours), Relaxed);
}

/// We are about to write title memory `[at, at + len)`: marked now, and
/// again at every asking until two frames on (the bytes land after this).
pub(crate) fn writing(at: usize, len: usize) {
    let to = at.saturating_add(len);
    if len == 0 || !overlaps(at, to) {
        return;
    }
    marked(at, len);
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    pending.push((at, to, crate::frame::current()));
    PENDING_N.store(pending.len(), SeqCst);
}

/// The title asked for memory `[at, at + len)` with console protection
/// `protect` and XMem `flags`: tracked if it is a reservation wanted
/// ([`wanted_at`], [`wanted_flags`]) and no commit inside one tracked.
pub(crate) fn allocated(at: usize, len: usize, protect: u32, flags: u64) {
    if !on() || at == 0 || len == 0 {
        return;
    }
    let end = at.saturating_add(len);
    let wanted = wanted_at().iter().any(|&a| at <= a && a < end) || wanted_flags().is_some_and(|f| flags == f && protect & 0xff == 0x01);
    if !wanted {
        return;
    }
    if !at.is_multiple_of(BLOCK) {
        tracing::warn!(at = format_args!("{at:#x}"), len, "VICTORY_CLWB_TRACK: the allocation does not begin on a 64 KiB line: left to the guards");
        return;
    }
    {
        let mut all = REGIONS.write().unwrap_or_else(|e| e.into_inner());
        if all.iter().any(|r| r.start < end && at < r.end) {
            return;
        }
        all.push(Arc::new(Region::new(at, end)));
        all.sort_by_key(|r| r.start);
        bounds(&all);
    }
    // (Nothing should be guarded there yet; what is, is opened.)
    crate::watch::unguard_range(at, len);
    tracing::info!(
        at = format_args!("{at:#x}"),
        mb = len >> 20,
        protect = format_args!("{protect:#x}"),
        flags = format_args!("{flags:#x}"),
        hooked = HOOKED.load(Relaxed),
        "VICTORY_CLWB_TRACK: this memory is tracked by the title's cache write-backs, not guarded"
    );
    if sweep_every() != 0 {
        static STARTED: std::sync::Once = std::sync::Once::new();
        STARTED.call_once(|| {
            let _ = std::thread::Builder::new().name("victory-clwb-sweep".into()).spawn(sweeper);
        });
    }
}

/// The title let go of the allocation at `at` (`len` 0; a decommit keeps it).
pub(crate) fn freed(at: usize, len: usize) {
    if !on() || len != 0 {
        return;
    }
    let mut all = REGIONS.write().unwrap_or_else(|e| e.into_inner());
    let before = all.len();
    all.retain(|r| r.start != at);
    if all.len() != before {
        bounds(&all);
        tracing::info!(at = format_args!("{at:#x}"), "VICTORY_CLWB_TRACK: tracked memory released");
    }
}

/// Every [`sweep_every`] frames, a sweep of each region; a frame after one,
/// its suspects looked at.
fn sweeper() {
    let every = sweep_every();
    let mut next = crate::frame::current() + every;
    let mut judge: Option<u64> = None;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(4));
        let now = crate::frame::current();
        if judge.is_some_and(|at| now > at) {
            judge = None;
            prepare();
            for r in regions().iter() {
                judge_suspects(r);
            }
        }
        if now < next {
            continue;
        }
        next = now + every;
        let all: Vec<Arc<Region>> = regions().iter().cloned().collect();
        for r in &all {
            sweep(r);
        }
        STATS[SWEEPS].fetch_add(1, Relaxed);
        judge = Some(crate::frame::current());
    }
}

/// Compares the region with the sweep's copy of it: a page changed that was
/// not told since the last sweep is a suspect, marked dirty at once.
fn sweep(r: &Region) {
    prepare();
    let mut guard = r.sweep.lock().unwrap_or_else(|e| e.into_inner());
    let s = &mut *guard;
    let pages = r.pages();
    if s.copy.len() != pages * KERNEL_PAGE {
        s.copy = vec![0; pages * KERNEL_PAGE];
        s.have = vec![0; pages.div_ceil(64)];
    }
    let mut buf = vec![0u8; BLOCK];
    let mut compared = 0u64;
    for first in (0..pages).step_by(PARTS) {
        let n = PARTS.min(pages - first);
        let at = r.start + first * KERNEL_PAGE;
        // Told bits taken before the bytes are read: a write reported after
        // this is seen as told by the next sweep, or by the judging.
        let mut told = 0u64;
        each_word(first, first + n, |w, mask| told |= (r.told[w].fetch_and(!mask, SeqCst) & mask) >> (first % 64));
        let whole = crate::host::read_into(at as *const u8, &mut buf[..n * KERNEL_PAGE]);
        for k in 0..n {
            let page = first + k;
            let bytes = &mut buf[k * KERNEL_PAGE..(k + 1) * KERNEL_PAGE];
            if !whole && !crate::host::read_into((at + k * KERNEL_PAGE) as *const u8, bytes) {
                s.have[page / 64] &= !(1 << (page % 64));
                continue;
            }
            compared += 1;
            let held = &mut s.copy[page * KERNEL_PAGE..(page + 1) * KERNEL_PAGE];
            let had = s.have[page / 64] >> (page % 64) & 1 != 0;
            if had && *held != *bytes && told >> k & 1 == 0 {
                r.mark(r.start + page * KERNEL_PAGE, r.start + (page + 1) * KERNEL_PAGE, How::Found);
                s.suspects.push(page);
            }
            held.copy_from_slice(bytes);
            s.have[page / 64] |= 1 << (page % 64);
        }
    }
    STATS[SWEPT].fetch_add(compared, Relaxed);
    STATS[SUSPECTS].fetch_add(s.suspects.len() as u64, Relaxed);
}

/// A suspect told since the sweep was a late report; one that was not is a
/// mismatch: a page the title changed with nothing written back.
fn judge_suspects(r: &Region) {
    let mut s = r.sweep.lock().unwrap_or_else(|e| e.into_inner());
    let suspects = std::mem::take(&mut s.suspects);
    for page in suspects {
        if r.told[page / 64].load(SeqCst) >> (page % 64) & 1 != 0 {
            LATE.fetch_add(1, Relaxed);
            continue;
        }
        STATS[MISMATCHES].fetch_add(1, Relaxed);
        TOTAL_MISMATCHES.fetch_add(1, Relaxed);
        if s.said.len() < 1 << 16 && s.said.insert(page) {
            tracing::warn!(
                address = format_args!("{:#x}", r.start + page * KERNEL_PAGE),
                region = format_args!("{:#x}", r.start),
                "VICTORY_CLWB_TRACK: a page changed with no write-back of the title's reporting it (refreshed from the sweep)"
            );
        }
    }
}

/// Since the last line.
static STATS: [AtomicU64; 16] = [const { AtomicU64::new(0) }; 16];
const REPORTS: usize = 0;
const REPORT_PAGES: usize = 1;
const REPORT_NEW: usize = 2;
const TAKEN: usize = 3;
const TAKEN_REPORTED: usize = 4;
const BLOCKS: usize = 5;
const MARKED: usize = 6;
const ASKS: usize = 7;
const ASKS_CLEAN: usize = 8;
const EDGE: usize = 9;
const LOST: usize = 10;
const LOST_TIMES: usize = 11;
const SWEEPS: usize = 12;
const SWEPT: usize = 13;
const SUSPECTS: usize = 14;
const MISMATCHES: usize = 15;
static LATE: AtomicU64 = AtomicU64::new(0);
static TOTAL_MISMATCHES: AtomicU64 = AtomicU64::new(0);
static TOTAL_LOST: AtomicU64 = AtomicU64::new(0);

/// The line, once a second, per frame.
pub(crate) fn line(frames: f64) {
    if !on() {
        return;
    }
    let s: [u64; 16] = std::array::from_fn(|i| STATS[i].swap(0, Relaxed));
    let late = LATE.swap(0, Relaxed);
    let lost_total = TOTAL_LOST.fetch_add(s[LOST], Relaxed) + s[LOST];
    let f = |n: u64| n as f64 / frames;
    let tracked: Vec<String> = regions().iter().map(|r| format!("{:#x}+{} MB", r.start, (r.end - r.start) >> 20)).collect();
    tracing::info!(
        "clwb track per frame (VICTORY_CLWB_TRACK{}): {:.0} pages reported ({:.0} write-back ranges, {:.0} pages newly dirty), \
         {:.0} pages refreshed from reports of {:.0} handed to refreshes, {:.0} pages marked by our own writes, \
         {:.0} askings ({:.0} found nothing), {:.0} askings across a tracked edge left to the guards, {:.0} faults avoided (blocks taken); \
         since the last line: {} sweeps ({} pages compared, {} changed with no report then), {} sweep mismatches ({} since the start; {} reported late), \
         {} ring ranges lost ({} since the start; the memory marked whole {} times); tracked: {}",
        if HOOKED.load(Relaxed) { "" } else { ", NOT HOOKED: nothing tracked" },
        f(s[REPORT_PAGES]),
        f(s[REPORTS]),
        f(s[REPORT_NEW]),
        f(s[TAKEN_REPORTED]),
        f(s[TAKEN]),
        f(s[MARKED]),
        f(s[ASKS] + s[ASKS_CLEAN]),
        f(s[ASKS_CLEAN]),
        f(s[EDGE]),
        f(s[BLOCKS]),
        s[SWEEPS],
        s[SWEPT],
        s[SUSPECTS],
        s[MISMATCHES],
        TOTAL_MISMATCHES.load(Relaxed),
        late,
        s[LOST],
        lost_total,
        s[LOST_TIMES],
        if tracked.is_empty() { "nothing yet".to_string() } else { tracked.join(", ") }
    );
}
