//! A count of how well the title's own cache write-backs (`clwb`) cover what
//! its CPU writes to graphics memory, against what write watching, the guards
//! and the descriptor heaps' takes find written (`VICTORY_CLWB_COUNT=1`; off
//! by default). It counts and nothing else: nothing the layer copies, guards
//! or asks changes.
//!
//! The runtime hooks the title's write-back loops (`victory_hle`'s
//! `clwb_count`): each pass puts its first line and its last byte into
//! [`RING`] and runs the loop as before. They are taken out here and stamped
//! on the 4 KiB pages with the frame. A page that is found written is then
//! looked up: written back this frame or the one before, or not. One written
//! back only after it was found written, within the next frame, is counted
//! as such ("late"); a page written back that nothing found written is
//! counted too. All of it per class of memory and per allocation.
//!
//! Which memory is which: [`title_memory_protection`], from the title's
//! `XMemVirtualAlloc` calls. Graphics memory is what the XMem flags say is
//! (both low bits), whatever the page protection; its kind comes from the
//! console's protection bits, of the reservation or of a commit inside it.
//! A reservation asked for no-access (the 32-bit graphics heap, 0x1 with
//! flags 0x7), whose pages come from `XMemMapPhysicalPages` (which names no
//! protection), stays "graphics, protection unknown".

use std::collections::HashMap;
use std::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use std::sync::atomic::{AtomicPtr, AtomicU32, AtomicU64};
use std::sync::{Mutex, RwLock};

/// `VICTORY_CLWB_COUNT=1`.
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_CLWB_COUNT").is_some_and(|v| v == "1"))
}

const KERNEL_PAGE: usize = 4096;
/// 4 KiB pages in a page of write watching's (64 KiB) or a guarded block.
const PARTS: usize = crate::watch::PAGE / KERNEL_PAGE;

/// How each processor reaches title memory.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Class {
    /// Graphics, 0x20000: the GPU reads it coherently with the CPU's caches.
    Onion,
    /// Graphics, 0x400.
    WriteCombined,
    /// Graphics, 0x2000 without either: cached on the CPU, GPU non-coherent.
    CachedNoncoherent,
    /// Graphics, other bits (0x801, say).
    Graphics,
    /// Graphics, reserved no-access, and no commit with a protection seen.
    GraphicsUnknown,
    /// Not graphics by its XMem flags.
    CpuOnly,
}

const CLASSES: [Class; 6] =
    [Class::CachedNoncoherent, Class::GraphicsUnknown, Class::Graphics, Class::Onion, Class::WriteCombined, Class::CpuOnly];

/// XMem flags of graphics memory (both bits).
const XMEM_GRAPHICS: u64 = 3;

/// The class of memory asked for with `protect` and XMem `flags`, inside
/// `parent` if it lies in a region known before (a commit inside a
/// reservation, which may name fewer flags).
pub(crate) fn class(protect: u32, flags: u64, parent: Option<Class>) -> Class {
    let kind = if protect & 0x2_0000 != 0 {
        Some(Class::Onion)
    } else if protect & 0x400 != 0 {
        Some(Class::WriteCombined)
    } else if protect & 0x2000 != 0 {
        Some(Class::CachedNoncoherent)
    } else {
        None
    };
    let graphics = flags & XMEM_GRAPHICS == XMEM_GRAPHICS || parent.is_some_and(|p| p != Class::CpuOnly);
    match (graphics, kind) {
        (false, _) => Class::CpuOnly,
        (true, Some(kind)) => kind,
        // A commit inside the reservation that names no kind: the reservation's.
        (true, None) if parent.is_some_and(|p| p != Class::CpuOnly && p != Class::GraphicsUnknown) => parent.unwrap_or(Class::Graphics),
        (true, None) if protect & 0xff == 0x01 || protect & 0xff == 0 => Class::GraphicsUnknown,
        (true, None) if parent == Some(Class::GraphicsUnknown) && protect & 0x7_f800 == 0 => Class::GraphicsUnknown,
        (true, None) => Class::Graphics,
    }
}

#[derive(Clone, Copy)]
struct Region {
    start: usize,
    end: usize,
    class: Class,
    /// The console protection and XMem flags asked for.
    protect: u32,
    flags: u64,
    /// The allocation it came from (start, bytes), for the line.
    origin: (usize, usize),
}

