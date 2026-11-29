//! The resource barriers the layer records: counted for the frame line, and
//! the title's barrier calls batched (`VICTORY_BARRIER_BATCH`, on by default).
//!
//! On NVIDIA every `ResourceBarrier` call can drain the pipe (a wait for
//! idle); a call with several barriers resolves the worst of them once. The
//! title often calls its barrier method several times in a row, and each
//! call was one host call. With the switch on, a title list's barrier calls
//! are held in its host list ([`crate::host::HostList::defer_barriers`]) and
//! recorded as one call before the next title call that records anything,
//! before an indirect execution, and when the list closes. What is held is
//! only ever barriers with nothing recorded between them, so the batch
//! changes nothing the card computes ([`optimize`] says what it leaves out,
//! each also with nothing between).

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Whether the title's barrier calls are batched (`VICTORY_BARRIER_BATCH=0`:
/// recorded one call at a time, as before).
pub(crate) fn batch() -> bool {
    crate::toggled!("VICTORY_BARRIER_BATCH")
}

/// Whether an argument clamp's first barriers join the title's barriers
/// held before it, as one call (`VICTORY_CLAMP_BATCH=1`; off by default:
/// the held ones are recorded before the execution, then the clamp's).
/// See `crate::host::HostList::merge_barriers`.
pub(crate) fn clamp_batch() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_CLAMP_BATCH").is_some_and(|v| v == "1"))
}

pub(crate) const TRANSITION: u32 = 0;
pub(crate) const ALIASING: u32 = 1;
pub(crate) const UAV: u32 = 2;

/// A host barrier in the layout of `D3D12_RESOURCE_BARRIER`: type, flags,
/// then the resource and either the subresource and the state before
/// (transition), the second resource (aliasing) or nothing (unordered
/// access); the state after last. Resource pointers are borrowed.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Raw {
    pub(crate) kind: u32,
    pub(crate) flags: u32,
    pub(crate) first: usize,
    pub(crate) second: u64,
    pub(crate) last: u64,
}

#[cfg(windows)]
const _: () = assert!(
    size_of::<Raw>() == size_of::<windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_BARRIER>()
);

impl Raw {
    fn subresource(&self) -> u32 {
        self.second as u32
    }

    fn before(&self) -> u32 {
        (self.second >> 32) as u32
    }

    fn after(&self) -> u32 {
        self.last as u32
    }

    fn set_after(&mut self, state: u32) {
        self.last = (self.last & !0xffff_ffff) | u64::from(state);
    }
}

/// What the frame line counts ([`line`]).
#[derive(Clone, Copy)]
pub(crate) enum C {
    /// `ResourceBarrier` calls of the sites counted, and their barriers by type.
    Calls,
    Barriers,
    Transitions,
    UavAll,
    UavOne,
    Aliasing,
    /// The title's barrier calls that had a host barrier, and the calls
    /// they became.
    TitleCalls,
    TitleBatches,
    /// Left out of a batch: transitions to the state the resource is in,
    /// unordered access barriers another in the batch covers, transitions
    /// joined to the one before them.
    SameState,
    UavCovered,
    Merged,
    /// A transition and its way back in one batch (kept).
    RoundTrips,
    /// One-barrier calls: the state moves of draws and copies, of twins,
    /// and the argument clamps' calls.
    Ensure,
    Settle,
    Clamp,
    /// With `VICTORY_CLAMP_BATCH=1`: argument clamps whose first barriers
    /// went out in one call with the title's barriers held before them
    /// (`crate::host::HostList::merge_barriers`), and of those the ones
    /// whose wait for every shader write the title's barriers already had.
    ClampMerged,
    ClampCovered,
    /// `SetDescriptorHeaps` for the title's draws, and of those the ones
    /// where the title had changed heaps (the rest begin a list or follow
    /// work of ours).
    Heaps,
    HeapSwitches,
    /// The title's pipeline syncs at the top and the bottom of the pipe,
    /// and of those the ones that kept their barrier and the ones left
    /// without (`VICTORY_SYNC_PRECISE`).
    SyncTop,
    SyncBottom,
    SyncKept,
    SyncSkipped,
    /// The title's enhanced barrier calls and legacy barrier calls, and of
    /// the legacy ones those that waited for every shader write for the
    /// buffers they name (`crate::list`).
    GroupCalls,
    LegacyCalls,
    LegacyBufferWaits,
    /// With `VICTORY_BARRIER_PRECISE=1`: the title's barrier calls looked
    /// at, and of those the ones that kept one unordered access barrier on
    /// every resource, the ones left with barriers on single resources only,
    /// and the ones left with none.
    PreciseCalls,
    PreciseAll,
    PreciseOne,
    PreciseNone,
    /// Of their barriers, why: kept one on every resource for a global
    /// barrier (or one of unknown type, or the title's own on every
    /// resource), for a buffer, for a texture without one host copy shaders
    /// write; narrowed to one on the texture's host copy; left out with
    /// nothing to wait for, with no shader write before, and for a texture
    /// read before and written after (its host copy's state move orders it).
    KeptGlobal,
    KeptBuffer,
    KeptUnmapped,
    Narrowed,
    LeftSyncNone,
    LeftNoWrite,
    LeftStateMoves,
    /// With `VICTORY_BARRIER_BUFFERS=1` as well: buffer barriers narrowed
    /// to the host buffers that hold their memory, and the unordered access
    /// barriers on host buffers the calls recorded for them; calls whose
    /// buffer barriers kept one on every resource, by why: no host copy
    /// yet, a copy in place, a page in an arena of memory by address, more
    /// host buffers than [`crate::list::BUFFER_HOSTS_MOST`], a buffer too
    /// wide to look at.
    NarrowedBuffer,
    HostBuffers,
    BufferNoCopy,
    BufferInPlace,
    BufferByAddress,
    BufferMany,
    BufferWide,
}
const COUNTERS: usize = C::BufferWide as usize + 1;

