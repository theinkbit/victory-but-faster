//! Measurement only, in every build (`VICTORY_MEM_CLASS_STATS=0` turns it
//! off): what the layer copies between title memory and its host copies, by
//! the class of memory the title asked for (`crate::clwbcount`'s classes,
//! from its `XMemVirtualAlloc` calls), and the title's GPU cache flushes
//! (pipeline syncs, `Signal2X`, `SignalX`, `WaitX`) against landings.
//! Nothing it counts changes what is copied, guarded, asked or recorded.
//!
//! The class is looked up per run or per 64 KiB block, not per byte: each
//! thread keeps the last region it found (a region of one class, or a gap
//! between regions), checked against a number that every change of the
//! regions bumps.
//!
//! The constants heap: title buffers that `crate::inplace` would take as
//! the constants heap by size and place (64 MiB or more below 4 GiB,
//! `VICTORY_INPLACE_CONSTANTS_MIN_MB`), noted as they are registered,
//! whether in-place is on or not. Counted beside their class.

use crate::clwbcount::Class;
use std::cell::Cell;
use std::sync::RwLock;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;

/// `VICTORY_MEM_CLASS_STATS` (default on; `0` off).
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_MEM_CLASS_STATS").is_none_or(|v| v != "0"))
}

/// The classes counted, in the line's order; the last is memory with no
/// `XMemVirtualAlloc` seen for it.
const CLASSES: usize = 7;
const UNKNOWN: usize = 6;
/// The constants heap's slot in the counters, beside the classes.
const HEAP: usize = CLASSES;
const SLOTS: usize = CLASSES + 1;

const NAMES: [&str; CLASSES] = [
    "write-combined",
    "onion (coherent)",
    "cached non-coherent",
    "graphics (other)",
    "graphics (protection unknown)",
    "CPU only",
    "not known",
];

fn index(class: Class) -> usize {
    match class {
        Class::WriteCombined => 0,
        Class::Onion => 1,
        Class::CachedNoncoherent => 2,
        Class::Graphics => 3,
        Class::GraphicsUnknown => 4,
        Class::CpuOnly => 5,
    }
}

/// Title memory by class (start, end, class index), in address order, none
/// overlapping.
static REGIONS: RwLock<Vec<(usize, usize, u8)>> = RwLock::new(Vec::new());
/// Bumped at each change of [`REGIONS`] (starts at 1: a thread's empty
/// cache is never current).
static CHANGES: AtomicU64 = AtomicU64::new(1);

thread_local! {
    /// The last span looked up: (changes, start, end, class index).
    static LAST: Cell<(u64, usize, usize, u8)> = const { Cell::new((0, 0, 0, 0)) };
}

/// The title asked for `[at, at + len)` with `protect` and XMem `flags`.
pub(crate) fn allocated(at: usize, len: usize, protect: u32, flags: u64) {
    if !on() || at == 0 || len == 0 {
        return;
    }
    let end = at.saturating_add(len);
    let mut all = REGIONS.write().unwrap_or_else(|e| e.into_inner());
    let parent = found(&all, at).ok().map(|r| r.2);
    let parent = parent.map(|i| match i {
        0 => Class::WriteCombined,
        1 => Class::Onion,
        2 => Class::CachedNoncoherent,
        3 => Class::Graphics,
        4 => Class::GraphicsUnknown,
        _ => Class::CpuOnly,
    });
    let class = index(crate::clwbcount::class(protect, flags, parent)) as u8;
    cut(&mut all, at, end);
    let i = all.partition_point(|r| r.0 < at);
    all.insert(i, (at, end, class));
    CHANGES.fetch_add(1, Relaxed);
}

/// The title released the allocation at `at` (`len` 0; a decommit keeps
/// the reservation's class, as `crate::clwbcount::freed`).
pub(crate) fn freed(at: usize, len: usize) {
    if !on() || len != 0 {
        return;
    }
    let end = crate::watch::allocation_end(at, at);
    if end <= at {
        return;
    }
    let mut all = REGIONS.write().unwrap_or_else(|e| e.into_inner());
    cut(&mut all, at, end);
    CHANGES.fetch_add(1, Relaxed);
}

