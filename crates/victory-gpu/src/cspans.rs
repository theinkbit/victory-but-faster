//! The constants heap refreshed by the spans a submission's draws and
//! dispatches reference (`VICTORY_CONSTANTS_SPANS=1`; off by default).
//!
//! The title's constants heap (one physically mapped region of some 174 MB,
//! `crate::inplace::constants_like`) is seen written only by the write
//! guards, a 64 KiB block at a time, and a submission's refreshes of its
//! copy are merged into one span per copy (`host::Batch`): every block the
//! guards found written inside that span was copied whole, ~10.9 MB a frame
//! on the submitting thread (memory class stats, log
//! foxhound-20261129-065544). Constant buffers are small and densely packed,
//! and the title rewrites a ring slot only after its fence says the card is
//! done with it.
//!
//! With the switch on, a submission first notes every range its lists
//! refresh of such a copy ([`begin`], the ranges each `Step::Refresh` and
//! refresh set member names: a constant buffer view's size, a root CBV's
//! 64 KiB window, which is the size the translated shaders declare, a raw
//! view's whole extent). Its refreshes of the copy then take, of each
//! written block, only the bytes those ranges hold (`Shadow::copy_stale`):
//!
//! - a block a reference covers whole is copied whole and noted taken, as
//!   before;
//! - of a block referenced in part, the referenced bytes; they are kept as
//!   taken after that asking, so a later reference of the same bytes copies
//!   nothing until the guards find the block written again;
//! - a written block no reference of the submission holds stays written
//!   (its guard state is left as it is) and is copied when referenced, or
//!   whole by the first refresh whose span holds it once it has waited
//!   [`net_frames`] frames (`VICTORY_CONSTANTS_SPANS_FRAMES`, default 2; 0
//!   never).
//!
//! A refresh of the copy outside a submission's note (none is open for it)
//! copies whole, as before. Nothing else changes: the asking, the guards,
//! the shaders and the caches are as they were.

use std::sync::Mutex;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering::Relaxed;

/// `VICTORY_CONSTANTS_SPANS` (off by default; `1` on).
pub(crate) fn on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_CONSTANTS_SPANS").is_some_and(|v| v == "1"))
}

/// Frames a written block may wait unreferenced inside a refreshed span
/// before it is copied whole all the same (`VICTORY_CONSTANTS_SPANS_FRAMES`,
/// default 2; 0: never).
pub(crate) fn net_frames() -> u64 {
    static N: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("VICTORY_CONSTANTS_SPANS_FRAMES").ok().and_then(|v| v.parse().ok()).unwrap_or(2))
}

/// A copy's referenced ranges, for one open submission.
struct Noted {
    submission: u64,
    copy: u64,
    /// Sorted, apart (not touching).
    ranges: Vec<(usize, usize)>,
}

/// The ranges of the submissions being prepared now.
static BOOK: Mutex<Vec<Noted>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(1);

/// A submission's note; taken out of the book when dropped.
pub(crate) struct Submission(u64);

impl Drop for Submission {
    fn drop(&mut self) {
        if self.0 != 0 {
            BOOK.lock().unwrap_or_else(|e| e.into_inner()).retain(|n| n.submission != self.0);
        }
    }
}

/// Notes `refs` (copy number, from, to), every range a submission's lists
/// refresh of copies in the constants heap, until the returned note drops.
pub(crate) fn begin(mut refs: Vec<(u64, usize, usize)>) -> Submission {
    if refs.is_empty() {
        return Submission(0);
    }
    let submission = NEXT.fetch_add(1, Relaxed);
    refs.sort_unstable();
    let mut noted: Vec<Noted> = Vec::new();
    let mut i = 0;
    while i < refs.len() {
        let copy = refs[i].0;
        let n = refs[i..].partition_point(|r| r.0 == copy);
        let ranges = union(refs[i..i + n].iter().map(|r| (r.1, r.2)).collect());
        noted.push(Noted { submission, copy, ranges });
        i += n;
    }
    BOOK.lock().unwrap_or_else(|e| e.into_inner()).extend(noted);
    Submission(submission)
}

/// The ranges of copy `copy` that the open submissions reference, cut to
/// `[from, to)`, sorted and apart; `None` if no open submission noted the
/// copy (its refresh is then whole, as before).
pub(crate) fn refs(copy: u64, from: usize, to: usize) -> Option<Vec<(usize, usize)>> {
    let book = BOOK.lock().unwrap_or_else(|e| e.into_inner());
    let mut found = false;
    let mut all = Vec::new();
    for n in book.iter().filter(|n| n.copy == copy) {
        found = true;
        all.extend(clip(&n.ranges, from, to));
    }
    drop(book);
    found.then(|| union(all))
}