static TOTALS: [AtomicU64; COUNTERS] = [const { AtomicU64::new(0) }; COUNTERS];

thread_local! {
    /// This thread's counts not yet added to [`TOTALS`] (recording threads
    /// would otherwise contend for the same cache lines every barrier).
    static LOCAL: [Cell<u64>; COUNTERS] = [const { Cell::new(0) }; COUNTERS];
    static PENDING: Cell<u32> = const { Cell::new(0) };
}

/// Adds `n` to counter `c`.
pub(crate) fn add(c: C, n: u64) {
    if n == 0 {
        return;
    }
    LOCAL.with(|l| l[c as usize].set(l[c as usize].get() + n));
    let due = PENDING.with(|p| {
        let v = p.get() + 1;
        p.set(if v >= 64 { 0 } else { v });
        v >= 64
    });
    if due {
        LOCAL.with(|l| {
            for (total, local) in TOTALS.iter().zip(l.iter()) {
                let v = local.replace(0);
                if v != 0 {
                    total.fetch_add(v, Relaxed);
                }
            }
        });
    }
}

/// Counts a call of `barriers` from site `site`.
pub(crate) fn count(site: C, barriers: &[Raw]) {
    add(C::Calls, 1);
    add(site, 1);
    add(C::Barriers, barriers.len() as u64);
    let (mut t, mut all, mut one, mut a) = (0, 0, 0, 0);
    for b in barriers {
        match b.kind {
            TRANSITION => t += 1,
            UAV if b.first == 0 => all += 1,
            UAV => one += 1,
            _ => a += 1,
        }
    }
    add(C::Transitions, t);
    add(C::UavAll, all);
    add(C::UavOne, one);
    add(C::Aliasing, a);
}

/// Counts and records `barriers` (borrowed resources) into `list`.
#[cfg(windows)]
pub(crate) fn issue(
    list: &windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList,
    site: C,
    barriers: &[Raw],
) {
    use windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_BARRIER;
    if barriers.is_empty() {
        return;
    }
    count(site, barriers);
    // SAFETY: the same layout (asserted above); borrowed resource pointers,
    // never released through this slice.
    let host = unsafe { std::slice::from_raw_parts(barriers.as_ptr().cast::<D3D12_RESOURCE_BARRIER>(), barriers.len()) };
    // SAFETY: an open list and live resources.
    unsafe { list.ResourceBarrier(host) };
}

/// Counts `barriers` (host barriers) as one call of `site`.
#[cfg(windows)]
pub(crate) fn count_host(site: C, barriers: &[windows::Win32::Graphics::Direct3D12::D3D12_RESOURCE_BARRIER]) {
    // SAFETY: the same layout; only read.
    let raw = unsafe { std::slice::from_raw_parts(barriers.as_ptr().cast::<Raw>(), barriers.len()) };
    count(site, raw);
}