fn cut(all: &mut Vec<(usize, usize, u8)>, from: usize, to: usize) {
    let mut kept = Vec::with_capacity(all.len() + 1);
    for r in all.drain(..) {
        if r.1 <= from || r.0 >= to {
            kept.push(r);
            continue;
        }
        if r.0 < from {
            kept.push((r.0, from, r.2));
        }
        if r.1 > to {
            kept.push((to, r.1, r.2));
        }
    }
    *all = kept;
}

/// The region `at` lies in, or else the gap around it.
fn found(all: &[(usize, usize, u8)], at: usize) -> Result<(usize, usize, u8), (usize, usize)> {
    let i = all.partition_point(|r| r.0 <= at);
    match i.checked_sub(1).map(|k| all[k]) {
        Some(r) if at < r.1 => Ok(r),
        before => Err((before.map_or(0, |r| r.1), all.get(i).map_or(usize::MAX, |r| r.0))),
    }
}

/// The class index of the memory at `at`.
fn class_at(at: usize) -> usize {
    let now = CHANGES.load(Relaxed);
    LAST.with(|last| {
        let (changes, start, end, class) = last.get();
        if changes == now && start <= at && at < end {
            return class as usize;
        }
        let all = REGIONS.read().unwrap_or_else(|e| e.into_inner());
        let span = match found(&all, at) {
            Ok(r) => r,
            Err((a, b)) => (a, b, UNKNOWN as u8),
        };
        last.set((now, span.0, span.1, span.2));
        span.2 as usize
    })
}

/// The constants heap's ranges, start and end (0, 0: none).
static HEAPS: [[AtomicU64; 2]; 4] = [const { [const { AtomicU64::new(0) }; 2] }; 4];

/// A title buffer `[start, start + len)` was registered.
pub(crate) fn buffer(start: u64, len: u64) {
    if !on() || !crate::inplace::constants_like(start, len) {
        return;
    }
    let end = start + len;
    for h in &HEAPS {
        let (a, b) = (h[0].load(Relaxed), h[1].load(Relaxed));
        if a <= start && end <= b && b != 0 {
            return;
        }
        if b == 0 {
            h[0].store(start, Relaxed);
            h[1].store(end, Relaxed);
            tracing::info!(
                start = format_args!("{start:#x}"),
                bytes = len,
                "memory class stats: a title buffer taken as the constants heap ({} MB)",
                len >> 20
            );
            return;
        }
    }
}

/// Bytes of `[from, to)` in the constants heap.
fn in_heap(from: usize, to: usize) -> u64 {
    let (from, to) = (from as u64, to as u64);
    HEAPS
        .iter()
        .map(|h| {
            let (a, b) = (h[0].load(Relaxed), h[1].load(Relaxed));
            to.min(b).saturating_sub(from.max(a))
        })
        .sum()
}

/// Since the last line, per class and the constants heap: bytes refreshed
/// (title memory copied into host copies), 64 KiB pages refreshed, of them
/// taken whole, bytes in 4 KiB parts; guard-found blocks; write-watch pages;
/// bytes landed in title memory.
struct Counts([AtomicU64; SLOTS]);

impl Counts {
    const fn new() -> Counts {
        Counts([const { AtomicU64::new(0) }; SLOTS])
    }
    fn add(&self, i: usize, n: u64) {
        if n != 0 {
            self.0[i].fetch_add(n, Relaxed);
        }
    }
    fn take(&self, frames: f64) -> [f64; SLOTS] {
        std::array::from_fn(|i| self.0[i].swap(0, Relaxed) as f64 / frames)
    }
}

static REFRESH_BYTES: Counts = Counts::new();
static REFRESH_PAGES: Counts = Counts::new();
static REFRESH_WHOLE: Counts = Counts::new();
static REFRESH_PARTS: Counts = Counts::new();
static GUARDED: Counts = Counts::new();
static WATCHED: Counts = Counts::new();
static LANDED: Counts = Counts::new();

/// 64 KiB pages `[from, to)` touches.
fn pages_of(from: usize, to: usize) -> u64 {
    if to <= from { 0 } else { ((to - 1) / crate::watch::PAGE + 1 - from / crate::watch::PAGE) as u64 }
}