/// `ranges` sorted and joined where they meet or touch; empty ones dropped.
pub(crate) fn union(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    ranges.retain(|r| r.0 < r.1);
    ranges.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
    for (a, b) in ranges {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// Of `ranges` (sorted, apart), what lies in `[from, to)`.
pub(crate) fn clip(ranges: &[(usize, usize)], from: usize, to: usize) -> Vec<(usize, usize)> {
    let first = ranges.partition_point(|r| r.1 <= from);
    ranges[first..]
        .iter()
        .take_while(|r| r.0 < to)
        .map(|&(a, b)| (a.max(from), b.min(to)))
        .filter(|r| r.0 < r.1)
        .collect()
}

/// `[from, to)` less `taken` (sorted, apart).
pub(crate) fn less(from: usize, to: usize, taken: &[(usize, usize)]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut at = from;
    for &(a, b) in clip(taken, from, to).iter() {
        if a > at {
            out.push((at, a));
        }
        at = at.max(b);
    }
    if at < to {
        out.push((at, to));
    }
    out
}

/// Since the last line: refreshes of the copy in span mode; blocks copied
/// in part by their spans; blocks copied whole because a reference held
/// them whole; blocks copied whole by the net; written blocks left for
/// later; bytes copied; bytes the whole-block path would have copied;
/// refreshes of a noted-for copy with no submission's note open
/// (copied whole), and their bytes; nanoseconds in span mode.
static STATS: [AtomicU64; 10] = [const { AtomicU64::new(0) }; 10];

/// What one refresh in span mode did.
#[derive(Default)]
pub(crate) struct Done {
    pub(crate) spans: u64,
    pub(crate) whole_referenced: u64,
    pub(crate) whole_net: u64,
    pub(crate) left: u64,
    pub(crate) bytes: u64,
    pub(crate) whole_bytes: u64,
    pub(crate) ns: u64,
}

pub(crate) fn done(d: &Done) {
    for (i, n) in [(0, 1), (1, d.spans), (2, d.whole_referenced), (3, d.whole_net), (4, d.left), (5, d.bytes), (6, d.whole_bytes), (9, d.ns)] {
        if n != 0 {
            STATS[i].fetch_add(n, Relaxed);
        }
    }
}

/// A refresh of `bytes` of a copy in the constants heap that no open note
/// knew: whole, as before.
pub(crate) fn unnoted(bytes: u64) {
    STATS[7].fetch_add(1, Relaxed);
    STATS[8].fetch_add(bytes, Relaxed);
}

/// Frames since the last line and when it was.
static FRAMES: Mutex<(f64, Option<std::time::Instant>)> = Mutex::new((0.0, None));

/// Beside the frame-rate line (`frames` since it was last said): a line of
/// its own every 5 s or so, per frame.
pub(crate) fn line(frames: f64) {
    if !on() || frames <= 0.0 {
        return;
    }
    let mut f = FRAMES.lock().unwrap_or_else(|e| e.into_inner());
    f.0 += frames;
    let began = *f.1.get_or_insert_with(std::time::Instant::now);
    if began.elapsed() < std::time::Duration::from_secs(5) {
        return;
    }
    let frames = f.0;
    *f = (0.0, Some(std::time::Instant::now()));
    drop(f);
    let s: [f64; 10] = std::array::from_fn(|i| STATS[i].swap(0, Relaxed) as f64 / frames);
    let mb = |v: f64| v / (1 << 20) as f64;
    tracing::info!(
        "constants heap by referenced spans per frame (VICTORY_CONSTANTS_SPANS=1, net after {} frames): {:.1} refreshes, \
         {:.1} blocks copied in part by their spans, {:.1} whole (a reference held them whole {:.1}, the net {:.1}), \
         {:.1} written blocks left for later; {:.2} MB copied where the whole-block path would have copied {:.2} MB; \
         fallbacks: {:.1} refreshes with no submission's note, whole ({:.2} MB); {:.2} ms in span mode",
        net_frames(),
        s[0],
        s[1],
        s[2] + s[3],
        s[2],
        s[3],
        s[4],
        mb(s[5]),
        mb(s[6]),
        s[7],
        mb(s[8]),
        s[9] / 1e6,
    );
}

#[cfg(test)]
mod tests {
    use super::{clip, less, union};

    #[test]
    fn ranges_join_cut_and_subtract() {
        let u = union(vec![(40, 50), (0, 10), (10, 20), (5, 8), (30, 30), (45, 60)]);
        assert_eq!(u, [(0, 20), (40, 60)]);
        assert_eq!(clip(&u, 15, 45), [(15, 20), (40, 45)]);
        assert_eq!(clip(&u, 20, 40), []);
        assert_eq!(less(0, 70, &u), [(20, 40), (60, 70)]);
        assert_eq!(less(42, 58, &u), []);
        assert_eq!(less(10, 30, &[(0, 12), (25, 26)]), [(12, 25), (26, 30)]);
    }
}