/// Says the first `most` times it is asked, counted in `said`.
fn first(said: &AtomicU64, most: u64) -> bool {
    said.fetch_add(1, Relaxed) < most
}

/// Title memory by class, in address order, none overlapping.
static REGIONS: RwLock<Vec<Region>> = RwLock::new(Vec::new());

/// Takes `[from, to)` out of `all`; `why` names it in the log, for the
/// first cuts of graphics memory.
fn cut(all: &mut Vec<Region>, from: usize, to: usize, why: &str) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    let mut kept = Vec::with_capacity(all.len() + 1);
    for r in all.drain(..) {
        if r.end <= from || r.start >= to {
            kept.push(r);
            continue;
        }
        if r.class != Class::CpuOnly && first(&SAID, 64) {
            tracing::info!(
                "clwb count: {why} [{from:#x}, {to:#x}) takes it out of {:?} memory {:#x}+{:#x} (protection {:#x}, flags {:#x}, of the allocation {:#x}+{:#x})",
                r.class,
                r.start,
                r.end - r.start,
                r.protect,
                r.flags,
                r.origin.0,
                r.origin.1
            );
        }
        if r.start < from {
            kept.push(Region { end: from, ..r });
        }
        if r.end > to {
            kept.push(Region { start: to, ..r });
        }
    }
    *all = kept;
}

/// The title asked for `[at, at + len)` with the console's protection
/// `protect` and XMem `flags` (with `VICTORY_CLWB_COUNT=1`; else nothing is
/// kept). Inside a region known before (a commit in a reservation), the
/// class of that region is what the commit does not say.
pub fn title_memory_protection(at: usize, len: usize, protect: u32, flags: u64) {
    crate::clwbtrack::allocated(at, len, protect, flags);
    crate::memclass::allocated(at, len, protect, flags);
    if !on() || at == 0 || len == 0 {
        return;
    }
    let end = at.saturating_add(len);
    let mut all = REGIONS.write().unwrap_or_else(|e| e.into_inner());
    let parent = region(&all, at).ok();
    let class = class(protect, flags, parent.map(|p| p.class));
    // A commit inside a reservation counts with the reservation's allocation.
    let origin = parent.filter(|p| end <= p.end).map_or((at, len), |p| p.origin);
    static SAID: AtomicU64 = AtomicU64::new(0);
    if first(&SAID, 256) {
        tracing::info!(
            "clwb count: {class:?} memory {at:#x}+{len:#x} ({} MB), protection {protect:#x}, flags {flags:#x}{}",
            len >> 20,
            parent.map(|p| format!(", inside {:?} memory of {:#x}+{:#x}", p.class, p.origin.0, p.origin.1)).unwrap_or_default()
        );
    }
    cut(&mut all, at, end, "asked for anew");
    let i = all.partition_point(|r| r.start < at);
    all.insert(i, Region { start: at, end, class, protect, flags, origin });
}

/// The title let go of `[at, at + len)` (`len` 0: of the allocation at `at`).
///
/// A length is a decommit (`MEM_RELEASE` takes none, and placeholders split
/// with `MEM_PRESERVE_PLACEHOLDER` are not told): the reservation, and the
/// protection asked for it, stay, and pages mapped there later are of it.
/// A release takes out the allocation at `at` as far as Windows says it
/// goes: a placeholder the title split ends where its piece does, not where
/// the reservation it was asked for ended.
pub(crate) fn freed(at: usize, len: usize) {
    crate::clwbtrack::freed(at, len);
    crate::memclass::freed(at, len);
    if !on() || len != 0 {
        return;
    }
    let end = crate::watch::allocation_end(at, at);
    if end <= at {
        return;
    }
    let mut all = REGIONS.write().unwrap_or_else(|e| e.into_inner());
    cut(&mut all, at, end, "released");
}

/// The region `at` lies in, or else where the next one begins.
fn region(all: &[Region], at: usize) -> Result<Region, usize> {
    let i = all.partition_point(|r| r.start <= at);
    match i.checked_sub(1).map(|k| all[k]) {
        Some(r) if at < r.end => Ok(r),
        _ => Err(all.get(i).map_or(usize::MAX, |r| r.start)),
    }
}

