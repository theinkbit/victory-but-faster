//! Renderer port #2: the title's writes of descriptor records into its
//! shader-visible view heap say which slots they wrote, in place of the
//! per-frame look at every changed heap page (`VICTORY_PORT_DESCRIPTORS=1`,
//! off by default; read in [`on`]).
//!
//! Ported from Project Neptune VI v1.0.2 (`port_descriptors.rs`,
//! GPL-3.0-or-later), its `VICTORY_PORT_COPIES` too (the frame allocator's
//! table copies, found here by shape: `victory-loader`'s `descriptor_sites`).
//!
//! What the title does (game_scarlett_master.exe; `victory-loader`'s
//! `descriptor_sites` has the code): its placed shader-visible view heap is
//! the memory of its frame allocator (image +0x4d9f400), which hands out the
//! draws' and dispatches' descriptor tables among much else. The tables are
//! filled one 32-byte record at a time by six stores in two functions
//! (+0x4d9efd0, +0x4eec8e0); views made by our calls (`Create*View`,
//! `CopyDescriptors*`) are mirrored where they are made (`descriptor::mirror`).
//! What the layer does without the port: the write watch's changed 64 KiB
//! pages of the heap, every slot on them read and compared with the one last
//! seen (464.7 pages, 623,317 slots, 25.7 ms a frame in the open world).
//!
//! With it: the six stores are patched at load to set a byte per slot and per
//! 128 slots in maps of ours ([`MARKS`]); our own mirroring, the title's
//! imported `memcpy` and `memmove` into the heap, its table copies
//! (`VICTORY_PORT_COPIES=1`, [`title_copy_hook`]) and the layer's own writes
//! of the heap's memory (copies of its lists done here, placed resources
//! made ready, what the card wrote landed: [`wrote`]) mark too; `descriptor::sync_heaps`
//! takes the marked slots ([`take`]) in place of the changed pages, and
//! compares and makes only those, as before.
//!
//! Correctness first, the fallback: some of the pages the write watch says
//! were written ([`check_budget`] a frame, asked every [`check_every`]
//! frames; `VICTORY_PORT_DESCRIPTORS_CHECK=all VICTORY_PORT_DESCRIPTORS_EVERY=1`:
//! all of them at every round) are looked at whole, as before; a slot found
//! there with a new view record that no mark told of is made then (so it is
//! right from then on) and counted, with the place in the title's code that
//! last faulted on its 64 KiB block when the guards saw one ([`faulted`]): a
//! writer the patches miss shows in the log as a warning. Neptune's runs found
//! 110-250 such records a frame on 16 pages (its run pop-1): until the
//! fallback comes round to their page, those slots show an older view.
//!
//! Assumption (Neptune's): a slot whose view record the title overwrote with
//! other data (not a view) and no mark told of keeps its old view on the host
//! until the fallback looks at its page; nothing reads such a slot as a
//! descriptor.

use std::sync::atomic::{
    AtomicPtr, AtomicU8, AtomicU64, AtomicUsize,
    Ordering::{AcqRel, Acquire, Relaxed, Release},
};

/// Whether renderer port #2 is on (`VICTORY_PORT_DESCRIPTORS=1`).
pub fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("VICTORY_PORT_DESCRIPTORS").is_ok_and(|v| v.trim() == "1"))
}

/// What the patched stores read (`victory_loader::descriptor_sites`,
/// `MARKS_LEN` bytes): the heap's first byte, its length (0: none), the map
/// of slots, the map of chunks of [`CHUNK`] slots.
#[repr(C)]
pub struct Marks {
    start: AtomicU64,
    len: AtomicU64,
    slots: AtomicPtr<AtomicU8>,
    chunks: AtomicPtr<AtomicU8>,
}

const _: () = assert!(size_of::<Marks>() == 32);

pub static MARKS: Marks = Marks {
    start: AtomicU64::new(0),
    len: AtomicU64::new(0),
    slots: AtomicPtr::new(std::ptr::null_mut()),
    chunks: AtomicPtr::new(std::ptr::null_mut()),
};

