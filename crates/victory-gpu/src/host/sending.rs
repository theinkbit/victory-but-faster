//! The second stage of sending a submission ahead (`VICTORY_SEND_THREAD=1`;
//! off by default; only with the relay at its second stage and
//! `VICTORY_SEND_OWN`): a thread of its own records the lists of ours that a
//! submission's copies in the card's memory need and sends everything to the
//! queue, while the submitting thread prepares the next submission.
//!
//! The submitting thread (`victory-submit` with `VICTORY_ASYNC_SUBMIT`) did
//! all of it: 57-62 ms a frame, the card idle some 16 ms a frame behind it,
//! of which about 6 ms were the sync list recorded and executed, the compare
//! recorded, the wait for the heaps' records and the lists sent
//! (`Host::submit`). Those need nothing the next submission's preparing
//! reads: the sync list is recorded from bytes taken out of the copies' CPU
//! sides already (`send::take`), the compare from the plan's ranges.
//!
//! What the submitting thread still does for a submission, in order, under
//! the submission lock: everything up to and including what is taken on the
//! CPU (`Host::card_take`, the placed copies' bytes noted); the fence value
//! signalled behind it; its flight put in [`LINE`] as before, with its
//! declared ranges, lists and bottom-of-pipe writes. So the next
//! submission's checks (`late_blocked`, `Host::card_steps` and what flights
//! hold, `late_met_known`, a signal that goes behind it) see it in the air
//! exactly as if it had been sent. What this thread does, one job at a
//! time, in the order they come: the lists recorded (`Host::card_record`),
//! the sync list to the queue under [`QUEUE_ORDER`], whose count it raises
//! to the job's send number then; the lists of ours given to the flight to
//! give back when it lands; the wait for the heaps' records and the slots
//! that waited for a texture made; the lists to the queue and the fence
//! signalled; and the line told that the flight is on the queue
//! (`Line::target`, `Line::sending`).
//!
//! Why that holds:
//!
//! - A flight cannot land before this thread has sent it: it lands when the
//!   host's fence reaches its value, which only this thread signals, and
//!   values are given and signalled in one order (a submission sent and
//!   waited for, or not sent by this thread, waits until it has sent
//!   everything: [`drain`], under the submission lock).
//! - Sends to copies in the card's memory are numbered when they are taken
//!   ([`number`]), but [`QUEUE_ORDER`] counts those on the queue, which is
//!   what a fetch of pieces on the drawing queue reads: a fetch is never told
//!   it ran behind a send that was not on the queue yet, and the bytes of
//!   such a send are left out of its merge (as on the copy queue).
//!   `Line::target`, what such a fetch says it ran behind, is raised here.
//! - What waits for nothing in the air (a settle, `flying`) waits for this
//!   thread too (`Line::sending`).
//! - This thread takes no lock a waiter for landings may hold: not the
//!   submission lock, and not the landed lists' reset (`land`), which the
//!   submitting thread still does.

use super::*;
use std::collections::VecDeque;
use std::sync::atomic::AtomicU64;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Instant;

/// One submission, prepared, for this thread.
pub(super) struct Job {
    /// The flight's number, as in [`LINE`].
    pub(super) number: u64,
    /// The value signalled on the host's fence behind it.
    pub(super) fence: u64,
    /// The number of its send to copies in the card's memory (0: none).
    pub(super) sent_as: u64,
    /// Its lists, in order; the compare goes behind them.
    pub(super) lists: Vec<Option<ID3D12CommandList>>,
    /// Where another call to the queue begins in `lists`.
    pub(super) cuts: Vec<usize>,
    /// What its copies in the card's memory took, to be recorded.
    pub(super) card: Option<CardTaken>,
    /// The round of the heaps' records it needs.
    pub(super) heaps: crate::descriptor::SyncedHeaps,
    /// The slots of its fills done on the card, to be made before its lists
    /// go to the queue (`VICTORY_STEPS_OFF=1`; why that is safe:
    /// `card_steps::Slots`).
    pub(super) slots: Option<card_steps::Slots>,
}

// SAFETY: D3D12 objects are free-threaded; a job is touched by the thread
// that made it and then, once taken out of the line, by this thread alone.
unsafe impl Send for Job {}

struct State {
    jobs: VecDeque<(Job, Instant)>,
    /// A job is being done.
    busy: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    jobs: VecDeque::new(),
    busy: false,
});
/// Something to do.
static WORK: Condvar = Condvar::new();
/// A job was done.
static DONE: Condvar = Condvar::new();

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The thread runs.
static LIVE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

