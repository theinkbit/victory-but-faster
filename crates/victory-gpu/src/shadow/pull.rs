//! Copy-engine pulls (`VICTORY_COPY_PULL`): a refresh of a big copy in the
//! card's memory whose title memory is view memory records which runs
//! changed, and the card copies them itself from the title's pages, in the
//! list that brings the copies up to date before the submission's lists
//! (`Host::card_record`), instead of our CPU copying them into the copy's
//! CPU side and the card copying that.
//!
//! The card reads the pages through a heap opened on a view of ours of the
//! title's section (`crate::inplace::pull_source`, as the constants heap in
//! place opens its region), only ever as a copy's source: shaders still read
//! the copy in the card's memory. Without resizable BAR this is the one way
//! the CPU's copy goes and the bytes still cross the bus once (research
//! notes "Reaching 25 fps on 70W Ada", memory_placement_rebar.md, option A).
//!
//! What stays true:
//! - Order. The list runs on the submission's queue ahead of its lists, so
//!   the card has every byte the title wrote before the submission's asking.
//!   It reads them when it runs, not when the refresh looked: a byte the
//!   title writes in between arrives early, as on the console, and is asked
//!   about (and pulled) again at the next submission anyway.
//! - The CPU side. Pulled bytes do not go into it, so it is behind where they
//!   were pulled ([`Pull::stale`]). Nothing reads it there: what reads it is
//!   the merge of what shaders wrote (`Shadow::card_merge`, the relay's), and
//!   only in the 64 KiB pieces of ranges declared written. So no range that
//!   any submission declared written, or looked at on the card, is pulled
//!   ([`Pull::declared`], widened to whole pieces), and when one is declared
//!   the first time ([`Shadow::pull_declare`]: while the title records, or
//!   at submission for ranges the submission adds) the stale bytes in it are
//!   copied into the CPU side and go up as before, and a pull of it still
//!   to be recorded is dropped for that copy. Copies whose sends compare
//!   the CPU side with title memory (`VICTORY_SEND_CHANGED`, undeclared
//!   stores), and the diagnostics that read it, are never pulled.
//! - The view. A run is pulled only if the title's views show it from the
//!   source's section, looked up when the refresh takes it; a section whose
//!   handle goes, or is given out again, marks its sources gone, and their
//!   pulls not yet recorded are copied by the CPU instead.
//!
//! Off by default; `VICTORY_COPY_PULL_MIN_MB` (64) is the least copy pulled.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, Weak};

use crate::inplace::PullSource;

use super::{GUARDED, PAGE, Shadow};

/// A copy's pulls.
#[derive(Default)]
pub(super) struct Pull {
    /// Title memory any submission declared written or looked at, widened to
    /// 64 KiB pieces: never pulled. Sorted, apart.
    declared: Vec<(usize, usize)>,
    /// Title memory pulled since its CPU side last took it. Sorted, apart.
    stale: Vec<(usize, usize)>,
    /// Pulls not recorded yet: title memory `[from, to)`, from offset `at` of
    /// the source.
    queued: Vec<(usize, usize, u64, Arc<PullSource>)>,
    source: Option<Arc<PullSource>>,
    /// When a source last could not be had (ms, `crate::host::now_ms`).
    tried: u64,
    /// In [`PULLING`].
    listed: bool,
}

/// `VICTORY_COPY_PULL=1`.
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        let on = std::env::var_os("VICTORY_COPY_PULL").is_some_and(|v| v == "1");
        if on {
            tracing::info!(
                min_mb = least() >> 20,
                "refreshes of big copies in the card's memory have the card pull the changed runs from the title's pages (VICTORY_COPY_PULL)"
            );
        }
        on
    })
}

/// `VICTORY_COPY_PULL_MIN_MB`, in bytes.
fn least() -> u64 {
    static MIN: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *MIN.get_or_init(|| std::env::var("VICTORY_COPY_PULL_MIN_MB").ok().and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(64) << 20)
}