/// Slots a byte of the map of chunks stands for (4 KiB of records).
const CHUNK: usize = 128;

/// Where the stores' cells are, for `descriptor_sites::apply`.
pub fn marks_address() -> usize {
    std::ptr::from_ref(&MARKS) as usize
}

/// The title's image (base, size) and how many of its stores were patched.
static IMAGE: [AtomicUsize; 3] = [const { AtomicUsize::new(0) }; 3];

/// Told by the launcher: `patched` of the title's record stores in the image
/// at `base` (`size` bytes) mark their slots.
pub fn hooked(base: usize, size: usize, patched: usize) {
    IMAGE[0].store(base, Relaxed);
    IMAGE[1].store(size, Relaxed);
    IMAGE[2].store(patched, Relaxed);
}

/// Whether [`take`] stands for the heap's changed pages: the switch is on and
/// the stores were patched.
fn working() -> bool {
    on() && IMAGE[2].load(Relaxed) > 0
}

/// The heap whose slots are marked: its slots, and the places in the title's
/// code that last faulted on each of its 64 KiB blocks.
struct Adopted {
    start: u64,
    count: usize,
    slots: &'static [AtomicU8],
    chunks: &'static [AtomicU8],
    writers: &'static [AtomicUsize],
}

static ADOPTED: std::sync::RwLock<Option<Adopted>> = std::sync::RwLock::new(None);

/// A placed, guarded shader-visible view heap of `count` records at `start`:
/// the first such is the one whose slots are marked. Whether it is.
pub(crate) fn adopt(start: u64, count: u32) -> bool {
    working() && adopt_now(start, count)
}

fn adopt_now(start: u64, count: u32) -> bool {
    let mut adopted = ADOPTED.write().unwrap_or_else(|e| e.into_inner());
    if adopted.is_some() {
        tracing::info!(start = format_args!("{start:#x}"), count, "renderer port 2: another placed view heap, looked at by its pages as before");
        return false;
    }
    let count = count as usize;
    let leak = |n: usize| -> &'static [AtomicU8] { Box::leak((0..n).map(|_| AtomicU8::new(0)).collect()) };
    // (Never freed: a store of the title's may be marking while the heap
    // goes; a few MB at most.)
    let slots = leak(count);
    let chunks = leak(count.div_ceil(CHUNK));
    let writers: &'static [AtomicUsize] =
        Box::leak((0..(count * 32).div_ceil(crate::watch::PAGE)).map(|_| AtomicUsize::new(0)).collect());
    MARKS.slots.store(slots.as_ptr().cast_mut(), Release);
    MARKS.chunks.store(chunks.as_ptr().cast_mut(), Release);
    MARKS.start.store(start, Release);
    // Last: a store that sees a length sees the rest.
    MARKS.len.store(count as u64 * 32, Release);
    *adopted = Some(Adopted { start, count, slots, chunks, writers });
    tracing::info!(
        start = format_args!("{start:#x}"),
        count,
        stores = IMAGE[2].load(Relaxed),
        "renderer port 2: the title's view heap's slots are told by its record stores and our calls, not looked for on its pages (VICTORY_PORT_DESCRIPTORS)"
    );
    true
}

/// The heap at `start` goes: nothing more is marked for it.
pub(crate) fn let_go(start: u64) {
    if MARKS.len.load(Relaxed) == 0 {
        return;
    }
    let mut adopted = ADOPTED.write().unwrap_or_else(|e| e.into_inner());
    if adopted.as_ref().is_some_and(|a| a.start == start) {
        MARKS.len.store(0, Release);
        *adopted = None;
        tracing::info!(start = format_args!("{start:#x}"), "renderer port 2: the marked view heap went");
    }
}

/// Whether the heap at `start` is the one whose slots are marked.
pub(crate) fn adopted(start: u64) -> bool {
    MARKS.len.load(Relaxed) != 0 && ADOPTED.read().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|a| a.start == start)
}

