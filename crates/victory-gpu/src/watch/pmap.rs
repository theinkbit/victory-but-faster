//! Page-mapping copies into memory the title's CPU cannot reach
//! (`VICTORY_PMAP_NO_GUARD=1`; off by default).
//!
//! The title reserves a 24 GB region with the XMem graphics flags (0x3) and
//! no-access protection, and has the GPU map pages of its CPU-readable pool
//! into it (`CopyPageMappingsBatchX`, queue.rs `copy_page_mappings`). On the
//! console that changes the GPU's page tables only: the CPU's tables of the
//! region stay no-access, and the pool's are untouched. Here the region is a
//! view of the same section as the pool (xmem.rs `alias_as`), and a host copy
//! at the region's address was guarded together with every other view of its
//! pages ([`super::cover`]): the pool's view was made read-only on the
//! region's behalf, which cost protection calls, faults and the guards' lock.
//!
//! With the switch on, a guarded block of such a region leaves a pool view of
//! its pages as it is, if that view is not read-only already. The block is
//! still told as written when:
//! - the mapping changes (`alias_as` unmaps and maps the region's view:
//!   [`super::title_memory_unmapping`], [`super::views_mapped`]);
//! - DirectStorage writes the pages: xmem.rs `pages_written` names every
//!   address that shows them, the region's among them;
//! - we write the pool view (copies back, the kernel's reads): the pool block
//!   is noted aliased and in [`LEFT`], and [`super::writing`],
//!   [`super::kernel_writing`], [`super::title_memory_written`] and
//!   [`super::title_memory_remapped`] open it, which takes the region block's
//!   clean note ([`super::open`]).
//!
//! What it does not see: the title's CPU writing the pool through its own
//! view with no fault. The pool is CPU read-write, so this is an assumption:
//! in the logs the CPU wrote nothing there (no write-watch pages, no guard
//! blocks), and the title streams into it with DirectStorage. Where a host
//! copy sits at the pool's own address, the pool block is guarded for that
//! copy's sake as before, and a write fault there tells the region block as
//! written too (it is aliased). A pool block the title wrote lately (it rests,
//! [`super::Guards::rests`]), or one being opened, guarded or written by the
//! kernel, is guarded on the region's behalf as before.

use std::sync::RwLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::{BLOCK, Bits};

/// `VICTORY_PMAP_NO_GUARD=1`.
pub(super) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PMAP_NO_GUARD").is_some_and(|v| v == "1"))
}

/// Reservations the title's CPU cannot reach, `[start, end)` in blocks.
static REGIONS: RwLock<Vec<(usize, usize)>> = RwLock::new(Vec::new());

/// Pool blocks left writable for a block of such a region: aliased, not
/// read-only. Who writes one of ours opens it as if it were guarded.
static LEFT: Bits = Bits::new();

/// Since the last line: other views left writable where a protection would
/// have been made (each a `VirtualProtect` under the guards' lock, and a
/// fault at the first write through it), and the same since the start.
static AVOIDED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];

/// The title reserved `[at, at + len)` with the XMem graphics flags and
/// no-access protection (xmem.rs `XMemVirtualAlloc`, with the switch on).
pub fn reserved(at: usize, len: usize) {
    if !on() || len == 0 {
        return;
    }
    let (first, last) = (at / BLOCK, at.saturating_add(len).div_ceil(BLOCK));
    REGIONS.write().unwrap_or_else(|e| e.into_inner()).push((first, last));
    tracing::info!(
        "VICTORY_PMAP_NO_GUARD: {at:#x}+{len:#x} is memory the title's CPU cannot reach; its pool views are not guarded on its behalf"
    );
}

/// The title frees `[at, at + len)` (no length: the allocation at `at`).
pub(super) fn freed(at: usize, len: usize) {
    if !on() {
        return;
    }
    let (first, last) = (at / BLOCK, at.saturating_add(len).div_ceil(BLOCK));
    let mut regions = REGIONS.write().unwrap_or_else(|e| e.into_inner());
    regions.retain(|&(start, end)| if len == 0 { start != first } else { end <= first || start >= last });
}

/// Whether `block` lies in a reservation the title's CPU cannot reach.
pub(super) fn no_cpu(block: usize) -> bool {
    on() && REGIONS.read().unwrap_or_else(|e| e.into_inner()).iter().any(|&(start, end)| (start..end).contains(&block))
}

/// Notes pool block `block` left writable for a block of such a region.
pub(super) fn leave(block: usize) {
    LEFT.set(block);
    AVOIDED[0].fetch_add(1, Relaxed);
    AVOIDED[1].fetch_add(1, Relaxed);
}

/// Whether a block of `[first, last)` was left so.
#[inline]
pub(super) fn left_any(first: usize, last: usize) -> bool {
    on() && LEFT.any(first, last)
}

/// `block` is not aliased any more.
pub(super) fn forget(block: usize) {
    if on() {
        LEFT.clear(block);
    }
}

/// With the guards' line: protections avoided per frame.
pub(super) fn line(frames: f64) {
    if !on() {
        return;
    }
    let n = AVOIDED[0].swap(0, Relaxed);
    if n == 0 {
        return;
    }
    tracing::info!(
        "VICTORY_PMAP_NO_GUARD: {:.0} pool-view protections (and the faults at their first write) avoided per frame, {} since the start",
        n as f64 / frames,
        AVOIDED[1].load(Relaxed)
    );
}