thread_local! {
    static OURS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The sends to copies in the card's memory numbered so far, taken or on the
/// queue ([`QUEUE_ORDER`] counts those on the queue).
static TAKEN: AtomicU64 = AtomicU64::new(0);

/// The number of the next send to copies in the card's memory. By the
/// submitting thread, under the submission lock.
pub(super) fn number() -> u64 {
    TAKEN.fetch_add(1, Ordering::Relaxed) + 1
}

/// Whether submissions sent ahead are sent to the queue by this thread.
pub(super) fn on() -> bool {
    #[cfg(feature = "diagnostics")]
    {
        // (Timestamps and span lists of the diagnostics go to the queue
        // around each submission, by the submitting thread.)
        false
    }
    #[cfg(not(feature = "diagnostics"))]
    {
        static ON: OnceLock<bool> = OnceLock::new();
        *ON.get_or_init(|| {
            if std::env::var_os("VICTORY_SEND_THREAD").is_none_or(|v| v != "1") {
                return false;
            }
            if !relay_exact() || !send::own() || upcheck::on() || two_queues::on() {
                tracing::warn!(
                    "VICTORY_SEND_THREAD=1 needs the relay at its second stage and VICTORY_SEND_OWN, and neither \
                     VICTORY_UPCOPY_CHECK nor VICTORY_ASYNC_QUEUE: submissions are sent by the thread that prepares them"
                );
                return false;
            }
            started()
        })
    }
}

fn started() -> bool {
    let worker = || {
        use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL};
        // SAFETY: this thread's own priority.
        unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL) };
        crate::cores::keep_on_fast_cores("victory-send");
        OURS.set(true);
        let Some(host) = host() else {
            fail(format_args!("no host for the thread that sends submissions (VICTORY_SEND_THREAD=1)"));
        };
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| serve(host)));
        if ended.is_err() {
            // Nothing would ever reach the queue again.
            fail(format_args!("the thread that sends submissions panicked (VICTORY_SEND_THREAD=1)"));
        }
    };
    match std::thread::Builder::new().name("victory-send".into()).spawn(worker) {
        Ok(_) => {
            LIVE.store(true, Ordering::Release);
            tracing::info!(
                "submissions sent ahead go to the queue from a thread of their own, beside the submitting thread (VICTORY_SEND_THREAD=1)"
            );
            true
        }
        Err(e) => {
            tracing::warn!(error = %e, "no thread to send submissions: the submitting thread does");
            false
        }
    }
}

/// Hands `job` to the thread, behind those before it. Its flight is in
/// [`LINE`] already, counted in `Line::sending`.
pub(super) fn push(job: Job) {
    let mut state = state();
    state.jobs.push_back((job, Instant::now()));
    let depth = state.jobs.len() as u64 + u64::from(state.busy);
    drop(state);
    STATS[DEPTH].fetch_add(depth, Ordering::Relaxed);
    STATS[DEEPEST].fetch_max(depth, Ordering::Relaxed);
    WORK.notify_one();
}

/// Waits until everything handed to the thread is on the queue. Before
/// anything else goes to the host's queue or signals its fence; under the
/// submission lock, so nothing is handed to it meanwhile.
pub(super) fn drain() {
    if !LIVE.load(Ordering::Acquire) || OURS.get() {
        return;
    }
    let mut state = state();
    if state.jobs.is_empty() && !state.busy {
        return;
    }
    let began = Instant::now();
    let _waiting = crate::timeline::span("waiting for the sending thread");
    while !state.jobs.is_empty() || state.busy {
        state = DONE.wait(state).unwrap_or_else(|e| e.into_inner());
    }
    drop(state);
    STATS[DRAINS].fetch_add(1, Ordering::Relaxed);
    STATS[DRAINED].fetch_add(began.elapsed().as_nanos() as u64, Ordering::Relaxed);
}

fn serve(host: &'static Host) -> ! {
    loop {
        let (job, pushed) = {
            let mut state = state();
            let idle = Instant::now();
            while state.jobs.is_empty() {
                state = WORK.wait(state).unwrap_or_else(|e| e.into_inner());
            }
            STATS[IDLE].fetch_add(idle.elapsed().as_nanos() as u64, Ordering::Relaxed);
            let Some(next) = state.jobs.pop_front() else {
                continue;
            };
            state.busy = true;
            next
        };
        STATS[LAG].fetch_add(pushed.elapsed().as_nanos() as u64, Ordering::Relaxed);
        let began = Instant::now();
        host.send_job(job);
        STATS[BUSY].fetch_add(began.elapsed().as_nanos() as u64, Ordering::Relaxed);
        STATS[JOBS].fetch_add(1, Ordering::Relaxed);
        state().busy = false;
        DONE.notify_all();
    }
}