/// Where the hooked loops put their ranges: one `lock xadd` on `next` for a
/// slot, then the first line's address and the last byte's into it (the last
/// written last: a slot is whole once it is not 0). Emptied by [`drain`].
#[repr(C, align(64))]
struct Ring {
    next: AtomicU64,
    _apart: [u64; 7],
    slots: [[AtomicU64; 2]; SLOTS],
}

const SLOTS: usize = 1 << 16;

static RING: Ring = Ring {
    next: AtomicU64::new(0),
    _apart: [0; 7],
    slots: [const { [const { AtomicU64::new(0) }; 2] }; SLOTS],
};

/// For the hook: the addresses of the ring's counter and of its slots (16
/// bytes each), and the mask of a slot's number.
pub fn clwb_ring() -> (usize, usize, u32) {
    (std::ptr::from_ref(&RING.next) as usize, RING.slots.as_ptr() as usize, (SLOTS - 1) as u32)
}

/// A number per 4 KiB page of the address space, in pieces of 4 GiB made
/// when first needed and never let go.
struct Stamps([AtomicPtr<Piece>; PIECES]);

const IN_PIECE: usize = (4 << 30) / KERNEL_PAGE;
const PIECES: usize = (128 << 40) / (4 << 30);
type Piece = [AtomicU32; IN_PIECE];

impl Stamps {
    const fn new() -> Stamps {
        Stamps([const { AtomicPtr::new(std::ptr::null_mut()) }; PIECES])
    }

    /// The page's number, if its piece was made.
    fn get(&self, page: usize) -> Option<&AtomicU32> {
        let place = self.0.get(page / IN_PIECE)?;
        // SAFETY: null, or a piece made by `at`, which is never freed.
        unsafe { place.load(Acquire).as_ref() }.map(|piece| &piece[page % IN_PIECE])
    }

    /// The page's number, its piece made if need be.
    fn at(&self, page: usize) -> Option<&AtomicU32> {
        let place = self.0.get(page / IN_PIECE)?;
        let mut piece = place.load(Acquire);
        if piece.is_null() {
            let made: Box<[AtomicU32]> = (0..IN_PIECE).map(|_| AtomicU32::new(0)).collect();
            let made: Box<Piece> = made.try_into().unwrap_or_else(|_| unreachable!());
            let made = Box::into_raw(made);
            piece = match place.compare_exchange(std::ptr::null_mut(), made, std::sync::atomic::Ordering::AcqRel, Acquire) {
                Ok(_) => made,
                Err(theirs) => {
                    // SAFETY: made just now, and another thread's is there.
                    drop(unsafe { Box::from_raw(made) });
                    theirs
                }
            };
        }
        // SAFETY: made above or by another thread, never freed.
        Some(&unsafe { &*piece }[page % IN_PIECE])
    }
}

/// Of a stamp: matched with the other side's (a write-back with a finding).
const MATCHED: u32 = 1;

/// What found a page written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    /// Write watching (4 KiB pages).
    Watch = 0,
    /// The guards (64 KiB blocks, counted as blocks).
    Guard = 1,
    /// The descriptor heaps' takes (`watch::Tracked::take`), 4 KiB pages:
    /// what their mirroring reads again, whichever of the two found it.
    Heap = 2,
}

const SOURCES: usize = 3;

/// The frame a page was last written back in.
static WRITTEN_BACK: Stamps = Stamps::new();
/// The frame each source last found it written in.
static FOUND: [Stamps; SOURCES] = [Stamps::new(), Stamps::new(), Stamps::new()];

/// The frame, as stamps hold it (1 and up, 30 bits; the low bits are flags).
fn frame() -> u32 {
    ((crate::frame::current() + 1) & 0x3fff_ffff) as u32
}

/// A stamp of this frame or the one before.
fn recent(stamp: u32, now: u32) -> bool {
    stamp != 0 && (stamp >> 2) + 1 >= now
}

/// Since the last line, of an allocation (or a class): per source, what was
/// found written, of it what was written back this frame or the one before,
/// what was not, and of these what was written back within the next frame;
/// pages written back, and of them those a finding was matched with.
#[derive(Clone, Copy, Default)]
struct Tally {
    found: [u64; SOURCES],
    back: [u64; SOURCES],
    missed: [u64; SOURCES],
    late: [u64; SOURCES],
    written_back: u64,
    matched: u64,
}