/// Marks slot `slot` of the marked heap (in it: checked by the caller).
#[inline]
fn mark_slot(slot: usize) {
    // SAFETY: the maps are leaked, as long as the length says.
    unsafe {
        (*MARKS.slots.load(Relaxed).add(slot)).store(1, Release);
        (*MARKS.chunks.load(Relaxed).add(slot / CHUNK)).store(1, Release);
    }
}

/// Marks the slot at `handle` (a record our own calls wrote), if it is in the
/// marked heap.
#[inline]
pub(crate) fn mark(handle: u64) {
    let len = MARKS.len.load(Acquire);
    if len == 0 {
        return;
    }
    let at = handle.wrapping_sub(MARKS.start.load(Relaxed));
    if at < len {
        mark_slot((at / 32) as usize);
        MARKED_BY_US.fetch_add(1, Relaxed);
    }
}

/// Whether slot `index`'s mark is set (told, not yet taken).
fn marked(a: &Adopted, index: u32) -> bool {
    a.slots.get(index as usize).is_some_and(|s| s.load(Acquire) != 0)
}

/// The marked slots of the heap at `start`, each mark cleared, as runs of
/// slots `(first, count)`; `None` if it is not the marked heap.
pub(crate) fn take(start: u64) -> Option<Vec<(u32, u32)>> {
    let began = std::time::Instant::now();
    let adopted = ADOPTED.read().unwrap_or_else(|e| e.into_inner());
    let a = adopted.as_ref().filter(|a| a.start == start)?;
    let mut runs: Vec<(u32, u32)> = Vec::new();
    let mut n = 0u64;
    for (c, chunk) in a.chunks.iter().enumerate() {
        if chunk.load(Relaxed) == 0 {
            continue;
        }
        // Cleared before its slots are read: a mark set meanwhile sets it again.
        chunk.swap(0, AcqRel);
        let first = c * CHUNK;
        for (i, slot) in a.slots[first..(first + CHUNK).min(a.count)].iter().enumerate() {
            if slot.load(Relaxed) == 0 || slot.swap(0, AcqRel) == 0 {
                continue;
            }
            let index = (first + i) as u32;
            n += 1;
            match runs.last_mut() {
                Some((at, len)) if *at + *len == index => *len += 1,
                _ => runs.push((index, 1)),
            }
        }
    }
    TAKEN[0].fetch_add(n, Relaxed);
    TAKEN[1].fetch_add(runs.len() as u64, Relaxed);
    TAKEN[2].fetch_add(began.elapsed().as_nanos() as u64, Relaxed);
    Some(runs)
}

/// A write fault of the title's at `at` (from its instruction at `rip`), if
/// in the marked heap: who wrote its block last, for [`missed`].
pub(crate) fn faulted(at: usize, rip: usize) {
    if MARKS.len.load(Relaxed) == 0 {
        return;
    }
    let Ok(adopted) = ADOPTED.try_read() else { return };
    if let Some(a) = adopted.as_ref() {
        let off = (at as u64).wrapping_sub(a.start);
        if let Some(w) = a.writers.get((off / crate::watch::PAGE as u64) as usize) {
            w.store(rip, Relaxed);
        }
    }
}

/// Frames between askings of the write watch for the fallback
/// (`VICTORY_PORT_DESCRIPTORS_EVERY=<frames>`, 8 if not given).
fn check_every() -> u64 {
    static N: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *N.get_or_init(|| every_of(std::env::var("VICTORY_PORT_DESCRIPTORS_EVERY").ok().as_deref()))
}

/// Pages the fallback looks at a frame (`VICTORY_PORT_DESCRIPTORS_CHECK=<pages>`,
/// 16 if not given; `all`: every written page; 0: none).
fn check_budget() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| budget_of(std::env::var("VICTORY_PORT_DESCRIPTORS_CHECK").ok().as_deref()))
}