/// A refresh's plan, before it is cut to parts: `runs` (title addresses),
/// the pages held before and written since (`again`), with their written
/// 4 KiB parts (`parts`, `u16::MAX`: whole).
pub(crate) fn refresh_planned(runs: &[(usize, usize, bool)], again: &[(usize, u64)], parts: &[u16]) {
    if !on() {
        return;
    }
    const PAGE: usize = crate::watch::PAGE;
    // Counted here first: no line sees a page taken off "whole" before it
    // was put there.
    let (mut pages, mut split, mut bytes) = ([0u64; SLOTS], [0u64; SLOTS], [0u64; SLOTS]);
    for &(from, to, _) in runs {
        pages[class_at(from)] += pages_of(from, to);
        pages[HEAP] += heap_pages(from, to);
    }
    for (&(page, _), &p) in again.iter().zip(parts) {
        if p == u16::MAX {
            continue;
        }
        let at = page * PAGE;
        let (class, n) = (class_at(at), u64::from(p.count_ones()) * 4096);
        split[class] += 1;
        bytes[class] += n;
        if in_heap(at, at + PAGE) > 0 {
            split[HEAP] += 1;
            bytes[HEAP] += n;
        }
    }
    for i in 0..SLOTS {
        REFRESH_PAGES.add(i, pages[i]);
        REFRESH_WHOLE.add(i, pages[i].saturating_sub(split[i]));
        REFRESH_PARTS.add(i, bytes[i]);
    }
}

/// 64 KiB pages of `[from, to)` in the constants heap.
fn heap_pages(from: usize, to: usize) -> u64 {
    HEAPS
        .iter()
        .map(|h| (h[0].load(Relaxed) as usize, h[1].load(Relaxed) as usize))
        .map(|(a, b)| pages_of(from.max(a), to.min(b)))
        .sum()
}

/// The runs a refresh takes (title addresses), as cut to parts.
pub(crate) fn refresh_taken(runs: &[(usize, usize, bool)]) {
    if !on() {
        return;
    }
    for &(from, to, _) in runs {
        REFRESH_BYTES.add(class_at(from), (to - from) as u64);
        REFRESH_BYTES.add(HEAP, in_heap(from, to));
    }
}

/// `[from, to)` copied whole: memory not watched.
pub(crate) fn refresh_whole(from: usize, to: usize) {
    if !on() || to <= from {
        return;
    }
    let (class, n) = (class_at(from), pages_of(from, to));
    REFRESH_BYTES.add(class, (to - from) as u64);
    REFRESH_PAGES.add(class, n);
    REFRESH_WHOLE.add(class, n);
    let heap = in_heap(from, to);
    if heap > 0 {
        REFRESH_BYTES.add(HEAP, heap);
        let n = heap_pages(from, to);
        REFRESH_PAGES.add(HEAP, n);
        REFRESH_WHOLE.add(HEAP, n);
    }
}

/// The guards found the 64 KiB `blocks` (page numbers) written: one fault
/// each since they were last guarded.
pub(crate) fn guarded(blocks: &[usize]) {
    if !on() {
        return;
    }
    for &block in blocks {
        let at = block * crate::watch::PAGE;
        GUARDED.add(class_at(at), 1);
        if in_heap(at, at + 1) > 0 {
            GUARDED.add(HEAP, 1);
        }
    }
}

/// The kernel's write watch found the 64 KiB `pages` written.
pub(crate) fn watched(pages: &[(usize, u16)]) {
    if !on() {
        return;
    }
    for &(page, _) in pages {
        let at = page * crate::watch::PAGE;
        WATCHED.add(class_at(at), 1);
        if in_heap(at, at + 1) > 0 {
            WATCHED.add(HEAP, 1);
        }
    }
}

/// `bytes` of what shaders wrote were put into title memory at `at`.
pub(crate) fn landed(at: usize, bytes: u64) {
    if !on() || bytes == 0 {
        return;
    }
    LANDED.add(class_at(at), bytes);
    LANDED.add(HEAP, in_heap(at, at + bytes as usize).min(bytes));
}

/// Landings (passes that put flights' shader writes into title memory) and
/// the flights they landed, since the last line.
static LANDINGS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// A landing of `flights` flights.
pub(crate) fn landing(flights: u64) {
    LANDINGS[0].fetch_add(1, Relaxed);
    LANDINGS[1].fetch_add(flights, Relaxed);
}

// GPU cache flushes.

/// The calls that carry flush flags.
#[derive(Clone, Copy)]
pub(crate) enum Flush {
    SyncTop = 0,
    SyncBottom = 1,
    Signal2Bottom = 2,
    Signal2Top = 3,
    SignalX = 4,
    WaitXTop = 5,
}