impl Tally {
    fn add(&mut self, o: &Tally) {
        for s in 0..SOURCES {
            self.found[s] += o.found[s];
            self.back[s] += o.back[s];
            self.missed[s] += o.missed[s];
            self.late[s] += o.late[s];
        }
        self.written_back += o.written_back;
        self.matched += o.matched;
    }

    fn is_empty(&self) -> bool {
        self.written_back == 0 && self.found.iter().all(|&n| n == 0)
    }

    fn say(&self, frames: f64) -> String {
        let f = |n: u64| n as f64 / frames;
        let source = |s: usize, what: &str| {
            format!(
                "{what} {:.0}, {:.0} written back, {:.0} not ({:.0} late)",
                f(self.found[s]),
                f(self.back[s]),
                f(self.missed[s]),
                f(self.late[s])
            )
        };
        format!(
            "clwb wrote back {:.0} pages ({:.0} found written by none); {}; {}; {}",
            f(self.written_back),
            f(self.written_back.saturating_sub(self.matched)),
            source(Source::Watch as usize, "write watch found pages"),
            source(Source::Guard as usize, "guards found blocks"),
            source(Source::Heap as usize, "descriptor heaps took pages")
        )
    }
}

/// Key of an allocation's tally.
type Key = (usize, usize, Class, u32, u64);

fn key(r: &Region) -> Key {
    (r.origin.0, r.origin.1, r.class, r.protect, r.flags)
}

/// Tallies since the last line, by allocation.
static TALLIES: Mutex<Option<HashMap<Key, Tally>>> = Mutex::new(None);

/// Tallies of a call, merged into [`TALLIES`] at its end.
#[derive(Default)]
struct Local(Vec<(Key, Tally)>);

impl Local {
    fn of(&mut self, r: &Region) -> &mut Tally {
        let k = key(r);
        let i = match self.0.iter().position(|(have, _)| *have == k) {
            Some(i) => i,
            None => {
                self.0.push((k, Tally::default()));
                self.0.len() - 1
            }
        };
        &mut self.0[i].1
    }
}

impl Drop for Local {
    fn drop(&mut self) {
        if self.0.is_empty() {
            return;
        }
        let mut all = TALLIES.lock().unwrap_or_else(|e| e.into_inner());
        let all = all.get_or_insert_with(HashMap::new);
        for (k, t) in self.0.drain(..) {
            all.entry(k).or_default().add(&t);
        }
    }
}

/// Passes, bytes, pages written back in memory no `XMemVirtualAlloc` of the
/// title's asked for, ranges the ring lost.
static COUNTS: [AtomicU64; 4] = [const { AtomicU64::new(0) }; 4];
const PASSES: usize = 0;
const BYTES: usize = 1;
const UNKNOWN: usize = 2;
const LOST: usize = 3;

/// The ring's next slot to read, and the slots before it that were taken and
/// not written yet when it went past them.
struct Reader {
    read: u64,
    holes: Vec<u64>,
}

static READ: Mutex<Reader> = Mutex::new(Reader { read: 0, holes: Vec::new() });

/// The ring's counter as the last drain that left no hole found it, once
/// what it took out was handed on: who finds the counter there has nothing
/// to drain.
static DRAINED: AtomicU64 = AtomicU64::new(0);

/// Whether the ring holds nothing a drain has not handed on.
pub(crate) fn drained() -> bool {
    RING.next.load(Acquire) == DRAINED.load(Acquire)
}

/// The range in slot `seq`, taken out; `None` if it is not written yet.
fn take_slot(seq: u64) -> Option<(usize, usize)> {
    let slot = &RING.slots[seq as usize & (SLOTS - 1)];
    let last = slot[1].load(Acquire);
    if last == 0 {
        return None;
    }
    let first = slot[0].load(Relaxed) as usize;
    slot[0].store(0, Relaxed);
    slot[1].store(0, Release);
    Some((first, last as usize))
}