impl Host {
    /// Sends a prepared submission (see the module's text).
    fn send_job(&self, job: Job) {
        let Job {
            number,
            fence,
            sent_as,
            mut lists,
            cuts,
            card,
            heaps,
            slots,
        } = job;
        let mut part = Parted::begin(&PARTS);
        let recorded = match card {
            Some(taken) => Some(self.card_record(taken, sent_as, false, None, &mut part)),
            None => {
                if sent_as > 0 {
                    let mut order = QUEUE_ORDER.lock().unwrap_or_else(|e| e.into_inner());
                    *order = (*order).max(sent_as);
                }
                None
            }
        };
        if let Some(recorded) = recorded {
            if let Some(check) = &recorded.check {
                lists.push(Some(check.clone()));
            }
            // The lists of ours, to be given back when the flight lands
            // (which it cannot before its fence is signalled, below).
            let mut line = line();
            let plan = line.line.iter_mut().rev().find_map(|item| match item {
                Late::Run(flight) if flight.number == number => flight.card.as_mut(),
                _ => None,
            });
            match plan {
                Some(plan) => plan.recorded(recorded),
                None => {
                    drop(line);
                    // (Not reached.) Never given back: nobody knows when the
                    // card is done with them.
                    tracing::error!(number, "a flight's plan was not found in the line: its lists are kept for good");
                    std::mem::forget(recorded);
                }
            }
        }
        part.part(0);
        // The slots of the fills done on the card, before the lists that read
        // them go to the queue; while the heaps' records may still be made on
        // their threads (they write no dynamic slot, see `card_steps::Slots`).
        if let Some(slots) = slots {
            slots.make_sent();
        }
        part.part(8);
        let heaps_began = Instant::now();
        drop(heaps);
        if crate::heap_marks::on() {
            crate::heap_marks::heaps_waited(heaps_began.elapsed().as_nanos() as u64);
        }
        part.part(1);
        // The slots that waited for a texture's host copy, before the lists
        // that may read them run.
        crate::descriptor::make_waiting();
        part.part(2);
        // SAFETY: closed lists; the fence is ours, and its values are
        // signalled in order (see the module's text).
        let signalled = unsafe {
            let mut from = 0;
            for to in cuts.into_iter().chain([lists.len()]) {
                crate::host::wait_new_memory(&self.queue);
                self.queue.ExecuteCommandLists(&lists[from..to]);
                from = to;
            }
            self.queue.Signal(&self.fence, fence)
        };
        awake::sent(&self.device);
        self.card_sent();
        if let Err(e) = signalled {
            fail(format_args!("a submission sent ahead could not be followed by a signal ({e})"));
        }
        part.part(6);
        {
            let mut line = line();
            line.target = line.target.max(fence);
            line.sending = line.sending.saturating_sub(1);
        }
        // (Who waits for nothing in the air looks again.)
        LINE_LANDED.notify_all();
        part.part(7);
    }
}

/// Since the last frame-rate line: jobs done; nanoseconds this thread worked
/// and stood idle; nanoseconds from a job's handing over to its start; the
/// jobs waiting or being done when one was handed over (the sum of those
/// numbers, and the most); drains, and nanoseconds they waited.
static STATS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
const JOBS: usize = 0;
const BUSY: usize = 1;
const IDLE: usize = 2;
const LAG: usize = 3;
const DEPTH: usize = 4;
const DEEPEST: usize = 5;
const DRAINS: usize = 6;
const DRAINED: usize = 7;

/// Nanoseconds of the jobs by part ([`PART_NAMES`]; 3 to 5 are
/// `Host::card_record`'s).
static PARTS: [AtomicU64; 9] = [const { AtomicU64::new(0) }; 9];

const PART_NAMES: [&str; 9] = [
    "the lists of ours given to the flight",
    "waiting for the heaps' records",
    "the slots that waited for textures",
    "recording the sync list",
    "executing it",
    "recording the compare list",
    "sending the lists",
    "the line told",
    "the slots of fills done on the card (VICTORY_STEPS_OFF)",
];

/// For the frame-rate line: what moved off the submitting thread.
pub(super) fn log(frames: f64) {
    if !on() {
        return;
    }
    let s: [f64; 8] = std::array::from_fn(|i| STATS[i].swap(0, Ordering::Relaxed) as f64);
    let ms: [f64; 9] = std::array::from_fn(|i| PARTS[i].swap(0, Ordering::Relaxed) as f64 / 1e6 / frames);
    let parts: Vec<String> = PART_NAMES.iter().zip(ms).map(|(name, ms)| format!("{ms:.2} {name}")).collect();
    tracing::info!(
        "the sending thread per frame (VICTORY_SEND_THREAD=1): {:.1} submissions, {:.2} ms of work off the submitting thread: {}; \
         it stood idle {:.1} ms; a submission waited {:.2} ms for it on average, {:.1} were with it when one was handed over \
         (at most {:.0}); {:.2} ms in {:.2} waits for it to be done (by what goes to the queue without it)",
        s[JOBS] / frames,
        s[BUSY] / 1e6 / frames,
        parts.join(", "),
        s[IDLE] / 1e6 / frames,
        s[LAG] / 1e6 / s[JOBS].max(1.0),
        s[DEPTH] / s[JOBS].max(1.0),
        s[DEEPEST],
        s[DRAINED] / 1e6 / frames,
        s[DRAINS] / frames,
    );
}