const FLUSH_KINDS: usize = 6;
const FLUSH_NAMES: [&str; FLUSH_KINDS] =
    ["SyncTopOfPipeX", "SyncBottomOfPipeX", "Signal2X bottom", "Signal2X top", "SignalX", "WaitX top"];

/// GL2 write-back.
const GL2_WRITEBACK: u32 = 0x8000;

/// Per kind since the last line: calls, with GL2_WRITEBACK, of those with a
/// range (address and size), the ranges' bytes.
static FLUSHES: [[AtomicU64; 4]; FLUSH_KINDS] = [const { [const { AtomicU64::new(0) }; 4] }; FLUSH_KINDS];

/// Flag combinations seen: key (kind << 32 | flags) + 1 (0: free), and
/// calls since the last line. Slots are taken for good; past the last, a
/// combination counts in [`COMBO_OTHER`].
static COMBO_KEYS: [AtomicU64; 64] = [const { AtomicU64::new(0) }; 64];
static COMBO_COUNTS: [AtomicU64; 64] = [const { AtomicU64::new(0) }; 64];
static COMBO_OTHER: AtomicU64 = AtomicU64::new(0);

/// Counts `flags`' combination for `kind`; true the first time it is seen.
fn combo(kind: Flush, flags: u32) -> bool {
    let key = ((kind as u64) << 32 | u64::from(flags)) + 1;
    let start = (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 58) as usize;
    for k in 0..COMBO_KEYS.len() {
        let i = (start + k) % COMBO_KEYS.len();
        let mut first = false;
        let held = COMBO_KEYS[i].load(Relaxed);
        if held == 0 {
            match COMBO_KEYS[i].compare_exchange(0, key, Relaxed, Relaxed) {
                Ok(_) => first = true,
                Err(other) if other != key => continue,
                Err(_) => {}
            }
        } else if held != key {
            continue;
        }
        COMBO_COUNTS[i].fetch_add(1, Relaxed);
        return first;
    }
    COMBO_OTHER.fetch_add(1, Relaxed);
    false
}

/// A call of `kind` with `flags`, and the range it names (`size` 0: none).
pub(crate) fn flush(kind: Flush, flags: u32, address: u64, size: u64) {
    if !on() {
        return;
    }
    let f = &FLUSHES[kind as usize];
    f[0].fetch_add(1, Relaxed);
    if flags & GL2_WRITEBACK != 0 {
        f[1].fetch_add(1, Relaxed);
        // (A size past 1 TiB is taken as "all", not a range.)
        if address != 0 && size != 0 && size < 1 << 40 {
            f[2].fetch_add(1, Relaxed);
            f[3].fetch_add(size, Relaxed);
        }
    }
    if combo(kind, flags) {
        tracing::info!(
            kind = FLUSH_NAMES[kind as usize],
            flags = format_args!("{flags:#x}"),
            address = format_args!("{address:#x}"),
            size = format_args!("{size:#x}"),
            "GPU cache flush flags first seen (memory class stats)"
        );
    }
}

/// `Signal2X`'s and `WaitX`'s sync settings at `settings` (may be null),
/// read as the pipeline syncs' arguments are laid out (flags, control,
/// address, size: a hypothesis; the first time each flag combination is
/// seen its 24 bytes are logged to check it).
pub(crate) fn flush_settings(kind: Flush, settings: *const u8) {
    if !on() || settings.is_null() {
        return;
    }
    let mut raw = [0u8; 24];
    if !crate::host::read_into(settings, &mut raw) {
        return;
    }
    let word = |a: usize| u32::from_le_bytes(raw[a..a + 4].try_into().unwrap_or_default());
    let quad = |a: usize| u64::from_le_bytes(raw[a..a + 8].try_into().unwrap_or_default());
    let (flags, address, size) = (word(0), quad(8), quad(16));
    let f = &FLUSHES[kind as usize];
    f[0].fetch_add(1, Relaxed);
    if flags & GL2_WRITEBACK != 0 {
        f[1].fetch_add(1, Relaxed);
        if address != 0 && size != 0 && size < 1 << 40 {
            f[2].fetch_add(1, Relaxed);
            f[3].fetch_add(size, Relaxed);
        }
    }
    if combo(kind, flags) {
        let hex: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        tracing::info!(
            kind = FLUSH_NAMES[kind as usize],
            flags = format_args!("{flags:#x}"),
            bytes = hex,
            "GPU cache flush settings first seen, read as (flags u32, control u32, address u64, size u64) (memory class stats)"
        );
    }
}