/// Takes the ring's ranges out: stamps their pages with this frame (with
/// `VICTORY_CLWB_COUNT=1`) and hands them to `crate::clwbtrack`.
///
/// A slot taken and not written yet is read again at the next drain, and
/// those after it are read now (its writer has not reached its write-back,
/// another's may be due). Ranges are lost when writers lap the reader: the
/// counter more than the ring ahead of the read, of a hole, or, after the
/// slots were read, of the oldest read (its slot may have been written
/// again). Counted, and the tracked memory marked whole.
pub(crate) fn drain() {
    if drained() {
        return;
    }
    let mut reader = READ.lock().unwrap_or_else(|e| e.into_inner());
    let r = &mut *reader;
    let end = RING.next.load(Acquire);
    let ring = SLOTS as u64;
    let mut lost = 0u64;
    let mut got: Vec<(usize, usize)> = Vec::new();
    let mut oldest = u64::MAX;
    if end.wrapping_sub(r.read) > ring {
        lost += end - r.read - ring;
        r.read = end - ring;
    }
    for hole in std::mem::take(&mut r.holes) {
        if end.wrapping_sub(hole) > ring {
            lost += 1;
            continue;
        }
        match take_slot(hole) {
            Some(range) => {
                got.push(range);
                oldest = oldest.min(hole);
            }
            None => r.holes.push(hole),
        }
    }
    while r.read < end {
        let seq = r.read;
        r.read += 1;
        match take_slot(seq) {
            Some(range) => {
                got.push(range);
                oldest = oldest.min(seq);
            }
            None => r.holes.push(seq),
        }
    }
    if oldest != u64::MAX {
        // (The slots' clearing before the look at the counter.)
        std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
        if RING.next.load(Relaxed).wrapping_sub(oldest) > ring {
            lost += 1;
        }
    }
    if lost != 0 {
        COUNTS[LOST].fetch_add(lost, Relaxed);
        crate::clwbtrack::lost(lost);
    }
    if !got.is_empty() {
        if on() {
            let now = frame();
            let regions = REGIONS.read().unwrap_or_else(|e| e.into_inner());
            let mut local = Local::default();
            for &(first, last) in &got {
                written_back(&regions, first, last, now, &mut local);
            }
        }
        crate::clwbtrack::reported(&got);
    }
    // Only now: who reads it relies on all of it being handed on.
    if r.holes.is_empty() {
        DRAINED.store(end, Release);
    }
}

/// A pass of a write-back loop from line `first` to the line of byte `last`
/// (one line at least, as the loop does).
fn written_back(regions: &[Region], first: usize, last: usize, now: u32, local: &mut Local) {
    let last = last.max(first);
    COUNTS[PASSES].fetch_add(1, Relaxed);
    COUNTS[BYTES].fetch_add(((last - first) / 64 + 1) as u64 * 64, Relaxed);
    // At most 1 GiB of a pass is looked at.
    let mut page = first / KERNEL_PAGE;
    let end = (last / KERNEL_PAGE).min(page + (1 << 18));
    while page <= end {
        match region(regions, page * KERNEL_PAGE) {
            Ok(r) => {
                let stop = end.min((r.end - 1) / KERNEL_PAGE);
                let t = local.of(&r);
                for p in page..=stop {
                    stamp_written_back(p, now, t);
                }
                page = stop + 1;
            }
            Err(next) => {
                let stop = end.min(next.saturating_sub(1) / KERNEL_PAGE);
                COUNTS[UNKNOWN].fetch_add((stop - page + 1) as u64, Relaxed);
                say_unknown(page * KERNEL_PAGE);
                page = stop + 1;
            }
        }
    }
}

fn stamp_written_back(page: usize, now: u32, t: &mut Tally) {
    let Some(back) = WRITTEN_BACK.at(page) else { return };
    if back.load(Relaxed) >> 2 == now {
        return;
    }
    back.store(now << 2, Relaxed);
    t.written_back += 1;
    // Found written already, this frame or the one before, and not written
    // back then: written back late.
    let mut matched = false;
    for s in [Source::Watch, Source::Guard, Source::Heap] {
        let Some(found) = FOUND[s as usize].get(page) else { continue };
        let was = found.load(Relaxed);
        if !recent(was, now) || was & MATCHED != 0 {
            continue;
        }
        let first = if s == Source::Guard {
            // The block is one finding: matched whole.
            let block = page / PARTS * PARTS;
            let mut first = false;
            for p in block..block + PARTS {
                if let Some(f) = FOUND[s as usize].get(p) {
                    let before = f.fetch_or(MATCHED, Relaxed);
                    first |= p == page && before & MATCHED == 0;
                }
            }
            first
        } else {
            found.fetch_or(MATCHED, Relaxed) & MATCHED == 0
        };
        if first {
            t.late[s as usize] += 1;
            matched = true;
        }
    }
    if matched {
        back.fetch_or(MATCHED, Relaxed);
        t.matched += 1;
    }
}

