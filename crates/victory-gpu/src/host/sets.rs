//! Refresh sets (`VICTORY_REFRESH_SET=1`; off by default): one step for the
//! copies of title memory by address that a list brings up to date, instead
//! of one for each. The design is Kemerd's (Kemerd/VIctory-NVIDIA-RT d06b7ab
//! and 8b40230), ported onto this tree's walks.
//!
//! `Memory::bring_up` (memory.rs) pushed one `Step::Refresh` for the
//! directory and for each numbered copy (some 245) to every list that
//! touches by-address memory, about 191 lists a frame, and every walk over a
//! submission's steps went over all of them. With the switch a list holds
//! one `Step::RefreshSet` instead: an immutable [`CopySet`], shared by every
//! list while the number of copies stays the same (copies are only ever
//! added, and a copy's span does not change).
//!
//! The old form is exactly the naive expansion: every occurrence of a set
//! stands for every member, in member order, each as
//! `Step::Refresh(shadow, at, len)`. The new form skips a repeat where a
//! repeat cannot change the answer. A refresh is idempotent: a range that is
//! already in a batch, or covered by what was refreshed ahead, adds nothing.
//! So a read-only walk takes a set once ([`Once`]; cleared where a repeat
//! can matter, a new part for the front's walk), and a batch re-adds only
//! the members that something invalidated since it last took the set
//! ([`Seen`]).
//!
//! `VICTORY_REFRESH_SET_CHECK=1` (which turns the sets on too) runs the
//! walks both ways at the start of each submission ([`begin`]) and takes the
//! naive form for that submission if they disagree; a batch also looks at
//! every member it leaves out, and adds one that is not known to be clean.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::*;
use crate::shadow::Shadow;

/// Whether lists hold refresh sets (`VICTORY_REFRESH_SET=1`, or the check
/// below, which turns them on too so that there is something to check).
/// Read once; unset, every list holds the one step per copy it always did.
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_REFRESH_SET") || check())
}

/// Whether each submission's walks are run both ways and compared
/// (`VICTORY_REFRESH_SET_CHECK=1`). Read once. It does the naive walk over
/// every occurrence of every set, so it is slow by design.
pub(crate) fn check() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_REFRESH_SET_CHECK"))
}

/// One range of a set: what `Step::Refresh(shadow, at, len)` would have been.
pub(crate) struct Member {
    pub(crate) shadow: Arc<Shadow>,
    pub(crate) at: usize,
    pub(crate) len: usize,
}

/// The copies of the memory module, as one immutable list of ranges, made
/// for a number of copies and shared by every list while that number holds.
pub(crate) struct CopySet {
    copies: usize,
    members: Vec<Member>,
    index: Index,
}

impl CopySet {
    /// A set of `members`, made when the memory module had `copies` copies.
    pub(crate) fn new(copies: usize, members: Vec<Member>) -> CopySet {
        // (A member that is empty or wraps gets an empty span, which no
        // range overlaps.)
        let spans: Vec<(usize, usize)> = members.iter().map(|m| (m.at, m.at.saturating_add(m.len))).collect();
        COUNTS[REBUILDS].fetch_add(1, Ordering::Relaxed);
        CopySet {
            copies,
            index: Index::new(&spans),
            members,
        }
    }

    /// The number of copies the memory module had when this was made.
    pub(crate) fn copies(&self) -> usize {
        self.copies
    }

    /// The ranges, in the order the naive form has them.
    pub(crate) fn members(&self) -> &[Member] {
        &self.members
    }

    /// A number for the set that is its own while it lives: its address (it
    /// lives in an `Arc`, which does not move it).
    pub(crate) fn id(&self) -> usize {
        std::ptr::from_ref(self) as usize
    }
}

/// The members of a set by the title addresses they cover, so that the ones
/// a range touches are found without going over all of them.
struct Index {
    /// (from, to) per member, in member order.
    spans: Vec<(usize, usize)>,
    /// Member numbers sorted by (from, number).
    order: Vec<usize>,
    /// For `order`, the largest `to` up to and including each place.
    reach: Vec<usize>,
}

impl Index {
    fn new(spans: &[(usize, usize)]) -> Index {
        let mut order: Vec<usize> = (0..spans.len()).collect();
        order.sort_unstable_by_key(|&n| (spans[n].0, n));
        let mut top = 0usize;
        let reach = order
            .iter()
            .map(|&n| {
                top = top.max(spans[n].1);
                top
            })
            .collect();
        Index {
            spans: spans.to_vec(),
            order,
            reach,
        }
    }