/// What `VICTORY_PORT_DESCRIPTORS_CHECK` says: 16 pages a frame unless told
/// otherwise; `all` (with `VICTORY_PORT_DESCRIPTORS_EVERY=1`): every page the
/// write watch says was written, at every round, as the layer looked before
/// the port, so that a test run proves the marks complete (and costs what the
/// layer cost before).
fn budget_of(spec: Option<&str>) -> usize {
    match spec.map(str::trim) {
        None => 16,
        Some("all") => usize::MAX,
        Some(v) => v.parse().unwrap_or(16),
    }
}

/// What `VICTORY_PORT_DESCRIPTORS_EVERY` says (unset: 8).
fn every_of(spec: Option<&str>) -> u64 {
    spec.and_then(|v| v.trim().parse().ok()).unwrap_or(8u64).max(1)
}

/// The fallback's pages: those the watch said were written, not looked at
/// yet; the frame it last asked in, the frame it last looked in, and the page
/// it goes on from (round the heap).
struct Fallback {
    pages: std::collections::BTreeSet<usize>,
    asked: u64,
    looked: u64,
    next: usize,
}

static FALLBACK: std::sync::Mutex<Fallback> =
    std::sync::Mutex::new(Fallback { pages: std::collections::BTreeSet::new(), asked: 0, looked: 0, next: 0 });

/// Whether the fallback is whole: every written page, at every round.
fn whole() -> bool {
    check_budget() == usize::MAX && check_every() == 1
}

/// Whether to ask the write watch of the marked heap now (whole: at every
/// round; else once in [`check_every`] frames).
pub(crate) fn ask_due(frame: u64) -> bool {
    if whole() {
        return true;
    }
    let mut f = FALLBACK.lock().unwrap_or_else(|e| e.into_inner());
    if check_budget() == 0 || f.asked != 0 && frame < f.asked + check_every() {
        return false;
    }
    f.asked = frame.max(1);
    true
}

/// What the watch said was written (byte ranges), for later.
pub(crate) fn asked(ranges: &[(usize, usize)]) {
    let mut f = FALLBACK.lock().unwrap_or_else(|e| e.into_inner());
    for &(from, to) in ranges {
        let mut page = from & !(crate::watch::PAGE - 1);
        while page < to {
            f.pages.insert(page);
            page += crate::watch::PAGE;
        }
    }
}

/// The pages to look at whole now (whole: all those asked of, at every
/// round; else up to the budget once a frame).
pub(crate) fn to_check(frame: u64) -> Vec<usize> {
    let mut f = FALLBACK.lock().unwrap_or_else(|e| e.into_inner());
    if whole() {
        let out: Vec<usize> = std::mem::take(&mut f.pages).into_iter().collect();
        CHECKED[0].fetch_add(out.len() as u64, Relaxed);
        return out;
    }
    if f.looked == frame {
        return Vec::new();
    }
    f.looked = frame;
    let mut out = Vec::new();
    while out.len() < check_budget() {
        let from = f.next;
        let Some(&page) = f.pages.range(from..).next().or_else(|| f.pages.iter().next()) else {
            break;
        };
        f.pages.remove(&page);
        f.next = page + crate::watch::PAGE;
        out.push(page);
    }
    CHECKED[0].fetch_add(out.len() as u64, Relaxed);
    out
}

/// The fallback found slot `index` (at `handle`) with a new record: a view
/// record that no mark told of is counted and said. `tabled`: a draw read it
/// through a table lately.
pub(crate) fn missed(index: u32, handle: u64, view: bool, tabled: bool) {
    if !view {
        CHECKED[2].fetch_add(1, Relaxed);
        return;
    }
    let adopted = ADOPTED.read().unwrap_or_else(|e| e.into_inner());
    let Some(a) = adopted.as_ref() else { return };
    if marked(a, index) {
        // Told, not taken yet.
        CHECKED[3].fetch_add(1, Relaxed);
        return;
    }
    CHECKED[5].fetch_add(u64::from(tabled), Relaxed);
    let n = CHECKED[1].fetch_add(1, Relaxed);
    MISSED_ALL.fetch_add(1, Relaxed);
    let rip = a.writers.get((handle.wrapping_sub(a.start) / crate::watch::PAGE as u64) as usize).map_or(0, |w| w.load(Relaxed));
    let (base, size) = (IMAGE[0].load(Relaxed), IMAGE[1].load(Relaxed));
    let writer = if rip >= base && rip < base + size {
        format!("title+{:#x}", rip - base)
    } else if rip != 0 {
        format!("{rip:#x} (not the title's)")
    } else {
        "not known (no fault on its block)".into()
    };
    {
        let mut by = WRITERS.lock().unwrap_or_else(|e| e.into_inner());
        *by.entry(writer.clone()).or_default() += 1;
    }
    if n < 20 || n.is_power_of_two() {
        tracing::warn!(
            slot = index,
            handle = format_args!("{handle:#x}"),
            %writer,
            "renderer port 2: a view record in the title's heap that no store told of (found by the fallback; made now)"
        );
    }
}