/// Leaves out of a batch of barriers, recorded together with nothing
/// between them, what changes nothing:
///
/// - a transition whose state before is its state after (the debug layer
///   rejects it; nothing to do);
/// - an unordered access barrier when the batch has one on every resource
///   (it covers them), or one on the same resource earlier in the batch;
/// - of two transitions of the same subresource, the first to B and the
///   second from B to C, the second: the first goes to C at once. The state
///   B is never used (no work between), and the first transition still ends
///   every use in its state before. Not across an aliasing barrier, an
///   unordered access barrier on every resource, or any other barrier on the
///   same resource, and not when C is the first one's state before (a round
///   trip still orders writes before and after it; kept and counted).
///
/// Split barriers (begin or end halves) are not joined.
pub(crate) fn optimize(b: &mut Vec<Raw>) {
    let len = b.len();
    b.retain(|r| !(r.kind == TRANSITION && r.before() == r.after()));
    add(C::SameState, (len - b.len()) as u64);

    if b.iter().filter(|r| r.kind == UAV).count() > 1 {
        let len = b.len();
        let all = b.iter().any(|r| r.kind == UAV && r.first == 0);
        let mut kept_all = false;
        let mut seen: Vec<usize> = Vec::new();
        b.retain(|r| {
            if r.kind != UAV {
                true
            } else if all {
                let keep = r.first == 0 && !kept_all;
                kept_all |= keep;
                keep
            } else if seen.contains(&r.first) {
                false
            } else {
                seen.push(r.first);
                true
            }
        });
        add(C::UavCovered, (len - b.len()) as u64);
    }

    if b.len() > 1 && !b.iter().any(|r| r.kind == ALIASING) {
        let (mut merged, mut round_trips) = (0, 0);
        let mut i = 0;
        while i < b.len() {
            if b[i].kind == TRANSITION && b[i].flags == 0 {
                let mut k = i + 1;
                while k < b.len() {
                    let r = b[k];
                    let names = r.first == b[i].first || (r.kind == UAV && r.first == 0);
                    if !names {
                        k += 1;
                        continue;
                    }
                    if r.kind == TRANSITION
                        && r.flags == 0
                        && r.subresource() == b[i].subresource()
                        && r.before() == b[i].after()
                    {
                        if r.after() != b[i].before() {
                            b[i].set_after(r.after());
                            b.remove(k);
                            merged += 1;
                            continue;
                        }
                        round_trips += 1;
                    }
                    break;
                }
            }
            i += 1;
        }
        add(C::Merged, merged);
        add(C::RoundTrips, round_trips);
    }
}