    /// Calls `each` with every member whose nonempty span overlaps
    /// `[from, to)`, once each, in start order.
    fn overlapping(&self, from: usize, to: usize, mut each: impl FnMut(usize)) {
        if from >= to {
            return;
        }
        // Members may lie inside one another, so the ends are not sorted:
        // the running maximum says where the first span that can still reach
        // `from` is, and from there each is tested until one starts at `to`.
        let first = self.reach.partition_point(|&r| r <= from);
        for &n in &self.order[first..] {
            let (a, b) = self.spans[n];
            if a >= to {
                break;
            }
            if a < b && from < b {
                each(n);
            }
        }
    }
}

thread_local! {
    /// The old form for the rest of the submission this thread prepares.
    static NAIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the submission this thread is preparing takes every occurrence of
/// a set as every member (the old form). Only [`begin`] changes it.
pub(super) fn naive() -> bool {
    NAIVE.with(|n| n.get())
}

/// The sets a walk over a submission's steps has taken.
#[derive(Default)]
pub(super) struct Once {
    ids: Vec<usize>,
}

impl Once {
    /// Whether this is the first time the walk meets `set`: its members are
    /// taken then and not again. Always true in the old form.
    pub(super) fn first(&mut self, set: &CopySet) -> bool {
        if naive() {
            return true;
        }
        let id = set.id();
        if self.ids.contains(&id) {
            COUNTS[SKIPPED].fetch_add(set.members.len() as u64, Ordering::Relaxed);
            return false;
        }
        self.ids.push(id);
        true
    }

    /// Forgets the sets taken: a point where a repeat matters has come.
    pub(super) fn clear(&mut self) {
        self.ids.clear();
    }
}

/// What a step refreshes, as (copy, address, bytes): the one range of a
/// `Step::Refresh`, the members of a `Step::RefreshSet` the first time the
/// walk (`once`) meets it, nothing for a repeat or any other step.
pub(super) fn refreshes<'a>(step: &'a Step, once: &mut Once) -> impl Iterator<Item = (&'a Arc<Shadow>, usize, usize)> + use<'a> {
    let one = match step {
        Step::Refresh(shadow, at, len) => Some((shadow, *at, *len)),
        _ => None,
    };
    let members: &'a [Member] = match step {
        Step::RefreshSet(set) if once.first(set) => set.members(),
        _ => &[],
    };
    one.into_iter().chain(members.iter().map(|m| (&m.shadow, m.at, m.len)))
}

/// The members of `set` if the walk (`once`) meets it for the first time.
pub(super) fn first_members<'a>(set: &'a CopySet, once: &mut Once) -> &'a [Member] {
    if once.first(set) { set.members() } else { &[] }
}

/// What a batch knows of the sets it took: which members of each it must add
/// again because something since made their refresh stale.
#[derive(Default)]
pub(super) struct Seen {
    /// Per set (id), how many entries of `dropped` there were when its
    /// members were last added.
    at: Vec<(usize, usize)>,
    /// Ranges of title addresses, in time order, over which a member's
    /// refresh no longer holds.
    dropped: Vec<(usize, usize)>,
}

/// A range that stands for all of title memory.
const EVERYTHING: (usize, usize) = (0, usize::MAX);

impl Seen {
    /// Refreshes of `[from, to)` no longer hold (a title write, a copy given
    /// to shaders).
    pub(super) fn dropped(&mut self, from: usize, to: usize) {
        if from < to && !self.at.is_empty() {
            self.dropped.push((from, to));
        }
    }

    /// No refresh holds any more.
    pub(super) fn dropped_all(&mut self) {
        // (Recorded even right after another: a set taken between the two
        // learns from the second that what came since is stale again.)
        if !self.at.is_empty() {
            self.dropped.push(EVERYTHING);
        }
    }

    /// Forgets everything: the batch starts a submission.
    pub(super) fn clear(&mut self) {
        self.at.clear();
        self.dropped.clear();
    }