/// Copies with pulls queued.
static PULLING: Mutex<Vec<Weak<Shadow>>> = Mutex::new(Vec::new());

/// Since the last line: bytes pulled, their runs; bytes a refresh took by
/// CPU because declared ranges hold them; bytes copied into the CPU side
/// when a range was declared; bytes of copies in the card's memory copied by
/// the CPU and the nanoseconds of it; sources opened, refused.
static STATS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
const PULLED: usize = 0;
const RUNS: usize = 1;
const DECLINED: usize = 2;
const RESYNCED: usize = 3;
const CPU_BYTES: usize = 4;
const CPU_NS: usize = 5;
const OPENED: usize = 6;
const REFUSED: usize = 7;

/// A copy into the CPU side of a copy in the card's memory: `bytes` in
/// `ns`, for the line's estimate of what the pulls save.
pub(super) fn cpu_copied(bytes: usize, ns: u64) {
    STATS[CPU_BYTES].fetch_add(bytes as u64, Relaxed);
    STATS[CPU_NS].fetch_add(ns, Relaxed);
}

/// Adds `[from, to)` to `set`.
fn add(set: &mut Vec<(usize, usize)>, from: usize, to: usize) {
    let at = set.partition_point(|r| r.1 < from);
    let past = set.partition_point(|r| r.0 <= to);
    if at < past {
        let (a, b) = (set[at].0.min(from), set[past - 1].1.max(to));
        set.splice(at..past, [(a, b)]);
    } else {
        set.insert(at, (from, to));
    }
}

/// Whether `set` touches `[from, to)`.
fn overlaps(set: &[(usize, usize)], from: usize, to: usize) -> bool {
    let at = set.partition_point(|r| r.1 <= from);
    set.get(at).is_some_and(|r| r.0 < to)
}

/// Whether one range of `set` holds `[from, to)`.
fn holds(set: &[(usize, usize)], from: usize, to: usize) -> bool {
    let at = set.partition_point(|r| r.1 < to);
    set.get(at).is_some_and(|r| r.0 <= from)
}

/// Takes `[from, to)` out of `set`: what it held of it.
fn take_out(set: &mut Vec<(usize, usize)>, from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut kept = Vec::with_capacity(set.len() + 1);
    for &(a, b) in set.iter() {
        if b <= from || a >= to {
            kept.push((a, b));
            continue;
        }
        out.push((a.max(from), b.min(to)));
        if a < from {
            kept.push((a, from));
        }
        if b > to {
            kept.push((to, b));
        }
    }
    *set = kept;
    out
}

/// Whether diagnostics that read a copy's CPU side are on.
fn side_read() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    crate::host::upcheck::on() || *ON.get_or_init(|| std::env::var_os("VICTORY_REFRESH_CHECK").is_some_and(|v| v == "1"))
}

impl Shadow {
    /// Whether this copy's refreshes may pull at all.
    fn pull_eligible(&self) -> bool {
        on() && self.len >= least()
            && self.card.is_some()
            && self.place.is_none()
            && !self.window
            && !self.mapped
            && self.watched.load(Relaxed) == GUARDED
            && !self.changes_only.load(Relaxed)
            && !super::send_changed()
            && !side_read()
            && self.card.as_ref().is_some_and(|c| c.me.get().is_some())
    }