/// The runtime's `memcpy` and `memmove` behind ours ([`import`]).
static REAL: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

/// Since the last line: the title's copies into the marked heap, records they marked.
static COPIES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// What the title's import of `name`, bound to `address`, is bound to: with
/// the switch, its `memcpy` and `memmove` mark the view records they copy into
/// the heap (Neptune's run port2-2: ~250 view records a frame the six stores
/// had not told of, the runtime's `memcpy` among the last writers of their
/// blocks).
pub fn import(name: &str, address: usize) -> usize {
    let (which, ours) = match name {
        "memcpy" => (0, copy as *const () as usize),
        "memmove" => (1, shift as *const () as usize),
        _ => return address,
    };
    if !on() {
        return address;
    }
    REAL[which].store(address, Relaxed);
    ours
}

type Copy = unsafe extern "system-unwind" fn(*mut u8, *const u8, usize) -> *mut u8;

unsafe extern "system-unwind" fn copy(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
    // SAFETY: the title's copy, by the function it asked for.
    unsafe { copied(to, from, n, REAL[0].load(Relaxed)) }
}

unsafe extern "system-unwind" fn shift(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
    // SAFETY: as above.
    unsafe { copied(to, from, n, REAL[1].load(Relaxed)) }
}

/// # Safety
/// `real` copies as `memcpy` does; the rest are the title's.
#[inline]
unsafe fn copied(to: *mut u8, from: *const u8, n: usize, real: usize) -> *mut u8 {
    // SAFETY: the function bound before the title ran.
    let real: Copy = unsafe { std::mem::transmute(real) };
    // SAFETY: by the caller.
    let out = unsafe { real(to, from, n) };
    let len = MARKS.len.load(Acquire);
    if len != 0 && n >= 4 {
        let start = MARKS.start.load(Relaxed);
        let (lo, hi) = ((to as u64).max(start), (to as u64).saturating_add(n as u64).min(start + len));
        if lo < hi {
            COPIES[0].fetch_add(1, Relaxed);
            // Each slot the copy wrote a byte of that holds a view's record
            // now (a copy of a record's tail alone changes it too).
            let mut slot = (lo - start) / 32;
            let mut marked = 0;
            while start + slot * 32 < hi && start + slot * 32 + 4 <= start + len {
                // SAFETY: inside the heap (title memory, readable while it
                // is marked), the slot's first word.
                if unsafe { ((start + slot * 32) as *const u32).read_unaligned() } == crate::descriptor::VIEW_TAG {
                    mark_slot(slot as usize);
                    marked += 1;
                }
                slot += 1;
            }
            COPIES[1].fetch_add(marked, Relaxed);
        }
    }
    out
}

/// The title's own `memcpy`, whose calls in the frame allocator's table
/// copies go to [`title_copy`] (`victory_loader::descriptor_sites::apply_copies`).
static TITLE_MEMCPY: AtomicUsize = AtomicUsize::new(0);

/// Since the last line: the title's table copies into the marked heap through
/// its own `memcpy`, and the slots they marked.
static TITLE_COPIES: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Whether the frame allocator's table copies are to be hooked too
/// (`VICTORY_PORT_COPIES=1`, with the switch; off by default).
pub fn copies_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| on() && std::env::var("VICTORY_PORT_COPIES").is_ok_and(|v| v.trim() == "1"))
}