/// The first pages written back in memory no `XMemVirtualAlloc` of the
/// title's asked for: what Windows says of the allocation there.
fn say_unknown(at: usize) {
    use windows_sys::Win32::System::Memory::{MEMORY_BASIC_INFORMATION, VirtualQuery};
    static SAID: AtomicU64 = AtomicU64::new(0);
    if !first(&SAID, 24) {
        return;
    }
    // SAFETY: plain data filled in by the query.
    let mut m: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a valid out pointer of the right size.
    let n = unsafe { VirtualQuery(at as *const _, &mut m, size_of_val(&m)) };
    tracing::info!(
        "clwb count: a page written back in no allocation of the title's XMemVirtualAlloc: {at:#x}; Windows: {}",
        if n == 0 {
            "nothing".to_string()
        } else {
            format!(
                "allocation {:#x} (asked as {:#x}), region {:#x}+{:#x}, state {:#x}, protection {:#x}, type {:#x}",
                m.AllocationBase as usize, m.AllocationProtect, m.BaseAddress as usize, m.RegionSize, m.State, m.Protect, m.Type
            )
        }
    );
}

/// Whether `page` was written back this frame or the one before; the
/// write-back is matched with this finding.
fn was_written_back(page: usize, now: u32, t: &mut Tally) -> bool {
    let Some(back) = WRITTEN_BACK.get(page) else { return false };
    if !recent(back.load(Relaxed), now) {
        return false;
    }
    if back.fetch_or(MATCHED, Relaxed) & MATCHED == 0 {
        t.matched += 1;
    }
    true
}

/// 4 KiB pages `pages` found written by `source`, in order.
fn found_pages(source: Source, pages: impl Iterator<Item = usize>) {
    drain();
    let now = frame();
    let regions = REGIONS.read().unwrap_or_else(|e| e.into_inner());
    let mut local = Local::default();
    let mut here: Option<Region> = None;
    for p in pages {
        let at = p * KERNEL_PAGE;
        let r = match here {
            Some(r) if r.start <= at && at < r.end => r,
            _ => match region(&regions, at) {
                Ok(r) => {
                    here = Some(r);
                    r
                }
                Err(_) => continue,
            },
        };
        let t = local.of(&r);
        let s = source as usize;
        t.found[s] += 1;
        let back = was_written_back(p, now, t);
        if let Some(found) = FOUND[s].at(p) {
            found.store(now << 2 | if back { MATCHED } else { 0 }, Relaxed);
        }
        if back {
            t.back[s] += 1;
        } else {
            t.missed[s] += 1;
        }
    }
}

/// Write watching found `pages` written (64 KiB pages, a bit for each 4 KiB
/// part).
pub(crate) fn watched(pages: &[(usize, u16)]) {
    if pages.is_empty() {
        return;
    }
    found_pages(
        Source::Watch,
        pages.iter().flat_map(|&(page, parts)| (0..PARTS).filter(move |k| parts >> k & 1 != 0).map(move |k| page * PARTS + k)),
    );
}

/// A descriptor heap's take found `ranges` written (`watch::Tracked::take`).
pub(crate) fn heap_taken(ranges: &[(usize, usize)]) {
    if ranges.is_empty() {
        return;
    }
    found_pages(Source::Heap, ranges.iter().flat_map(|&(from, to)| from / KERNEL_PAGE..to.div_ceil(KERNEL_PAGE)));
}