    /// The source this copy pulls from, opened on the section span its
    /// title memory's views show now, if one can be had.
    fn pull_source(&self, p: &mut Pull) -> Option<Arc<PullSource>> {
        if let Some(source) = &p.source {
            if !source.gone.load(std::sync::atomic::Ordering::Acquire) {
                return Some(source.clone());
            }
            p.source = None;
        }
        let now = crate::host::now_ms();
        if p.tried != 0 && now < p.tried + 1000 {
            return None;
        }
        p.tried = now;
        let at = self.start as usize & !(PAGE - 1);
        let end = (self.start + self.len) as usize;
        let runs = crate::inplace::section_runs(at, end.next_multiple_of(PAGE) - at)?;
        let section = runs.first()?.2;
        if runs.iter().any(|r| r.2 != section) {
            STATS[REFUSED].fetch_add(1, Relaxed);
            return None;
        }
        let lo = runs.iter().map(|r| r.3).min()?;
        let hi = runs.iter().map(|r| r.3 + r.1 as u64).max()?;
        // Scattered over much more of the section than the copy: not worth
        // locking that much into memory.
        if hi - lo > 2 * self.len + PAGE as u64 {
            STATS[REFUSED].fetch_add(1, Relaxed);
            return None;
        }
        let host = crate::host::host()?;
        match crate::inplace::pull_source(&host.device, section, lo, hi - lo) {
            Ok(source) => {
                STATS[OPENED].fetch_add(1, Relaxed);
                tracing::info!(
                    copy = format_args!("{:#x}+{:#x}", self.start, self.len),
                    section = format_args!("{section:#x}"),
                    bytes = hi - lo,
                    "a copy in the card's memory pulls from the title's pages (VICTORY_COPY_PULL)"
                );
                p.source = Some(source.clone());
                p.tried = 0;
                Some(source)
            }
            Err(why) => {
                if STATS[REFUSED].fetch_add(1, Relaxed) < 4 {
                    tracing::warn!(copy = format_args!("{:#x}+{:#x}", self.start, self.len), why, "no source to pull from: copied by the CPU (VICTORY_COPY_PULL)");
                }
                None
            }
        }
    }

    /// A refresh takes title memory `[from, to)` (inside the copy): whether
    /// the card is to pull it ([`self`]), queued here. Otherwise the CPU
    /// copies it, as before.
    pub(super) fn pull_take(&self, from: usize, to: usize) -> bool {
        if from >= to || !self.pull_eligible() {
            return false;
        }
        let mut p = self.pull.lock().unwrap_or_else(|e| e.into_inner());
        if overlaps(&p.declared, from, to) {
            STATS[DECLINED].fetch_add((to - from) as u64, Relaxed);
            return false;
        }
        let Some(source) = self.pull_source(&mut p) else {
            return false;
        };
        let Some(runs) = crate::inplace::section_runs(from, to - from) else {
            return false;
        };
        let inside = |r: &(usize, usize, usize, u64)| r.2 == source.section && r.3 >= source.offset && r.3 + r.1 as u64 <= source.offset + source.bytes;
        if !runs.iter().all(inside) {
            return false;
        }
        for &(at, n, _, offset) in &runs {
            p.queued.push((at, at + n, offset - source.offset, source.clone()));
        }
        add(&mut p.stale, from, to);
        if !p.listed {
            p.listed = true;
            if let Some(me) = self.card.as_ref().and_then(|c| c.me.get()) {
                PULLING.lock().unwrap_or_else(|e| e.into_inner()).push(me.clone());
            }
        }
        STATS[PULLED].fetch_add((to - from) as u64, Relaxed);
        STATS[RUNS].fetch_add(runs.len() as u64, Relaxed);
        true
    }

    /// Title memory `[address, address + len)` of the copy is declared
    /// written, or looked at on the card: never pulled from now on, and what
    /// was pulled of it goes into the CPU side and up to the card as before,
    /// in time for the submission whose shaders it is declared for.
    pub(crate) fn pull_declare(&self, address: usize, len: usize) {
        if !on() || self.card.is_none() || len == 0 {
            return;
        }
        let (start, end) = (self.start as usize, (self.start + self.len) as usize);
        let from = (address & !(PAGE - 1)).max(start);
        let to = address.saturating_add(len).next_multiple_of(PAGE).min(end);
        if from >= to {
            return;
        }
        let resync = {
            let mut p = self.pull.lock().unwrap_or_else(|e| e.into_inner());
            if holds(&p.declared, from, to) {
                return;
            }
            add(&mut p.declared, from, to);
            let mut resync = take_out(&mut p.stale, from, to);
            // Pulls of it not recorded yet go, whole: the CPU takes them.
            let mut dropped = Vec::new();
            p.queued.retain(|q| {
                let keep = q.1 <= from || q.0 >= to;
                if !keep {
                    dropped.push((q.0, q.1));
                }
                keep
            });
            for (a, b) in dropped {
                resync.extend(take_out(&mut p.stale, a, b));
                resync.push((a, b));
            }
            resync.sort_unstable();
            let mut joined: Vec<(usize, usize)> = Vec::new();
            for (a, b) in resync {
                match joined.last_mut() {
                    Some(last) if a <= last.1 => last.1 = last.1.max(b),
                    _ => joined.push((a, b)),
                }
            }
            joined
        };
        for (a, b) in resync {
            STATS[RESYNCED].fetch_add((b - a) as u64, Relaxed);
            self.copy(a, b);
        }
    }
}