/// Told by the launcher: `n` of the table copies mark their slots.
pub fn copies_hooked(n: usize) {
    IMAGE_COPIES.store(n, Relaxed);
}

static IMAGE_COPIES: AtomicUsize = AtomicUsize::new(0);

/// The function the title's patched `memcpy` calls go to, with the title's
/// `memcpy` at `real` behind it.
pub fn title_copy_hook(real: usize) -> usize {
    TITLE_MEMCPY.store(real, Relaxed);
    title_copy as *const () as usize
}

/// The title's copy of a descriptor table by its own `memcpy`: done by it,
/// then every slot of the marked heap the copy wrote a byte of is marked,
/// view record or not (a slot made null by a copy is made again too).
unsafe extern "system-unwind" fn title_copy(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
    // SAFETY: the title's `memcpy`, noted before the title ran.
    let real: Copy = unsafe { std::mem::transmute(TITLE_MEMCPY.load(Relaxed)) };
    // SAFETY: the title's copy, by the function it asked for.
    let out = unsafe { real(to, from, n) };
    let marked = mark_range(to as u64, n as u64);
    if marked > 0 {
        TITLE_COPIES[0].fetch_add(1, Relaxed);
        TITLE_COPIES[1].fetch_add(marked, Relaxed);
    }
    out
}

/// Marks every slot of the marked heap with a byte in `[to, to + n)`: how many.
fn mark_range(to: u64, n: u64) -> u64 {
    let len = MARKS.len.load(Acquire);
    if len == 0 || n == 0 {
        return 0;
    }
    let start = MARKS.start.load(Relaxed);
    let (lo, hi) = (to.max(start), to.saturating_add(n).min(start + len));
    if lo >= hi {
        return 0;
    }
    let (first, last) = ((lo - start) / 32, (hi - 1 - start) / 32);
    for slot in first..=last {
        mark_slot(slot as usize);
    }
    last - first + 1
}

/// What the layer itself wrote of the title's memory, for [`wrote`].
#[derive(Clone, Copy)]
pub(crate) enum Wrote {
    /// A copy of a list's done here (`CopyBufferRegion` and the like).
    Copy,
    /// A placed resource's bytes made ready for a submission.
    Placed,
    /// What the card wrote, landed in the title's memory.
    Landed,
}

/// The layer wrote `[at, at + len)` of the title's memory: the slots of the
/// marked heap in it are marked (with the switch off, or outside the heap,
/// nothing is done). The fallback found view records no store told of, and
/// no fault on their blocks: these writes are no faults.
#[inline]
pub(crate) fn wrote(at: usize, len: usize, what: Wrote) {
    if MARKS.len.load(Relaxed) == 0 {
        return;
    }
    if matches!(what, Wrote::Landed) && landed_exact() {
        let n = queue_landed(at as u64, len as u64);
        if n > 0 {
            WROTE[what as usize].fetch_add(n, Relaxed);
        }
        return;
    }
    let n = mark_range(at as u64, len as u64);
    if n > 0 {
        WROTE[what as usize].fetch_add(n, Relaxed);
    }
}

/// Whether what the card wrote and landed is compared at the next round in
/// place of being marked slot by slot (`VICTORY_PORT_LANDED_EXACT=0`: marked,
/// as before).
///
/// A landing's ranges are what was copied back and what the flights' shaders
/// were declared to write, not what they wrote: they cover the whole heap
/// several times a frame (3,538,944 slot marks a frame, 14.2 ms taking them
/// on the submitting thread, run 20261128-235347) for some thousands of new
/// records. Queued instead, the ranges are joined (each slot once) and
/// handed to [`take_landed`]: `descriptor::sync_heaps` reads those slots in
/// place and makes the records that are not the ones last seen, as it does
/// the marked ones. Nothing a landing changed is left out: every slot it may
/// have written is compared.
pub(crate) fn landed_exact() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PORT_LANDED_EXACT").is_none_or(|v| v != "0"))
}