/// A shader-visible descriptor heap placed in title memory at
/// `[at, at + len)` is tracked (`watch::track`): which memory it lies in,
/// for the first ones.
pub(crate) fn heap_tracked(at: usize, len: usize, tracked: bool) {
    static SAID: AtomicU64 = AtomicU64::new(0);
    if !on() || !first(&SAID, 32) {
        return;
    }
    let found = region(&REGIONS.read().unwrap_or_else(|e| e.into_inner()), at).ok();
    tracing::info!(
        "clwb count: a descriptor heap placed at {at:#x}+{len:#x}, {}tracked by write watch or the guards, in {}",
        if tracked { "" } else { "not " },
        found.map_or("no allocation of the title's XMemVirtualAlloc".to_string(), |r| format!(
            "{:?} memory of the allocation {:#x}+{:#x} (protection {:#x}, flags {:#x})",
            r.class, r.origin.0, r.origin.1, r.protect, r.flags
        ))
    );
}

/// The guards found the 64 KiB `blocks` written.
pub(crate) fn guarded(blocks: &[usize]) {
    if blocks.is_empty() {
        return;
    }
    drain();
    let now = frame();
    let regions = REGIONS.read().unwrap_or_else(|e| e.into_inner());
    let mut local = Local::default();
    let s = Source::Guard as usize;
    for &block in blocks {
        let Ok(r) = region(&regions, block * crate::watch::PAGE) else { continue };
        let t = local.of(&r);
        t.found[s] += 1;
        let first = block * PARTS;
        // (Every page: each write-back there is matched.)
        let back = (first..first + PARTS).fold(false, |any, p| was_written_back(p, now, t) | any);
        for p in first..first + PARTS {
            if let Some(found) = FOUND[s].at(p) {
                found.store(now << 2 | if back { MATCHED } else { 0 }, Relaxed);
            }
        }
        if back {
            t.back[s] += 1;
        } else {
            t.missed[s] += 1;
        }
    }
}

/// The line, once a second, per frame: by class, then the allocations with
/// the most pages written back or found written.
pub(crate) fn line(frames: f64) {
    crate::clwbtrack::line(frames);
    if !on() {
        return;
    }
    drain();
    // Once: what is known of graphics memory by then.
    static LISTED: std::sync::Once = std::sync::Once::new();
    LISTED.call_once(|| {
        let all = REGIONS.read().unwrap_or_else(|e| e.into_inner());
        let listed: Vec<String> = all
            .iter()
            .filter(|r| r.class != Class::CpuOnly)
            .map(|r| format!("{:?} {:#x}+{:#x} ({:#x}, flags {:#x})", r.class, r.start, r.end - r.start, r.protect, r.flags))
            .collect();
        tracing::info!("clwb count: graphics memory known at the first line: {}", listed.join(", "));
    });
    let [passes, bytes, unknown, lost] = std::array::from_fn(|i| COUNTS[i].swap(0, Relaxed) as f64 / frames);
    let tallies: Vec<(Key, Tally)> = TALLIES.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default().into_iter().collect();
    let mut classes: Vec<String> = Vec::new();
    for c in CLASSES {
        let mut t = Tally::default();
        for (_, x) in tallies.iter().filter(|(k, _)| k.2 == c) {
            t.add(x);
        }
        if !t.is_empty() {
            classes.push(format!("{c:?}: {}", t.say(frames)));
        }
    }
    let mut top: Vec<&(Key, Tally)> = tallies.iter().filter(|(_, t)| !t.is_empty()).collect();
    top.sort_unstable_by_key(|(_, t)| std::cmp::Reverse(t.written_back + t.found.iter().sum::<u64>()));
    let top: Vec<String> = top
        .iter()
        .take(5)
        .map(|((at, len, c, protect, flags), t)| format!("[{at:#x}+{} MB {c:?} ({protect:#x}, flags {flags:#x}): {}]", len >> 20, t.say(frames)))
        .collect();
    tracing::info!(
        "clwb count per frame (VICTORY_CLWB_COUNT): {passes:.0} write-back passes, {:.2} MB, {unknown:.0} pages in no XMemVirtualAlloc of the title's, \
         {lost:.0} ranges lost; written back this frame or the one before, by class: {}; by allocation: {}",
        bytes / 1e6,
        if classes.is_empty() { "nothing".to_string() } else { classes.join("; ") },
        if top.is_empty() { "nothing".to_string() } else { top.join(" ") }
    );
}