/// What the card pulls for one copy from one source: (offset in the copy,
/// offset in the source, bytes).
pub(crate) struct Pulls {
    pub(crate) shadow: Arc<Shadow>,
    pub(crate) source: Arc<PullSource>,
    pub(crate) runs: Vec<(u64, u64, u64)>,
}

/// Every pull queued, taken, for the list that brings the copies up to date.
/// Call before the copies' changed ranges are taken (`card_dirty`): a pull
/// whose source is gone is copied by the CPU here, and goes up with them.
pub(crate) fn take_all() -> Vec<Pulls> {
    if !on() {
        return Vec::new();
    }
    let listed = std::mem::take(&mut *PULLING.lock().unwrap_or_else(|e| e.into_inner()));
    let mut out: Vec<Pulls> = Vec::new();
    for weak in listed {
        let Some(shadow) = weak.upgrade() else {
            continue;
        };
        let queued = {
            let mut p = shadow.pull.lock().unwrap_or_else(|e| e.into_inner());
            p.listed = false;
            std::mem::take(&mut p.queued)
        };
        let start = shadow.start as usize;
        let mut cpu: Vec<(usize, usize)> = Vec::new();
        for (from, to, at, source) in queued {
            if source.gone.load(std::sync::atomic::Ordering::Acquire) {
                cpu.push((from, to));
                continue;
            }
            let run = ((from - start) as u64, at, (to - from) as u64);
            match out.iter_mut().find(|o| Arc::ptr_eq(&o.shadow, &shadow) && Arc::ptr_eq(&o.source, &source)) {
                Some(o) => o.runs.push(run),
                None => out.push(Pulls { shadow: shadow.clone(), source, runs: vec![run] }),
            }
        }
        if !cpu.is_empty() {
            let mut p = shadow.pull.lock().unwrap_or_else(|e| e.into_inner());
            for &(a, b) in &cpu {
                take_out(&mut p.stale, a, b);
            }
            drop(p);
            for (a, b) in cpu {
                shadow.copy(a, b);
            }
        }
    }
    out
}

/// The line, once a second while the switch is on.
pub(crate) fn line(frames: f64) {
    if !on() {
        return;
    }
    let s: [f64; 8] = std::array::from_fn(|i| STATS[i].swap(0, Relaxed) as f64 / frames);
    // What our CPU would have spent on the pulled bytes, at the rate it
    // copied the others into copies in the card's memory.
    let saved = if s[CPU_BYTES] > 0.0 { s[PULLED] * s[CPU_NS] / s[CPU_BYTES] / 1e6 } else { 0.0 };
    tracing::info!(
        "pulls per frame (VICTORY_COPY_PULL): {:.1} MB pulled by the card in {:.0} runs (about {saved:.2} ms of CPU copying saved); \
         {:.1} MB copied by the CPU into copies in the card's memory ({:.2} ms), {:.1} MB of it in ranges shaders write, {:.1} MB taken \
         back into the CPU side when declared; sources opened {:.2}, refused {:.2}",
        s[PULLED] / 1e6,
        s[RUNS],
        s[CPU_BYTES] / 1e6,
        s[CPU_NS] / 1e6,
        s[DECLINED] / 1e6,
        s[RESYNCED] / 1e6,
        s[OPENED],
        s[REFUSED],
    );
}