/// Landed slot ranges `(first, end)` of the marked heap not taken yet.
static LANDED: std::sync::Mutex<Vec<(u32, u32)>> = std::sync::Mutex::new(Vec::new());

/// Since the last line: landed slots handed over after joining, and rounds.
static LANDED_TAKEN: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// Queues the slots of the marked heap with a byte in `[to, to + n)`: how many.
fn queue_landed(to: u64, n: u64) -> u64 {
    let len = MARKS.len.load(Acquire);
    if len == 0 || n == 0 {
        return 0;
    }
    let start = MARKS.start.load(Relaxed);
    let (lo, hi) = (to.max(start), to.saturating_add(n).min(start + len));
    if lo >= hi {
        return 0;
    }
    let (first, last) = ((lo - start) / 32, (hi - 1 - start) / 32);
    let mut landed = LANDED.lock().unwrap_or_else(|e| e.into_inner());
    landed.push((first as u32, last as u32 + 1));
    if landed.len() >= 4096 {
        join_runs(&mut landed);
    }
    last - first + 1
}

/// Sorts `runs` (`(first, end)`) and joins those that overlap or touch.
fn join_runs(runs: &mut Vec<(u32, u32)>) {
    runs.sort_unstable();
    let mut out: Vec<(u32, u32)> = Vec::with_capacity(runs.len());
    for &(a, b) in runs.iter() {
        match out.last_mut() {
            Some((_, end)) if a <= *end => *end = (*end).max(b),
            _ => out.push((a, b)),
        }
    }
    *runs = out;
}

/// The marked runs `runs` (`(first, count)`, from [`take`]) of the heap at
/// `start` with the landed slots queued since the last round joined in, each
/// slot once. Unchanged when it is not the marked heap or nothing landed.
pub(crate) fn take_landed(start: u64, runs: &mut Vec<(u32, u32)>) {
    let pending = std::mem::take(&mut *LANDED.lock().unwrap_or_else(|e| e.into_inner()));
    if pending.is_empty() {
        return;
    }
    let count = {
        let adopted = ADOPTED.read().unwrap_or_else(|e| e.into_inner());
        match adopted.as_ref().filter(|a| a.start == start) {
            Some(a) => a.count as u32,
            None => return,
        }
    };
    let mut all: Vec<(u32, u32)> = runs.iter().map(|&(first, n)| (first, first + n)).collect();
    all.extend(pending.into_iter().map(|(a, b)| (a.min(count), b.min(count))).filter(|(a, b)| a < b));
    join_runs(&mut all);
    let before: u64 = runs.iter().map(|&(_, n)| u64::from(n)).sum();
    let after: u64 = all.iter().map(|&(a, b)| u64::from(b - a)).sum();
    LANDED_TAKEN[0].fetch_add(after.saturating_sub(before), Relaxed);
    LANDED_TAKEN[1].fetch_add(1, Relaxed);
    *runs = all.into_iter().map(|(a, b)| (a, b - a)).collect();
}