    /// The members (places in `set.members()`) the batch must add now.
    pub(super) fn due(&mut self, set: &CopySet) -> Vec<usize> {
        let count = set.members.len();
        let due = self.due_in(set.id(), count, &set.index);
        COUNTS[SETS].fetch_add(1, Ordering::Relaxed);
        COUNTS[ADDED].fetch_add(due.len() as u64, Ordering::Relaxed);
        COUNTS[LEFT_OUT].fetch_add(count.saturating_sub(due.len()) as u64, Ordering::Relaxed);
        due
    }

    fn due_in(&mut self, id: usize, count: usize, index: &Index) -> Vec<usize> {
        // The old form adds every member every time.
        if naive() {
            return (0..count).collect();
        }
        let now = self.dropped.len();
        let since = match self.at.iter_mut().find(|e| e.0 == id) {
            Some(e) => std::mem::replace(&mut e.1, now),
            None => {
                self.at.push((id, now));
                return (0..count).collect();
            }
        };
        let gone = &self.dropped[since.min(now)..];
        if gone.is_empty() {
            return Vec::new();
        }
        if gone.contains(&EVERYTHING) {
            return (0..count).collect();
        }
        let mut due = Vec::new();
        for &(from, to) in gone {
            index.overlapping(from, to, |n| due.push(n));
        }
        due.sort_unstable();
        due.dedup();
        due
    }
}

/// Since the last frame line: set steps a batch met, members it added,
/// members it left out as still done, mismatches the check found, sets made
/// (rebuilds), member visits the read-only walks skipped as repeats, and
/// with the check the nanoseconds of the compared walks in each form.
static COUNTS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
const SETS: usize = 0;
const ADDED: usize = 1;
const LEFT_OUT: usize = 2;
const MISMATCHES: usize = 3;
const REBUILDS: usize = 4;
const SKIPPED: usize = 5;
const NS_SETS: usize = 6;
const NS_NAIVE: usize = 7;

/// Counts a difference the check found between the two forms, and says
/// what it was for the first eight and then at powers of two.
pub(crate) fn mismatch(what: &str, detail: std::fmt::Arguments) {
    let n = COUNTS[MISMATCHES].fetch_add(1, Ordering::Relaxed) + 1;
    if n <= 8 || n.is_power_of_two() {
        tracing::warn!(
            "refresh sets (VICTORY_REFRESH_SET_CHECK=1): mismatch {n}, {what}: {detail}; this submission takes every member of every set"
        );
    }
}

/// The first place two lists differ, for a mismatch's line.
fn first_difference<T: std::fmt::Debug + PartialEq>(sets: &[T], plain: &[T]) -> String {
    let at = sets.iter().zip(plain).position(|(a, b)| a != b).unwrap_or(sets.len().min(plain.len()));
    format!(
        "{} entries with sets against {} naive, first difference at {at}: {:?} against {:?}",
        sets.len(),
        plain.len(),
        sets.get(at),
        plain.get(at)
    )
}

/// Called by `Host::submit_as` once per submission, right after it takes
/// the submission lock. Without the check it only makes sure the submission
/// takes the new form. With it, runs the read-only walks that the sets
/// change both ways over `runs` (`parts`: the lists a part begins at) and
/// takes the new form only if the results are equal.
pub(super) fn begin(runs: &[&HostList], parts: &[usize]) {
    NAIVE.with(|n| n.set(false));
    if !check() || !on() {
        return;
    }
    type Spans = Vec<(usize, usize, usize)>;
    // Per form: the span per copy (copy_spans), the front's spans
    // (refresh_front), the spans refreshed ahead of writes (refresh_ahead),
    // the refreshes the card's plan is told of (does_of), and whether a
    // refresh reads another copy of what a flight copies (copied_read).
    let mut results: Vec<(Spans, Spans, Spans, Spans, bool)> = Vec::with_capacity(2);
    let flying = card_steps::copies(&super::line());
    for naive_form in [false, true] {
        NAIVE.with(|n| n.set(naive_form));
        let started = std::time::Instant::now();
        let mut batch = Batch::default();
        batch.copy_spans(runs);
        let spans: Spans = batch.spans.iter().map(|s| (Arc::as_ptr(&s.0) as usize, s.1, s.2)).collect();
        let mut touches = Vec::new();
        front_touches(runs, parts, &mut touches, |_| {});
        let front = front_spans(touches.into_iter());
        let mut copies = ByCopy::default();
        let mut ahead = written_spans(ahead_touches(runs, &mut copies, |_, _| false).into_iter());
        ahead.sort_unstable();
        let does = card_steps::refresh_does(runs);
        let copied = card_steps::copied_read(&flying, runs);
        COUNTS[if naive_form { NS_NAIVE } else { NS_SETS }].fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
        results.push((spans, front, ahead, does, copied));
    }
    let (sets, plain) = (&results[0], &results[1]);
    let mut differs = false;
    for (what, a, b) in [
        ("the span per copy (copy_spans)", &sets.0, &plain.0),
        ("the front's spans (refresh_front)", &sets.1, &plain.1),
        ("the spans refreshed ahead of writes (refresh_ahead)", &sets.2, &plain.2),
        ("the refreshes the card's plan is told of (does_of)", &sets.3, &plain.3),
    ] {
        if a != b {
            mismatch(what, format_args!("{}", first_difference(a, b)));
            differs = true;
        }
    }
    if sets.4 != plain.4 {
        mismatch("a refresh of another copy of a flight's copy (copied_read)", format_args!("{} against {}", sets.4, plain.4));
        differs = true;
    }
    NAIVE.with(|n| n.set(differs));
}