/// For the frame-rate line.
pub(crate) fn line(frames: f64) {
    let s: Vec<f64> = TOTALS.iter().map(|t| t.swap(0, Relaxed) as f64 / frames).collect();
    let g = |c: C| s[c as usize];
    if g(C::Calls) + g(C::Heaps) + g(C::SyncTop) + g(C::SyncBottom) == 0.0 {
        return;
    }
    tracing::info!(
        "barriers per frame, of the sites counted (VICTORY_BARRIER_BATCH={}): {:.0} calls with {:.0} barriers ({:.0} \
         transitions, {:.0} unordered access on every resource, {:.0} on one, {:.0} aliasing); the title's {:.0} barrier calls \
         became {:.0}; left out: {:.1} transitions to the same state, {:.1} unordered access barriers covered, {:.1} transitions \
         joined; {:.1} round trips kept; one-barrier calls: {:.0} state moves of draws and copies, {:.0} of twins, {:.0} \
         argument clamps; clamps joined to the title's barriers (VICTORY_CLAMP_BATCH={}) {:.0}, {:.0} of them with their \
         wait already there; SetDescriptorHeaps for draws {:.0}, {:.0} of them because the title changed heaps",
        u8::from(batch()),
        g(C::Calls),
        g(C::Barriers),
        g(C::Transitions),
        g(C::UavAll),
        g(C::UavOne),
        g(C::Aliasing),
        g(C::TitleCalls),
        g(C::TitleBatches),
        g(C::SameState),
        g(C::UavCovered),
        g(C::Merged),
        g(C::RoundTrips),
        g(C::Ensure),
        g(C::Settle),
        g(C::Clamp),
        u8::from(clamp_batch()),
        g(C::ClampMerged),
        g(C::ClampCovered),
        g(C::Heaps),
        g(C::HeapSwitches),
    );
    #[cfg(windows)]
    let precise = crate::list::sync_precise();
    #[cfg(not(windows))]
    let precise = false;
    tracing::info!(
        "pipeline syncs per frame (VICTORY_SYNC_PRECISE={}): {:.0} at the top of the pipe, {:.0} at the bottom; {:.0} kept \
         their barrier, {:.0} only invalidated caches and recorded none",
        u8::from(precise),
        g(C::SyncTop),
        g(C::SyncBottom),
        g(C::SyncKept),
        g(C::SyncSkipped),
    );
    #[cfg(windows)]
    let (precise, buffers) = (crate::list::barrier_precise(), crate::list::barrier_buffers());
    #[cfg(not(windows))]
    let (precise, buffers) = (false, false);
    tracing::info!(
        "title barriers per frame (VICTORY_BARRIER_PRECISE={}, VICTORY_BARRIER_BUFFERS={}): {:.0} enhanced barrier calls, \
         {:.0} legacy calls ({:.0} of them waited for every shader write for buffers); {:.0} calls looked at: {:.0} kept a \
         barrier on every resource, {:.0} only barriers on single resources, {:.0} none; their barriers: kept on every \
         resource {:.0} global, {:.0} on buffers, {:.0} on textures without one host copy; {:.0} narrowed to one texture; \
         {:.0} buffer barriers narrowed to {:.0} host buffers; calls whose buffers fell back to every resource: {:.1} no \
         host copy, {:.1} in place, {:.1} memory by address, {:.1} too many host buffers, {:.1} too wide; left out {:.0} \
         with nothing to wait for, {:.0} with no shader write before, {:.0} texture reads before writes (state moves order \
         them)",
        u8::from(precise),
        u8::from(buffers),
        g(C::GroupCalls),
        g(C::LegacyCalls),
        g(C::LegacyBufferWaits),
        g(C::PreciseCalls),
        g(C::PreciseAll),
        g(C::PreciseOne),
        g(C::PreciseNone),
        g(C::KeptGlobal),
        g(C::KeptBuffer),
        g(C::KeptUnmapped),
        g(C::Narrowed),
        g(C::NarrowedBuffer),
        g(C::HostBuffers),
        g(C::BufferNoCopy),
        g(C::BufferInPlace),
        g(C::BufferByAddress),
        g(C::BufferMany),
        g(C::BufferWide),
        g(C::LeftSyncNone),
        g(C::LeftNoWrite),
        g(C::LeftStateMoves),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(res: usize, before: u32, after: u32) -> Raw {
        Raw { kind: TRANSITION, flags: 0, first: res, second: 0xffff_ffff | u64::from(before) << 32, last: u64::from(after) }
    }

    fn uav(res: usize) -> Raw {
        Raw { kind: UAV, flags: 0, first: res, second: 0, last: 0 }
    }

    #[test]
    fn batch_drops_only_what_changes_nothing() {
        // Same state, duplicate and covered unordered access, a chain joined.
        let mut b = vec![turn(1, 4, 4), uav(7), uav(0), uav(0), turn(2, 4, 8), turn(2, 8, 0x40), uav(9)];
        optimize(&mut b);
        assert_eq!(b, vec![uav(0), turn(2, 4, 0x40)]);
        // A round trip stays; so does a chain broken by a barrier on the
        // resource or across an aliasing barrier; split halves are not joined.
        let mut b = vec![turn(3, 4, 8), turn(3, 8, 4)];
        optimize(&mut b);
        assert_eq!(b.len(), 2);
        let mut b = vec![turn(3, 4, 8), uav(3), turn(3, 8, 0x40)];
        optimize(&mut b);
        assert_eq!(b.len(), 3);
        let alias = Raw { kind: ALIASING, flags: 0, first: 0, second: 0, last: 0 };
        let mut b = vec![turn(3, 4, 8), alias, turn(3, 8, 0x40)];
        optimize(&mut b);
        assert_eq!(b.len(), 3);
        let mut b = vec![turn(3, 4, 8), Raw { flags: 2, ..turn(3, 8, 0x40) }];
        optimize(&mut b);
        assert_eq!(b.len(), 2);
    }
}