/// Since the last line: slots marked by [`wrote`], by what wrote them.
static WROTE: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Our own calls' marks since the last line.
static MARKED_BY_US: AtomicU64 = AtomicU64::new(0);
/// Since the last line: slots taken, runs of them, nanoseconds taking.
static TAKEN: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];
/// Since the last line, of the fallback: pages looked at whole, view records
/// no mark told of, other records changed (not views), view records told and
/// not taken yet, nanoseconds, and of the view records no mark told of those
/// of draws' tables.
pub(crate) static CHECKED: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];
/// Since the start: view records the fallback found that no mark told of.
static MISSED_ALL: AtomicU64 = AtomicU64::new(0);
/// Since the start: the missed records by the place that last faulted on their block.
static WRITERS: std::sync::Mutex<std::collections::BTreeMap<String, u64>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// For the frame line of `descriptor::sync_line`: what port #2 did per frame
/// over `frames`, `None` with the switch off. Records the fallback found that
/// no mark told of are said again as a warning.
pub(crate) fn line(frames: f64) -> Option<String> {
    if !on() {
        return None;
    }
    let [taken, runs, ns] = [0, 1, 2].map(|i| TAKEN[i].swap(0, Relaxed));
    let ours = MARKED_BY_US.swap(0, Relaxed);
    let [pages, missed, other, pending, check_ns, tabled] = [0, 1, 2, 3, 4, 5].map(|i| CHECKED[i].swap(0, Relaxed));
    let copies = [0, 1].map(|i| COPIES[i].swap(0, Relaxed));
    let title_copies = [0, 1].map(|i| TITLE_COPIES[i].swap(0, Relaxed));
    let wrote = [0, 1, 2].map(|i| WROTE[i].swap(0, Relaxed));
    let landed = [0, 1].map(|i| LANDED_TAKEN[i].swap(0, Relaxed));
    let patched = IMAGE[2].load(Relaxed);
    if !working() {
        return Some("; renderer port 2 (VICTORY_PORT_DESCRIPTORS=1): not working, no store of the title's was patched".into());
    }
    let per = |n: u64| n as f64 / frames;
    let fallback = if check_budget() == 0 {
        "off (VICTORY_PORT_DESCRIPTORS_CHECK=0)".to_string()
    } else {
        format!(
            "{:.1} pages looked at whole ({}), {:.2} view records no store told of ({:.2} of draws' tables), {:.0} other records changed, \
             {:.1} told and not taken yet, {:.2} ms",
            per(pages),
            if whole() { "every written page at every round".into() } else { format!("{} a frame every {} frames", check_budget(), check_every()) },
            per(missed),
            per(tabled),
            per(other),
            per(pending),
            check_ns as f64 / 1e6 / frames
        )
    };
    if missed > 0 {
        let writers = {
            let by = WRITERS.lock().unwrap_or_else(|e| e.into_inner());
            let mut v: Vec<(&String, &u64)> = by.iter().collect();
            v.sort_by(|a, b| b.1.cmp(a.1));
            v.iter().take(6).map(|(w, n)| format!("{w} {n}")).collect::<Vec<_>>().join(", ")
        };
        tracing::warn!(
            "renderer port 2 (VICTORY_PORT_DESCRIPTORS=1): the fallback found {:.2} view records a frame that no store told of \
             ({missed} since the last line, {} since the start; their slots showed an older view until then); their writers: {writers}",
            per(missed),
            MISSED_ALL.load(Relaxed)
        );
    }
    Some(format!(
        "; renderer port 2 (VICTORY_PORT_DESCRIPTORS=1): {patched} of the title's stores patched, {:.0} slots marked and read via the map \
         ({:.0} marked by our calls, {:.0} by the title's memcpy/memmove in {:.0} copies, {:.0} by its table copies in {:.0} \
         (VICTORY_PORT_COPIES=1: {} of 3 patched), {:.0} by the layer's copies, {:.0} placed, {:.0} landed) in {:.0} runs, {:.3} ms taking; \
         landed: {}; fallback: {fallback}",
        per(taken),
        per(ours),
        per(copies[1]),
        per(copies[0]),
        per(title_copies[1]),
        per(title_copies[0]),
        IMAGE_COPIES.load(Relaxed),
        per(wrote[Wrote::Copy as usize]),
        per(wrote[Wrote::Placed as usize]),
        per(wrote[Wrote::Landed as usize]),
        per(runs),
        ns as f64 / 1e6 / frames,
        if landed_exact() {
            format!(
                "{:.0} slot marks spared, {:.0} slots compared beside the marked ones instead, each once, in {:.1} rounds \
                 (VICTORY_PORT_LANDED_EXACT=1)",
                per(wrote[Wrote::Landed as usize]),
                per(landed[0]),
                per(landed[1])
            )
        } else {
            "marked slot by slot (VICTORY_PORT_LANDED_EXACT=0)".to_string()
        }
    ))
}