/// The two lines, per frame, beside the frame-rate line.
pub(crate) fn line(frames: f64) {
    if !on() || frames <= 0.0 {
        return;
    }
    let mb = |v: f64| v / (1 << 20) as f64;
    let (bytes, pages, whole, parts) = (REFRESH_BYTES.take(frames), REFRESH_PAGES.take(frames), REFRESH_WHOLE.take(frames), REFRESH_PARTS.take(frames));
    let (guarded, watched, landed) = (GUARDED.take(frames), WATCHED.take(frames), LANDED.take(frames));
    let shown = |v: &[f64; SLOTS], f: &dyn Fn(usize) -> String| -> String {
        let parts: Vec<String> = (0..CLASSES).filter(|&i| v[i] > 0.0).map(f).collect();
        if parts.is_empty() { "none".to_owned() } else { parts.join(", ") }
    };
    let copies = shown(&pages, &|i| {
        format!("{} {:.1} MB ({:.0} pages, {:.0} whole, {:.1} MB in 4 KiB parts)", NAMES[i], mb(bytes[i]), pages[i], whole[i], mb(parts[i]))
    });
    let guards = shown(&guarded, &|i| format!("{} {:.0}", NAMES[i], guarded[i]));
    let watches = shown(&watched, &|i| format!("{} {:.0}", NAMES[i], watched[i]));
    let lands = shown(&landed, &|i| format!("{} {:.2} MB", NAMES[i], mb(landed[i])));
    let heaps: Vec<(u64, u64)> =
        HEAPS.iter().map(|h| (h[0].load(Relaxed), h[1].load(Relaxed))).filter(|r| r.1 != 0).collect();
    let heap_mb = heaps.iter().map(|r| r.1 - r.0).sum::<u64>() >> 20;
    tracing::info!(
        "copies by memory class per frame: {copies}; of them the constants heap ({} ranges, {heap_mb} MB) {:.1} MB ({:.0} pages, \
         {:.0} whole, {:.1} MB in 4 KiB parts); guard-found blocks by class: {guards} (constants heap {:.0}); write-watch pages by \
         class: {watches} (constants heap {:.0}); landed by class: {lands} (constants heap {:.2} MB)",
        heaps.len(),
        mb(bytes[HEAP]),
        pages[HEAP],
        whole[HEAP],
        mb(parts[HEAP]),
        guarded[HEAP],
        watched[HEAP],
        mb(landed[HEAP]),
    );
    let f: [[f64; 4]; FLUSH_KINDS] = std::array::from_fn(|k| std::array::from_fn(|i| FLUSHES[k][i].swap(0, Relaxed) as f64 / frames));
    let kinds: Vec<String> = (0..FLUSH_KINDS)
        .filter(|&k| f[k][0] > 0.0)
        .map(|k| format!("{} {:.1} (writeback {:.1}, ranged {:.1}, {:.2} MB)", FLUSH_NAMES[k], f[k][0], f[k][1], f[k][2], mb(f[k][3])))
        .collect();
    let mut combos: Vec<(u64, u64)> = (0..COMBO_KEYS.len())
        .map(|i| (COMBO_KEYS[i].load(Relaxed), COMBO_COUNTS[i].swap(0, Relaxed)))
        .filter(|c| c.0 != 0 && c.1 != 0)
        .collect();
    combos.sort_unstable_by(|a, b| b.1.cmp(&a.1));
    let top: Vec<String> = combos
        .iter()
        .take(5)
        .map(|&(key, n)| {
            let key = key - 1;
            format!("{} {:#x} {:.1}", FLUSH_NAMES[(key >> 32) as usize % FLUSH_KINDS], key as u32, n as f64 / frames)
        })
        .collect();
    let other = COMBO_OTHER.swap(0, Relaxed) as f64 / frames;
    let [landings, flights] = std::array::from_fn(|i| LANDINGS[i].swap(0, Relaxed) as f64 / frames);
    tracing::info!(
        "GPU cache flushes per frame: {}; landings {landings:.1} ({flights:.1} flights landed); top flag combinations: {}{}",
        if kinds.is_empty() { "none".to_owned() } else { kinds.join(", ") },
        if top.is_empty() { "none".to_owned() } else { top.join(", ") },
        if other > 0.0 { format!(", others {other:.1}") } else { String::new() },
    );
}