/// The frame line for the sets, per frame, and the counters back to zero.
/// Nothing is said when nothing was counted.
pub(super) fn line(frames: f64) {
    let frames = frames.max(1.0);
    let c: [f64; 8] = std::array::from_fn(|i| COUNTS[i].swap(0, Ordering::Relaxed) as f64 / frames);
    if c[SETS] + c[MISMATCHES] + c[SKIPPED] <= 0.0 {
        return;
    }
    let timed = if check() {
        format!(
            "; the compared walks took {:.2} ms with sets, {:.2} naive (VICTORY_REFRESH_SET_CHECK=1)",
            c[NS_SETS] / 1e6,
            c[NS_NAIVE] / 1e6
        )
    } else {
        String::new()
    };
    tracing::info!(
        "refresh sets per frame (VICTORY_REFRESH_SET=1): {:.0} set steps met by batches, {:.0} members added, {:.0} left out as still \
         done, {:.0} member visits of read-only walks skipped as repeats, {:.1} sets made, {:.0} mismatches{timed}",
        c[SETS],
        c[ADDED],
        c[LEFT_OUT],
        c[SKIPPED],
        c[REBUILDS],
        c[MISMATCHES]
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(index: &Index, from: usize, to: usize) -> Vec<usize> {
        let mut out = Vec::new();
        index.overlapping(from, to, |n| out.push(n));
        out
    }

    #[test]
    fn the_index_finds_nested_and_overlapping_members_but_not_touching_ones() {
        let index = Index::new(&[(0, 100), (10, 20), (30, 40), (200, 300), (5, 5)]);
        assert_eq!(found(&index, 15, 16), [0, 1]);
        assert_eq!(found(&index, 50, 60), [0]);
        assert_eq!(found(&index, 0, 1000), [0, 1, 2, 3]);
        assert_eq!(found(&index, 100, 200), Vec::<usize>::new());
        assert_eq!(found(&index, 20, 20), Vec::<usize>::new());
    }

    #[test]
    fn a_batch_adds_a_set_whole_once_then_what_was_dropped_since() {
        let (mut seen, index) = (Seen::default(), Index::new(&[(0, 10), (10, 20), (20, 30)]));
        assert_eq!(seen.due_in(1, 3, &index), [0, 1, 2]);
        assert_eq!(seen.due_in(1, 3, &index), Vec::<usize>::new());
        seen.dropped(5, 12);
        seen.dropped(7, 7);
        assert_eq!(seen.due_in(1, 3, &index), [0, 1]);
        assert_eq!(seen.due_in(2, 3, &index), [0, 1, 2]);
        seen.dropped_all();
        assert_eq!(seen.due_in(1, 3, &index), [0, 1, 2]);
        assert_eq!(seen.due_in(1, 3, &index), Vec::<usize>::new());
        seen.clear();
        assert_eq!(seen.due_in(1, 3, &index), [0, 1, 2]);
    }

    #[test]
    fn a_walk_takes_a_set_once_until_cleared() {
        let (a, b) = (CopySet::new(0, Vec::new()), CopySet::new(0, Vec::new()));
        let mut once = Once::default();
        assert!(once.first(&a));
        assert!(!once.first(&a));
        assert!(once.first(&b));
        once.clear();
        assert!(once.first(&a));
    }
}
