//! Steps of a submission that read title memory flights in the air may
//! still write, done on the card in the flights' order instead of on the
//! CPU after a wait for them (`VICTORY_CARD_STEPS`, see [`stage`]).

use std::sync::Arc;

use super::*;
use crate::shadow::Shadow;

/// The stage (`VICTORY_CARD_STEPS`; off by default): `1` constant buffers
/// of descriptor tables (`Step::Fill` with a slot of its own), `2` the
/// title's buffer copies (`Step::Copy`) too, with the steps of the same
/// submission that depend on them. Only with the relay's second stage
/// (`relay_exact`).
///
/// Why: eleven dispatches a frame (the skinning passes, in two early
/// submissions) write through a view of the title's whole 174 MB heap, at
/// places they read out of job records in buffers: no bound of what they
/// write is known before they ran (frame capture replay2: 17af15c4015cb4b6,
/// 55679a0547649d0b, 89d08e561897d4e5, fdd56d97a806bcca and three more,
/// all through one view at offset 5920 of the title's bindless table). The
/// title's ring of constants lies in the same heap. One constant buffer of
/// 480 bytes and one copy of 20 KiB a frame, at a new place of the ring
/// each time, waited for these passes to land: 25-30 ms of a 105 ms frame,
/// the submitting thread standing (run record-1; with `VICTORY_FILL_TITLE=1`
/// in run relaycopy-1 the copy alone took over the wait).
///
/// What is done: a list of ours goes to the card in front of the
/// submission's lists, in the same call. It copies the bytes read from the
/// host copy that the flights write into a buffer of ours, and from there
/// to the destination's host copy (a copy), or the fill's descriptor slot
/// is pointed at that buffer (a fill; the slot is the fill's alone, the
/// root signatures say such descriptors are volatile, and the list that
/// names it has not gone to the card).
///
/// Why that is the value the CPU would have read after the wait. After the
/// wait title memory holds, for every byte read, what the title wrote, or
/// what the last of the flights that wrote it wrote (the landings put it
/// there, in order). The host copy on the card holds the same when our list
/// runs: every flight that may write one of these bytes writes this same
/// host copy ([`holder`]: a write through another host copy, a read-back
/// or a value written behind a flight there, and the old wait is taken),
/// they are all ahead of our list on the queue, and the title's own bytes
/// are brought up to date by a refresh step of our list, which is prepared
/// like any other list's (also under flights' declared writes:
/// `stale_under_flights`, which settles if it cannot). Nothing of this
/// submission writes these bytes earlier than our list: the steps are done
/// in front of all its lists in either case, and among themselves in the
/// order they stand in wherever one depends on another: [`plan`] takes
/// every copy and fill of the submission that writes what a taken one
/// reads or writes, or reads what a taken one writes. Every draw that
/// reads a buffer view of the heap relies on the same refresh and the same
/// order; what is new is only that a constant buffer and a copy do too.
/// Where a page is not mapped the host copy may hold other bytes than the
/// CPU's copy would have left: refused.
///
/// For a copy's destination our list declares a shader write, exactly the
/// bytes copied, after a refresh of them: from there on it is what any
/// shader's write is. The relay compares, and puts what changed into title
/// memory before the title is told anything of this flight (its
/// bottom-of-pipe writes and fences come after, in order); CPU steps of
/// later submissions that read it find it declared and wait, or are done
/// here. Refused: a step of the submission that cannot be taken (a texture,
/// vertices expanded, a fill of memory of another kind) reads the
/// destination behind the copy, or a refresh brings another host copy of it
/// up to date ([`plan`], [`elsewhere`]). While such a copy is in the air a
/// submission that refreshes another host copy of its destination, or
/// reads it in a step that is not checked otherwise, waits for it
/// ([`copied_read`]); with the copy done on the CPU it was there at once.
///
/// What stage 2 does not see: code of ours that reads title memory away
/// from a submission's steps (the pass over textures picked by index, while
/// a list is recorded). With the CPU's copy such a read of the destination
/// found the bytes at once; now it finds them when the flight has landed.
/// The landing tells the guards (`crate::watch::landing`), so a texture
/// made from older bytes is made again. This is why stage 2 is its own.
pub(super) fn stage() -> u32 {
    static STAGE: OnceLock<u32> = OnceLock::new();
    *STAGE.get_or_init(|| match std::env::var("VICTORY_CARD_STEPS").ok().as_deref() {
        Some("1") => 1,
        Some("2") => 2,
        _ => 0,
    })
}

/// Whether a copy at its place in a list ([`place`]) is only in the way of
/// what is done on the card in front of the lists if that stands behind it in
/// them (`VICTORY_PLACED_ORDER=0` restores checking anywhere in the submission),
/// and a submission where it does is cut behind the copy's list ([`cut_for`]).
///
/// The fills of constant buffers read the title's ring (7,500 a frame in the
/// opening), and one copy of a few hundred bytes a frame writes into it at its
/// place in a list. The whole submission was refused for it, and stood 40 to
/// 60 ms until the flights had landed (run n19).
fn placed_order() -> bool {
    #[cfg(feature = "diagnostics")]
    if let Some(on) = crate::ab::pick("VICTORY_PLACED_ORDER") {
        return on;
    }
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PLACED_ORDER").is_none_or(|v| v != "0"))
}

/// Whether a fill behind a copy at its place in a list that reads only bytes the copy writes is
/// done on the card out of the bytes the copy reads (`VICTORY_PLACED_READS=1`; off: the
/// submission is refused for it, [`BEHIND_PLACED`], and waits until the flights have landed).
///
/// In the boat cutscene of the opening this was the one reason submissions were refused for:
/// 0.2 to 0.5 of them a frame, each a wait of about 30 ms for the card, 9 to 14 ms of every
/// frame of the submitting thread (runs v2q and cloud4, 2026-11-27, RTX 4070 SUPER: 37.9 ms a
/// frame where the title asks for 33.3).
///
/// Only where the source in front of the lists holds what the copy reads at its place; the
/// rest is left as without the switch, counted by reason on the frame-rate line.
fn placed_reads() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_PLACED_READS"))
}

/// Whether a fill behind a copy at its place in a list that reads only bytes
/// the copy writes is given them directly from the copy's destination host
/// copy on the card (`VICTORY_PLACED_FILLS=1`, which takes [`placed_order`]
/// with it; off by default: falls back to [`placed_reads`] or waits for the
/// flights, as before).
///
/// Unlike [`placed_reads`], this does not copy from the placed copy's source
/// ahead of the lists: it points the fill's own constant-buffer descriptor
/// slot at the destination shadow on the card, behind the copy's
/// `wait_for_all` barrier (`place.rs`). That avoids an extra GPU copy and
/// also handles placed copies whose source has no host copy on the card.
/// On an RTX 3060 12 GB (Series X, 1440p) this reduced card-steps refusals
/// from 0.8-1.0 to 0.00 per frame, `waiting_flights` from 72 ms to 0.1 ms,
/// and median frametime from 192.6 ms to 100.8 ms.
fn placed_fills() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::switch::on("VICTORY_PLACED_FILLS"))
}

/// Fills of `does` that stand behind a copy at its place, read nothing but bytes it writes and
/// would have to be done on the card (flights write what the copy reads or writes, or what
/// the fill reads): they are made to read the same bytes where the copy takes them from.
/// Returns how many. `shader_writes`: what the submission's shaders write ([`does_of`]).
/// `sources`: for each fill moved (by place, in order), the host copy the copy at its place
/// reads its source from (by address, 0: upload memory); [`Host::take_steps`] refuses the
/// submission if the fill would read the bytes out of another ([`OTHER_SOURCE`]).
///
/// A fill done on the card is done in front of all the lists, the copy at its place in one:
/// the fill would read the destination as it was before the copy. What the copy puts there
/// is its source as the card holds it at the copy's place in its list. That is what the card
/// holds in front of the lists only where nothing of the submission ahead of the copy writes
/// the source, and only in the same host copy: so the fill reads there, byte for byte what it
/// would read behind the copy.
///
/// Left reading the destination (and so refused as before, or done on the CPU) and counted by
/// reason ([`PLACED_LEFT`]), each a case where the source in front of the lists may hold other
/// bytes than the copy reads:
///
/// - [`PARTLY`]: the fill reads bytes the copy does not write.
/// - [`ONTO_ITSELF`]: the copy's source and destination overlap.
/// - [`SHADERS_AHEAD`]: a shader of the submission ahead of the copy (in any of its lists) is
///   declared to write the source. The copy reads what it wrote, in front of the lists it is
///   not there yet. Seen as dark stains on the walls of the table scene (2026-11-28, with the
///   source a buffer the submission's dispatches write before it is copied into constants).
/// - [`WRITTEN_AHEAD`]: a buffer copy or another copy at its place ahead of the copy writes
///   the source (two copies in a row among them: the first's bytes in the second's source
///   host copy are not known to be those the second reads).
/// - [`WRITTEN_BETWEEN`]: a buffer copy, or a copy at its place, between the copy and the fill writes
///   what the fill reads or what it would read instead.
fn read_behind_placed(
    does: &mut [Does],
    written: &[(usize, usize)],
    shader_writes: &[(usize, usize, usize)],
    sources: &mut Vec<(usize, usize)>,
) -> usize {
    let placed: Vec<usize> = (0..does.len()).filter(|&i| matches!(does[i], Does::Placed { .. })).collect();
    if placed.is_empty() {
        return 0;
    }
    let writes = |d: &Does, range: (usize, usize)| match *d {
        Does::Copy { dst, len, .. } | Does::Placed { dst, len, .. } => meet((dst, dst + len), range),
        _ => false,
    };
    let mut moved = 0;
    for i in 0..does.len() {
        let Does::Fill { src: at, len, asked, to: true } = does[i] else {
            continue;
        };
        let read = (at, at + len);
        // The last copy at its place ahead of the fill that writes any of it.
        let Some(&p) = placed.iter().rev().find(|&&p| p < i && writes(&does[p], read)) else {
            continue;
        };
        let Does::Placed { dst, src, len: n, source, .. } = does[p] else {
            continue;
        };
        // (Nothing in the air writes any of it: title memory has the copy's bytes, the CPU's
        // fill reads them there.)
        if !asked && !touches(written, dst, dst + n) && !touches(written, src, src + n) {
            continue;
        }
        let instead = (src + at.saturating_sub(dst), src + at.saturating_sub(dst) + len);
        let left = if at < dst || at + len > dst + n {
            Some(PARTLY)
        } else if meet((dst, dst + n), (src, src + n)) {
            Some(ONTO_ITSELF)
        } else if does[p + 1..i].iter().any(|d| writes(d, read) || writes(d, instead)) {
            Some(WRITTEN_BETWEEN)
        } else if shader_writes.iter().any(|&(from, to, before)| before <= p && meet((from, to), instead)) {
            Some(SHADERS_AHEAD)
        } else if does[..p].iter().any(|d| writes(d, instead)) {
            Some(WRITTEN_AHEAD)
        } else {
            None
        };
        if let Some(why) = left {
            count_in(&PLACED_LEFT, why);
            continue;
        }
        does[i] = Does::Fill { src: instead.0, len, asked: true, to: true };
        sources.push((i, source));
        moved += 1;
    }
    moved
}

/// Why a fill behind a copy at its place is left reading the destination
/// ([`read_behind_placed`]).
const PARTLY: &str = "it reads bytes the copy does not write";
const ONTO_ITSELF: &str = "the copy's source and destination overlap";
const SHADERS_AHEAD: &str = "shaders of the submission write the copy's source ahead of it";
const WRITTEN_AHEAD: &str = "a copy of the submission writes the copy's source ahead of it";
const WRITTEN_BETWEEN: &str = "a copy between them writes what it reads or would read";

/// Why a submission with fills moved to a copy's source ([`read_behind_placed`]) is refused:
/// the host copy that holds the source in front of the lists is another than the one the copy
/// at its place reads it from, which may hold other bytes on the card.
const OTHER_SOURCE: &str = "a fill moved to a copy's source would read another host copy of it than the copy does";

/// Why a submission with a copy at its place is refused: the copy takes its source on the CPU,
/// into upload memory, while flights may write it ([`place::Waits::Yes`]). Done now it would
/// take the bytes from before they landed; the submission waits for them instead.
const STALE_SOURCE: &str = "a copy at its place takes its source on the CPU, which flights write";

/// Since the last frame-rate line: fills behind a copy at its place left reading its
/// destination ([`read_behind_placed`]), by reason.
static PLACED_LEFT: Mutex<Vec<(&'static str, u32)>> = Mutex::new(Vec::new());

/// Why a submission whose fills read where a copy at its place does ([`read_behind_placed`]) is
/// refused all the same.
const PLACED_READER: &str = "a step other than a fill done on the card reads what a copy at its place writes";

/// Whether a step reads the destination of a copy at its place whose source or destination
/// flights may write: title memory does not hold that copy's bytes until they have landed
/// (`place::Placed`), so a texture, expanded vertices, a buffer copy or a fill that reads them
/// there reads what was there before. Without [`read_behind_placed`] the fills behind the copy
/// had the submission refused, and it waited; with them out of the way nothing did.
/// Seen as one character's skin drawn as coloured noise for some seconds in the opening (runs
/// d1 and rel2b of 2026-11-27, not in v5q and v6q with the same switches).
fn placed_read_on_cpu(does: &[Does], written: &[(usize, usize)]) -> bool {
    does.iter().enumerate().any(|(p, d)| {
        let Does::Placed { dst, src, len, .. } = *d else {
            return false;
        };
        if !touches(written, src, src + len) && !touches(written, dst, dst + len) {
            return false;
        }
        let to = (dst, dst + len);
        does.iter().enumerate().any(|(i, r)| match *r {
            Does::Read { from, to: end, .. } => meet((from, end), to),
            Does::Copy { src, len: n, .. } | Does::Fill { src, len: n, .. } => meet((src, src + n), to),
            Does::Placed { src, len: n, .. } => i != p && meet((src, src + n), to),
            _ => false,
        })
    })
}

/// Why [`plan`] refuses for [`place`].
const BEHIND_PLACED: &str = "a copy at its place in a list writes what it reads, or reads or writes what it writes";

/// The bytes of our buffer between reading and writing: what one submission
/// may do this way (each place read once, however many fills take it).
const BETWEEN: u64 = 4 << 20;

/// The most steps of a submission done this way.
const MOST: usize = 12288;

/// How a fill's bytes get where its list reads them, if the card brings
/// them.
#[derive(Clone)]
pub(super) enum FillTo {
    /// A descriptor slot that shows the fill's memory, and nothing else does
    /// (title heap, slot): it is made to show our buffer instead.
    Slot(usize, u32),
    /// A buffer the card can write, filled from its beginning.
    Buffer(ID3D12Resource),
}

/// Title memory something in the air writes: the host copy it goes through
/// (`None`: none, the bytes reach title memory when the flight lands), from,
/// to, and whether it is the destination of a copy done here.
pub(super) struct Writer {
    shadow: Option<Arc<Shadow>>,
    from: usize,
    to: usize,
    copy: bool,
}

/// What `items` of the line write.
pub(super) fn writers(items: &[Late]) -> Vec<Writer> {
    let mut out = Vec::new();
    for item in items {
        match item {
            Late::Run(flight) => {
                for (shadow, ranges) in &flight.back {
                    out.extend(ranges.iter().map(|&(from, to)| Writer {
                        shadow: Some(shadow.clone()),
                        from,
                        to,
                        copy: false,
                    }));
                }
                for &i in &flight.order {
                    for &(_, at, [row, rows, pitch]) in &flight.lists[i].host().deferred().backs {
                        out.push(Writer {
                            shadow: None,
                            from: at,
                            to: at + rows.saturating_sub(1) * pitch + row,
                            copy: false,
                        });
                    }
                }
                out.extend(flight.own.iter().flat_map(Taken::copied));
            }
            Late::Write(at, _, bytes) => out.push(Writer {
                shadow: None,
                from: *at,
                to: *at + *bytes,
                copy: false,
            }),
            Late::Signal(..) => {}
        }
    }
    out
}

/// The destinations of copies done here that have not landed.
pub(super) fn copies(line: &Line) -> Vec<Writer> {
    if stage() < 2 {
        return Vec::new();
    }
    let flying = line.line.iter().filter_map(|l| match l {
        Late::Run(flight) => flight.own.as_ref(),
        _ => None,
    });
    let landing = line.landing.iter().filter(|w| w.copy).map(|w| Writer {
        shadow: w.shadow.clone(),
        ..*w
    });
    flying.flat_map(Taken::copied).chain(landing).collect()
}

/// Whether `runs` refresh another host copy of a destination in `copies`,
/// or read it in a step that flights are not waited for otherwise
/// (`Step::Host`): that reads title memory, where the copy is not yet.
pub(super) fn copied_read(copies: &[Writer], runs: &[&HostList]) -> bool {
    if copies.is_empty() {
        return false;
    }
    // A refresh set that comes again asks what it asked the first time.
    let mut once = super::sets::Once::default();
    runs.iter().any(|list| {
        list.deferred().copies.iter().any(|step| match step {
            Step::Refresh(..) | Step::RefreshSet(_) => super::sets::refreshes(step, &mut once).any(|(shadow, at, len)| {
                copies
                    .iter()
                    .any(|w| w.from < at + len && at < w.to && w.shadow.as_ref().is_none_or(|s| !Arc::ptr_eq(s, shadow)))
            }),
            Step::Host(_, (from, to)) => copies.iter().any(|w| w.from < *to && *from < w.to),
            Step::Plane((at, len), _) => copies.iter().any(|w| w.from < at.saturating_add(*len) && *at < w.to),
            _ => false,
        })
    })
}

/// What a step of a submission does to title memory, as the plan sees it.
/// `asked`: flights in the air stop it from being done on the CPU now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Does {
    Copy { dst: usize, src: usize, len: usize, asked: bool },
    /// `to`: its memory can be given the bytes on the card.
    Fill { src: usize, len: usize, asked: bool, to: bool },
    /// Another read on the CPU (a texture, vertices expanded).
    Read { from: usize, to: usize, asked: bool },
    /// A refresh of a host copy (named by its address).
    Refresh { shadow: usize, from: usize, to: usize },
    /// A copy that its list does on the card ([`place`]). `source`: the host
    /// copy it reads the source from (by address; 0: upload memory given the
    /// title's bytes at submission). `stale`: it takes the source on the CPU
    /// while flights may write it ([`place::Waits::Yes`]).
    Placed { dst: usize, src: usize, len: usize, source: usize, stale: bool },
    /// Anything, anywhere.
    Run,
}

fn meet(a: (usize, usize), b: (usize, usize)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

/// The bytes `d` reads and writes as a copy or a fill (empty ranges for
/// what it does not).
fn reads_writes(d: &Does) -> Option<((usize, usize), (usize, usize))> {
    match *d {
        Does::Copy { dst, src, len, .. } => Some(((src, src + len), (dst, dst + len))),
        Does::Fill { src, len, .. } => Some(((src, src + len), (0, 0))),
        _ => None,
    }
}

fn touched(ranges: &[(usize, usize)], r: (usize, usize)) -> bool {
    touches(ranges, r.0, r.1)
}

/// Whether [`plan`] takes a submission whose steps on the card would be
/// fills alone in one go, without its rounds (`VICTORY_CARD_FILLS_FLAT=0`:
/// the rounds, as before; from TaynanGT/Vice-Tay 62b8829). Fills write no
/// title memory, so the rounds find nothing more to take and put every fill
/// on level 0: the answer is the same, the walks over every step are not.
fn fills_flat() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_CARD_FILLS_FLAT").is_none_or(|v| v != "0"))
}

/// Whether the descriptor slots pointed at our buffer are sorted out to their
/// threads once (`VICTORY_CARD_SLOTS_GROUPED=0`: each of the 8 threads walks
/// every step for its own, as before; from TaynanGT/Vice-Tay 62b8829). Each
/// slot goes to the same thread as before, in the steps' order.
fn slots_grouped() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_CARD_SLOTS_GROUPED").is_none_or(|v| v != "0"))
}

/// Whether the descriptor slots pointed at our buffer are made by the sending
/// thread (`VICTORY_STEPS_OFF=1`, with `VICTORY_SEND_THREAD=1`; off: by the
/// submitting thread, as before), just before it sends the submission.
///
/// Why: with 7,500 fills a frame done on the card, making their slots was
/// 2.35 ms of the 8.19 the planning took on the submitting thread, the
/// bottleneck at 57-68 ms a frame, while the sending thread stood idle about
/// 66 ms of each.
///
/// Why it is safe: see [`Slots`].
pub(super) fn steps_off() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_STEPS_OFF").is_some_and(|v| v == "1"))
}

/// The slots of a submission's fills done on the card, pointed at our buffer
/// (`between`, at `gpu`): (title heap, dynamic slot, offset in `between`,
/// bytes), in the steps' order. Made by [`Slots::make`], on the submitting
/// thread or ([`steps_off`]) on the sending thread before the submission's
/// `ExecuteCommandLists`.
///
/// Why making them later is safe:
///
/// - Only the card reads them, through the submission's lists, which go to
///   the queue after they are made either way (the sending thread makes them
///   ahead of its `ExecuteCommandLists`).
/// - Each is a dynamic slot of its fill alone (`HostList::defer_constants`),
///   taken until its list is given back, which is after the flight lands,
///   which is after the sending thread signals its fence. So no other list,
///   draw or submission makes it meanwhile; the one write before ours (the
///   view of upload memory, made while the list was recorded) stays before.
/// - The heap-sync thread and the slots that waited for textures
///   (`descriptor::make_waiting`) write mirrored title slots, below the host
///   heap's count, and their twins: never a dynamic slot, which lies past the
///   count, nor its twin or stride word. They and this run in either order.
/// - `between` is held here and by the flight (`Taken`) until it lands; the
///   slot holds it too once made (`HostHeap::constant_at`).
/// - The title heap is looked up again when they are made: one that is gone
///   is skipped, as before (nothing can read its slots). The title cannot
///   free a heap its submitted lists name before they have run.
pub(super) struct Slots {
    between: ID3D12Resource,
    gpu: u64,
    slots: Vec<(usize, u32, u64, u32)>,
}

// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Slots {}

impl Slots {
    /// Makes every slot. Each heap is looked up once per run of its slots,
    /// not once per slot (7,500 a frame). (11,000 slots a frame in a street,
    /// two descriptors each: on several threads, a slot always on the same
    /// one, in the steps' order.)
    pub(super) fn make(&self) {
        let Slots { between, gpu, slots } = self;
        let make = |part: &[&(usize, u32, u64, u32)]| {
            for run in part.chunk_by(|a, b| a.0 == b.0) {
                // (A heap that is gone: nothing can read the slot.)
                crate::descriptor::with_host_heap(run[0].0, |host| {
                    for &&(_, index, at, len) in run {
                        host.constant_at(index, between, gpu + at, len);
                    }
                });
            }
        };
        if slots.len() < 256 {
            make(&slots.iter().collect::<Vec<_>>());
        } else if slots_grouped() {
            // Each thread's slots gathered once, in the steps' order, not
            // looked for by every thread among all the steps.
            let mut parts: [Vec<&(usize, u32, u64, u32)>; 8] = Default::default();
            for slot in slots {
                parts[slot.1 as usize / 4 % 8].push(slot);
            }
            crate::land::each_under(8, &|part| make(&parts[part]));
        } else {
            crate::land::each_under(8, &|part| {
                make(&slots.iter().filter(|slot| slot.1 as usize / 4 % 8 == part).collect::<Vec<_>>());
            });
        }
    }

    /// [`Slots::make`] on the sending thread, timed for the planning line.
    pub(super) fn make_sent(self) {
        let began = std::time::Instant::now();
        self.make();
        PARTS[12].fetch_add(began.elapsed().as_nanos() as u64, Ordering::Relaxed);
        PARTS[13].fetch_add(1, Ordering::Relaxed);
    }
}

/// A copy at its place in a list comes after what is done in front of all
/// of them: as it should after the steps ahead of it, but not after those
/// behind it that read or write its bytes. `read` and `written`: what the
/// steps `taken` read and write, joined.
fn check_placed(
    does: &[Does],
    read: &[(usize, usize)],
    written: &[(usize, usize)],
    taken: impl Fn(usize) -> bool,
    by_order: bool,
    behind: &mut Option<(usize, usize)>,
) -> Result<(), &'static str> {
    for (p, d) in does.iter().enumerate() {
        if let Does::Placed { dst, src, len, .. } = *d
            && (touched(read, (dst, dst + len)) || touched(written, (dst, dst + len)) || touched(written, (src, src + len)))
        {
            let (to, from) = ((dst, dst + len), (src, src + len));
            let in_the_way = |i: usize| {
                reads_writes(&does[i]).is_some_and(|(r, w)| meet(r, to) || w.0 < w.1 && (meet(w, to) || meet(w, from)))
            };
            let found = (p + 1..does.len()).find(|&i| taken(i) && in_the_way(i));
            *behind = found.map(|i| (p, i));
            if !by_order || found.is_some() {
                return Err(BEHIND_PLACED);
            }
        }
    }
    Ok(())
}

/// The steps of `does` (by place) to be done on the card, in order, each
/// with its level; or why not. All that are asked for, and every copy and
/// fill that is in the way of one that is done there: it writes what that
/// one reads or writes, or reads what it writes, whichever comes first. So
/// what is left on the CPU writes none of their bytes, and reads of them
/// only what a taken copy has not been told to write yet: bytes a step
/// ahead of it reads, in title memory as it is.
///
/// `behind`: for [`BEHIND_PLACED`], the copy at its place and the first step
/// behind it that is in its way.
///
/// Steps of a level are done together, every read before every write; a
/// step that writes what an earlier one reads or writes, or reads what it
/// writes, is of a higher level. Our list does them level by level.
///
/// With `serve` ([`placed_fills`]) also the taken fills behind a copy at its
/// place that read only bytes it writes, as `(fill, copy)` in `served`: such
/// a fill is left out of what is done in front of the lists and is in no
/// copy's way. The copy is the last one ahead of the fill that writes any of
/// its bytes, and nothing else behind the copy reads its bytes on the CPU.
/// The caller leaves served fills to the CPU no more than taken ones.
fn plan_with(
    does: &[Does],
    stage: u32,
    by_order: bool,
    serve: bool,
    behind: &mut Option<(usize, usize)>,
    served: &mut Vec<(usize, usize)>,
) -> Result<Vec<(usize, u32)>, &'static str> {
    let takes = |d: &Does| match *d {
        Does::Copy { .. } if stage < 2 => Err("a buffer copy (VICTORY_CARD_STEPS=2 does it on the card)"),
        Does::Fill { to: false, .. } => Err("a fill of memory the card cannot be given the bytes of"),
        _ => Ok(()),
    };
    let mut more = Vec::new();
    let (mut has_copy, mut has_placed) = (false, false);
    for (i, d) in does.iter().enumerate() {
        match *d {
            Does::Run => return Err("a step of ours runs"),
            Does::Read { asked: true, .. } => return Err("a texture reads it"),
            Does::Copy { asked, .. } => {
                has_copy = true;
                if asked {
                    more.push(i);
                }
            }
            Does::Fill { asked: true, .. } => more.push(i),
            Does::Placed { .. } => has_placed = true,
            _ => {}
        }
    }
    // (Not with `serve`: served fills are worked out from the rounds below.)
    if !has_copy && fills_flat() && !serve {
        // Fills alone write nothing of title memory: none puts another in
        // the plan, nothing the CPU keeps can read what they write, and all
        // are of level 0. What the rounds below come to, without them.
        for &i in &more {
            takes(&does[i])?;
        }
        if more.len() > MOST {
            return Err("too many steps depend on it");
        }
        if has_placed && !more.is_empty() {
            let mut read = Vec::new();
            join_ranges(&mut read, more.iter().filter_map(|&i| reads_writes(&does[i]).map(|(r, _)| r)));
            check_placed(does, &read, &[], |i| more.binary_search(&i).is_ok(), by_order, behind)?;
        }
        return Ok(more.into_iter().map(|i| (i, 0)).collect());
    }
    let mut taken = vec![false; does.len()];
    let (mut read, mut written) = (Vec::new(), Vec::new());
    while !more.is_empty() {
        // (Joined once for the round: one by one the 2,800 fills of a frame
        // sorted the ranges each time, 16 ms of the submitting thread.)
        let (mut reads, mut writes) = (Vec::new(), Vec::new());
        for i in std::mem::take(&mut more) {
            takes(&does[i])?;
            taken[i] = true;
            if let Some((r, w)) = reads_writes(&does[i]) {
                if w.0 < w.1 && meet(r, w) {
                    return Err("a copy onto itself");
                }
                reads.push(r);
                writes.push(w);
            }
        }
        join_ranges(&mut read, reads);
        if writes.iter().any(|w| w.0 < w.1) {
            join_ranges(&mut written, writes);
        }
        if taken.iter().filter(|t| **t).count() > MOST {
            return Err("too many steps depend on it");
        }
        for (i, d) in does.iter().enumerate() {
            // A fill that cannot be taken is looked at below.
            if taken[i] || matches!(d, Does::Fill { to: false, .. }) {
                continue;
            }
            if let Some((r, w)) = reads_writes(d)
                && (touched(&written, r) || touched(&written, w) || touched(&read, w))
            {
                more.push(i);
            }
        }
    }
    let mut given = vec![false; does.len()];
    if serve {
        served_fills(does, &taken, served);
        for &(i, _) in served.iter() {
            given[i] = true;
        }
    }
    check_placed(does, &read, &written, |i| taken[i] && !given[i], by_order, behind)?;
    let order: Vec<usize> = (0..does.len()).filter(|&i| taken[i] && !given[i]).collect();
    // What stays on the CPU and reads what an earlier taken copy writes
    // would read it too early.
    let mut behind: Vec<(usize, usize)> = Vec::new();
    for (i, d) in does.iter().enumerate() {
        if taken[i] {
            if let Some((_, w)) = reads_writes(d)
                && w.0 < w.1
            {
                join_ranges(&mut behind, [w]);
            }
            continue;
        }
        match *d {
            Does::Read { from, to, .. } if touched(&behind, (from, to)) => {
                return Err("a texture or expanded vertices read what it writes");
            }
            Does::Fill { src, len, .. } if touched(&behind, (src, src + len)) => {
                return Err("a fill of memory the card cannot be given the bytes of reads what it writes");
            }
            _ => {}
        }
    }
    let mut out: Vec<(usize, u32)> = Vec::with_capacity(order.len());
    // The copies among them, which alone put others behind them or have to
    // stand behind others.
    let mut copies: Vec<usize> = Vec::new();
    for &i in &order {
        let Some((r, w)) = reads_writes(&does[i]) else {
            continue;
        };
        let writes = w.0 < w.1;
        let mut level = 0;
        // Behind what writes what this reads or writes, and, if this
        // writes, behind what reads it.
        let (earlier, earlier_copies) = if writes { (out.len(), &[][..]) } else { (0, copies.as_slice()) };
        for k in (0..earlier).chain(earlier_copies.iter().copied()) {
            let (j, at): (usize, u32) = out[k];
            let Some((jr, jw)) = reads_writes(&does[j]) else {
                continue;
            };
            if at >= level && (meet(jw, r) || meet(jw, w) || meet(jr, w)) {
                level = at + 1;
            }
        }
        if writes {
            copies.push(out.len());
        }
        out.push((i, level));
    }
    Ok(out)
}

/// For [`plan_with`]: the fills of `does` that are `taken` and read only bytes
/// that the last copy at its place ahead of them writes, as `(fill, copy)`, in
/// `served`. Not by a copy whose bytes something behind it that stays on the
/// CPU reads (including another placed copy that may read from CPU memory):
/// that reads title memory, where the copy's bytes are only after the flights
/// have landed.
fn served_fills(does: &[Does], taken: &[bool], served: &mut Vec<(usize, usize)>) {
    // Each copy at its place: where it stands, what it writes, and whether it
    // can serve. (One or two a submission, against thousands of fills.)
    let placed: Vec<(usize, (usize, usize), bool)> = does
        .iter()
        .enumerate()
        .filter_map(|(p, d)| match *d {
            Does::Placed { dst, len, .. } => Some((p, (dst, dst + len))),
            _ => None,
        })
        .map(|(p, to)| {
            let read_on_cpu = does.iter().enumerate().skip(p + 1).any(|(i, d)| {
                !taken[i]
                    && match *d {
                        Does::Read { from, to: end, .. } => meet((from, end), to),
                        Does::Placed { src, len: n, .. } => meet((src, src + n), to),
                        _ => reads_writes(d).is_some_and(|(r, _)| meet(r, to)),
                    }
            });
            (p, to, !read_on_cpu)
        })
        .collect();
    if !placed.iter().any(|&(.., can)| can) {
        return;
    }
    for (i, d) in does.iter().enumerate() {
        let Does::Fill { src, len, .. } = *d else {
            continue;
        };
        let reads = (src, src + len);
        if !taken[i] || len == 0 {
            continue;
        }
        // The last copy at its place ahead of it that writes any of its
        // bytes; one that cannot serve leaves it where it was.
        let last = placed.iter().rev().find(|&&(p, to, _)| p < i && meet(to, reads));
        if let Some(&(p, to, true)) = last
            && to.0 <= reads.0
            && reads.1 <= to.1
        {
            served.push((i, p));
        }
    }
}

/// Whether a refresh of `does` brings a host copy other than `shadow` up to
/// date in `[from, to)`.
fn elsewhere(does: &[Does], shadow: usize, from: usize, to: usize) -> bool {
    does.iter().any(|d| match *d {
        Does::Refresh { shadow: s, from: a, to: b } => s != shadow && meet((a, b), (from, to)),
        _ => false,
    })
}

/// The host copy that holds `[from, to)` on the card once what `writers`
/// write is there: the one they all write it through, or without any the
/// one shaders would be given.
#[cfg(test)]
fn holder(writers: &[Writer], from: usize, to: usize) -> Result<Arc<Shadow>, &'static str> {
    let mut found: Option<&Arc<Shadow>> = None;
    for w in writers.iter().filter(|w| meet((w.from, w.to), (from, to))) {
        match (&w.shadow, found) {
            (None, _) => return Err(READ_BACK),
            (Some(s), Some(f)) if !Arc::ptr_eq(s, f) => return Err(TWO_COPIES),
            (Some(s), _) => found = Some(s),
        }
    }
    holding(found, from, to)
}

const READ_BACK: &str = "a read-back or a value behind a flight is written there";
const TWO_COPIES: &str = "flights write it through two host copies";

/// What flights in the air write, as [`writers`] of the line and of those
/// being landed say, for [`Holders::holder`], which answers what
/// [`holder`] does over them.
///
/// The writers are ranges of every flight's declared shader writes, tens of
/// thousands with a few flights in the air, and a submission's fills read a
/// few hundred places: each looked at them all, one by one. Here they are
/// looked up by their start, and a host copy is held once, not once per
/// range.
struct Holders {
    shadows: Vec<Arc<Shadow>>,
    ids: HashMap<usize, u32>,
    /// From, to, the host copy (in `shadows`, or [`Holders::NONE`]), in the
    /// order of [`writers`].
    all: Vec<(usize, usize, u32)>,
    /// The first `indexed` of `all` by their start, and the largest end in
    /// each [`Holders::BLOCK`] of them. Those pushed later are looked at one
    /// by one.
    by_from: Vec<u32>,
    most: Vec<usize>,
    indexed: usize,
    /// (Room for the writers met.)
    met: Vec<u32>,
}

impl Holders {
    const NONE: u32 = u32::MAX;
    const BLOCK: usize = 32;

    /// [`writers`] of `items` and then `landing`, indexed.
    fn of(items: &[Late], landing: &[Writer]) -> Holders {
        let mut h = Holders {
            shadows: Vec::new(),
            ids: HashMap::default(),
            all: Vec::new(),
            by_from: Vec::new(),
            most: Vec::new(),
            indexed: 0,
            met: Vec::new(),
        };
        for item in items {
            match item {
                Late::Run(flight) => {
                    for (shadow, ranges) in &flight.back {
                        let id = h.id(shadow);
                        h.all.extend(ranges.iter().map(|&(from, to)| (from, to, id)));
                    }
                    for &i in &flight.order {
                        for &(_, at, [row, rows, pitch]) in &flight.lists[i].host().deferred().backs {
                            h.all.push((at, at + rows.saturating_sub(1) * pitch + row, Self::NONE));
                        }
                    }
                    if let Some(own) = &flight.own {
                        for (shadow, from, to) in &own.copied {
                            let id = h.id(shadow);
                            h.all.push((*from, *to, id));
                        }
                    }
                }
                Late::Write(at, _, bytes) => h.all.push((*at, *at + *bytes, Self::NONE)),
                Late::Signal(..) => {}
            }
        }
        for w in landing {
            let id = w.shadow.as_ref().map_or(Self::NONE, |s| h.id(s));
            h.all.push((w.from, w.to, id));
        }
        h.indexed = h.all.len();
        h.by_from = (0..h.all.len() as u32).collect();
        h.by_from.sort_unstable_by_key(|&i| h.all[i as usize].0);
        h.most = h.by_from.chunks(Self::BLOCK).map(|b| b.iter().map(|&i| h.all[i as usize].1).max().unwrap_or(0)).collect();
        h
    }

    fn id(&mut self, shadow: &Arc<Shadow>) -> u32 {
        let Holders { shadows, ids, .. } = self;
        *ids.entry(Arc::as_ptr(shadow) as usize).or_insert_with(|| {
            shadows.push(shadow.clone());
            (shadows.len() - 1) as u32
        })
    }

    /// A copy done here writes `[from, to)` through `shadow` from now on.
    fn push(&mut self, shadow: &Arc<Shadow>, from: usize, to: usize) {
        let id = self.id(shadow);
        self.all.push((from, to, id));
    }

    /// [`holder`] over the writers, in their order.
    fn holder(&mut self, from: usize, to: usize) -> Result<Arc<Shadow>, &'static str> {
        let Holders { shadows, all, by_from, most, indexed, met, .. } = self;
        met.clear();
        // Those that start before `to`, and end after `from`.
        let before = by_from.partition_point(|&i| all[i as usize].0 < to);
        for (block, ids) in by_from[..before].chunks(Self::BLOCK).enumerate() {
            if most[block] <= from {
                continue;
            }
            met.extend(ids.iter().copied().filter(|&i| from < all[i as usize].1));
        }
        met.sort_unstable();
        let later = (*indexed..all.len()).map(|i| i as u32).filter(|&i| meet((all[i as usize].0, all[i as usize].1), (from, to)));
        let mut found: Option<u32> = None;
        // (With [`in_place_precise`]: buffers in place are title memory
        // itself, so writes through two of them are writes to one memory.)
        let aliased = |a: u32, b: u32| in_place_precise() && shadows[a as usize].in_place() && shadows[b as usize].in_place();
        for i in met.iter().copied().chain(later) {
            let id = all[i as usize].2;
            match found {
                _ if id == Self::NONE => return Err(READ_BACK),
                Some(f) if f != id && !aliased(f, id) => return Err(TWO_COPIES),
                Some(_) => {}
                None => found = Some(id),
            }
        }
        holding(found.map(|id| &shadows[id as usize]), from, to)
    }
}

/// [`holder`] once the writers are looked at: `found` the host copy they
/// write `[from, to)` through, if any. With [`in_place_precise`] a buffer in
/// place holds bytes it is read from (a fill's or a copy's source), as title
/// memory itself; see [`in_place_precise`].
fn holding(found: Option<&Arc<Shadow>>, from: usize, to: usize) -> Result<Arc<Shadow>, &'static str> {
    let covers = |s: &Shadow| {
        let (start, len) = s.span();
        (from as u64) >= start && to as u64 <= start + len
    };
    let shadow = match found {
        // Another buffer in place over the same memory may hold all of it.
        Some(s) if in_place_precise() && s.in_place() && !covers(s) => crate::shadow::find(from as u64, (to - from) as u64)
            .filter(|f| f.in_place())
            .ok_or("no host copy holds all of it")?,
        Some(s) => s.clone(),
        None => crate::shadow::find(from as u64, (to - from) as u64).ok_or("no host copy of it")?,
    };
    if shadow.in_place() {
        IN_PLACE_SEEN.store(true, Ordering::Relaxed);
    }
    if (shadow.in_place() && !in_place_precise()) || !covers(&shadow) {
        return Err("no host copy holds all of it");
    }
    Ok(shadow)
}

/// Whether a fill or a title buffer copy that reads title memory in place
/// (`VICTORY_INPLACE_CONSTANTS=1`), which flights in the air may write, is
/// done on the card in their order like one that reads a host copy
/// (`VICTORY_INPLACE_PRECISE=0`: refused, and the submission waits on the
/// CPU until every flight whose declared writes cover the bytes has landed,
/// in practice all of them).
///
/// Why: eleven dispatches a frame write through a root view of the whole
/// heap, unbounded (see [`stage`]); with the heap in place `holding` refused
/// its two fills of the title's ring of constants a frame ("no host copy
/// holds all of it") and the submitting thread stood 16-36 ms a frame for
/// the landings (run foxhound-20261127-193726: 2.00 refusals and 2.00
/// waits for title memory read a frame, all by a fill of upload memory).
///
/// Why it is safe: the buffer in place is the title's memory as the card
/// sees it. Our list runs on the same queue behind every flight (a UAV
/// barrier first, [`record`]), so it reads what the last flight's shaders
/// wrote there, or the title's own bytes where none did: what the CPU would
/// have read after the wait, with nothing to refresh and nothing to land
/// (the landing copies nothing back for memory in place). A write the
/// title's CPU makes there after the submission and before our list runs is
/// seen by our list, as by every draw that reads the heap in place, as the
/// console's own card would see it. Only reads: a copy's destination in
/// place is still refused, as are writers through a host copy that is not in
/// place, read-backs and values behind a flight.
pub(super) fn in_place_precise() -> bool {
    crate::inplace::constants_on() && crate::toggled!("VICTORY_INPLACE_PRECISE")
}

/// Since the frame-rate line: reads of title memory in place under flights'
/// declared writes looked at for the card ([`in_place_precise`]); of them
/// done on the card (no wait); submissions that met memory in place and
/// still waited, and the microseconds they waited.
static IN_PLACE: [std::sync::atomic::AtomicU64; 4] = [const { std::sync::atomic::AtomicU64::new(0) }; 4];
/// Whether [`holding`] met memory in place in the submission looked at.
static IN_PLACE_SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Why the submission that met memory in place was refused, for the wait
/// that follows ([`waited_in_place`]); and since the frame-rate line, by
/// reason: waits and microseconds.
static IN_PLACE_REFUSED: Mutex<(Option<&'static str>, Vec<(&'static str, u64, u64)>)> = Mutex::new((None, Vec::new()));

/// After the look at flights: the submission's wait for them took `us`
/// (`None`: it did not wait), counted if it was refused for the card while
/// reading memory in place.
pub(super) fn waited_in_place(us: Option<u64>) {
    if !crate::inplace::constants_on() {
        return;
    }
    let mut refused = IN_PLACE_REFUSED.lock().unwrap_or_else(|e| e.into_inner());
    let (Some(why), Some(us)) = (refused.0.take(), us) else {
        return;
    };
    IN_PLACE[2].fetch_add(1, Ordering::Relaxed);
    IN_PLACE[3].fetch_add(us, Ordering::Relaxed);
    match refused.1.iter_mut().find(|(w, ..)| std::ptr::eq(*w, why)) {
        Some((_, n, t)) => (*n, *t) = (*n + 1, *t + us),
        None => refused.1.push((why, 1, us)),
    }
}

/// What the steps of `runs` do, and which step each is (its list by address,
/// its place in it). `written`: what flights may write. `shader_writes`, if
/// asked for: the ranges the submission's shaders are declared to write
/// (`Step::GpuWrite`), each with the first step it stands ahead of (from,
/// to, that step's place in the steps given).
fn does_of(
    written: &[(usize, usize)],
    runs: &[&HostList],
    mut shader_writes: Option<&mut Vec<(usize, usize, usize)>>,
) -> (Vec<Does>, Vec<(usize, usize)>) {
    let mut does = Vec::new();
    // Which step each is. One list's lock at a time: a submission may
    // name a list twice.
    let mut steps = Vec::new();
    // The refreshes are only asked whether one meets a range
    // ([`elsewhere`]): a refresh set that comes again adds nothing to that.
    let mut once = super::sets::Once::default();
    for list in runs {
        for (i, step) in list.deferred().copies.iter().enumerate() {
            if let Step::RefreshSet(set) = step {
                for m in super::sets::first_members(set, &mut once) {
                    does.push(Does::Refresh {
                        shadow: Arc::as_ptr(&m.shadow) as usize,
                        from: m.at,
                        to: m.at + m.len,
                    });
                    steps.push((std::ptr::from_ref::<HostList>(list) as usize, i));
                }
                continue;
            }
            does.push(match step {
                &Step::Copy(dst, src, len) => Does::Copy {
                    dst,
                    src,
                    len,
                    asked: copy_blocked(written, dst, src, len).is_some(),
                },
                Step::Fill(_, src, len, to) => Does::Fill {
                    src: *src,
                    len: *len,
                    asked: read_blocked(written, *src, *len),
                    to: to.is_some(),
                },
                Step::Texture(staging) => {
                    let (at, len) = staging.memory();
                    Does::Read {
                        from: at,
                        to: at + len,
                        asked: touches(written, at, at + len),
                    }
                }
                &Step::Plane((at, len), _) => Does::Read {
                    from: at,
                    to: at.saturating_add(len),
                    asked: touches(written, at, at.saturating_add(len)),
                },
                &Step::Host(_, (from, to)) if from < to => Does::Read { from, to, asked: false },
                Step::Refresh(shadow, at, len) => Does::Refresh {
                    shadow: Arc::as_ptr(shadow) as usize,
                    from: *at,
                    to: *at + *len,
                },
                Step::Run(_) => Does::Run,
                Step::Placed(p) => Does::Placed {
                    dst: p.dst,
                    src: p.src,
                    len: p.len,
                    source: p.source.as_ref().map_or(0, |s| Arc::as_ptr(s) as usize),
                    stale: matches!(p.waits(written), place::Waits::Yes),
                },
                &Step::GpuWrite(_, at, len) => {
                    if let Some(writes) = shader_writes.as_deref_mut() {
                        writes.push((at, at + len, does.len()));
                    }
                    continue;
                }
                Step::Host(..) | Step::RefreshSet(_) => continue,
            });
            steps.push((std::ptr::from_ref::<HostList>(list) as usize, i));
        }
    }
    (does, steps)
}

/// The refreshes [`does_of`] gives for `runs`, as (copy, from, to), sorted
/// and each once: all that [`elsewhere`] asks of them. The refresh sets'
/// check compares this between the two forms (`sets::begin`).
pub(super) fn refresh_does(runs: &[&HostList]) -> Vec<(usize, usize, usize)> {
    let mut out: Vec<_> = does_of(&[], runs, None)
        .0
        .into_iter()
        .filter_map(|d| match d {
            Does::Refresh { shadow, from, to } => Some((shadow, from, to)),
            _ => None,
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// With flights in the air: before which of `runs` the submission is cut so
/// that what reads or writes the bytes of a copy at its place in an earlier
/// list ([`BEHIND_PLACED`]) is done on the card in front of a submission of
/// its own, behind that copy.
pub(super) fn cut_for(runs: &[&HostList]) -> Option<usize> {
    if stage() == 0 || !relay_exact() || !(placed_order() || placed_fills()) || runs.len() < 2 {
        return None;
    }
    // (Most submissions have none.)
    let first = runs.iter().position(|l| l.deferred().copies.iter().any(|s| matches!(s, Step::Placed(_))))?;
    if first + 1 == runs.len() {
        return None;
    }
    let written = line().written.clone();
    blocked_by(&written, runs, false)?;
    let (does, steps) = does_of(&written, runs, None);
    let mut behind = None;
    if plan_with(&does, stage(), true, placed_fills(), &mut behind, &mut Vec::new()) != Err(BEHIND_PLACED) {
        return None;
    }
    let (placed, reader) = behind?;
    let place = |i: usize| runs.iter().position(|l| std::ptr::from_ref::<HostList>(l) as usize == steps[i].0);
    let cut = place(placed)? + 1;
    (place(reader)? >= cut).then_some(cut)
}

/// Whether every page of `[from, to)` can be read (through the kernel:
/// asking Windows walks the page tables, milliseconds in the title's heap).
/// `known`: pages that could be, of the same submission: its fills' places
/// lie eight to a page, and each was read whole to find out.
fn mapped(from: usize, to: usize, known: &mut HashMap<usize, ()>) -> bool {
    const PAGE: usize = 4096;
    (from / PAGE..to.div_ceil(PAGE)).all(|page| {
        known.contains_key(&page) || {
            let there = read_into((page * PAGE).max(from) as *const u8, &mut [0]);
            if there {
                known.insert(page, ());
            }
            there
        }
    })
}

/// A table by addresses and numbers of ours.
type HashMap<K, V> = std::collections::HashMap<K, V, std::hash::BuildHasherDefault<AddressHash>>;

/// Where the bytes of the fill that is `step` (its list by address, its place
/// in it) go.
/// `last`: the steps of the list asked about last, held for the next fill,
/// which mostly comes from the same list.
fn fill_to<'a>(
    runs: &[&'a HostList],
    step: (usize, usize),
    last: &mut Option<(usize, std::sync::MutexGuard<'a, Deferred>)>,
) -> Option<FillTo> {
    if last.as_ref().is_none_or(|(list, _)| *list != step.0) {
        *last = None;
        let list: &'a HostList = runs.iter().find(|l| std::ptr::from_ref::<HostList>(l) as usize == step.0).copied()?;
        *last = Some((step.0, list.deferred()));
    }
    match last.as_ref()?.1.copies.get(step.1)? {
        Step::Fill(_, _, _, to) => to.clone(),
        _ => None,
    }
}

/// A fill's slot made to show a copy at its place's bytes ([`placed_fills`]):
/// the slot (title heap, slot), the host copy the copy writes, and the card
/// address and bytes of the fill's part of it.
struct Shown {
    heap: usize,
    index: u32,
    shadow: Arc<Shadow>,
    gpu: u64,
    len: u32,
}

/// Since the last frame-rate line: fills shown a copy at its place's bytes.
static SERVED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// For [`Host::take_steps`]: where each fill of `served` (fill, copy at its
/// place, by place in `does` and `steps`) is shown its bytes. Refused unless
/// every one can be: the fill has a slot of its own (not a buffer, which
/// our list would have to fill at the copy's place); flights in the air do
/// not hold the copy up (it would take a source on the CPU they may write:
/// [`place::Placed::waits`]); the card address is one a constant buffer view
/// may start at, and the view's bytes lie in the host copy's buffer.
fn show_placed(
    written: &[(usize, usize)],
    runs: &[&HostList],
    does: &[Does],
    steps: &[(usize, usize)],
    served: &[(usize, usize)],
) -> Result<Vec<Shown>, &'static str> {
    // A constant buffer view starts at a multiple of 256 bytes and covers a
    // multiple of 256 bytes (`descriptor/host.rs` `constant_bytes`).
    const ALIGN: u64 = 256;
    let mut shown = Vec::with_capacity(served.len());
    for &(i, p) in served {
        let Does::Fill { src, len, .. } = does[i] else {
            continue;
        };
        let slot = match fill_to(runs, steps[i], &mut None) {
            Some(FillTo::Slot(heap, index)) => Some((heap, index)),
            _ => None,
        };
        let placed = runs.iter().find(|l| std::ptr::from_ref::<HostList>(l) as usize == steps[p].0).and_then(|list| {
            match list.deferred().copies.get(steps[p].1) {
                Some(Step::Placed(placed)) => Some((placed.shadow.clone(), matches!(placed.waits(written), place::Waits::Yes))),
                _ => None,
            }
        });
        let view = (len as u64).min(64 << 10).next_multiple_of(ALIGN);
        match (slot, placed) {
            (Some((heap, index)), Some((shadow, false)))
                if !shadow.in_place()
                    && shadow.gpu(src as u64).is_multiple_of(ALIGN)
                    && shadow.offset(src as u64) + view <= shadow.width() =>
            {
                let gpu = shadow.gpu(src as u64);
                shown.push(Shown { heap, index, shadow, gpu, len: len as u32 });
            }
            _ => return Err("a fill behind a copy at its place cannot be shown that copy's bytes"),
        }
    }
    Ok(shown)
}

/// A step done on the card.
struct Op {
    from: (Arc<Shadow>, usize),
    len: usize,
    /// Its place in the buffer between.
    at: u64,
    level: u32,
    to: To,
}

enum To {
    /// A host copy, and the title address.
    Copy(Arc<Shadow>, usize),
    /// A descriptor slot (title heap, slot).
    Slot(usize, u32),
    /// A buffer's beginning.
    Buffer(ID3D12Resource),
}

/// Records a level of what [`stage`] describes into `list` (open): `reads`
/// are copied into `between` (source, offset in it, offset in `between`,
/// bytes), then `writes` out of it (destination, offset in it, offset in
/// `between`, bytes). `between` is left readable as constants (and must be
/// so, unless this is the `first` level), the others in the common state,
/// as the submission's lists expect them.
fn record(
    first: bool,
    list: &ID3D12GraphicsCommandList,
    between: &ID3D12Resource,
    reads: &[(&ID3D12Resource, u64, u64, u64)],
    writes: &[(&ID3D12Resource, u64, u64, u64)],
) {
    let common = D3D12_RESOURCE_STATE_COMMON;
    let (source, dest) = (D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COPY_DEST);
    let mut sources: Vec<&ID3D12Resource> = Vec::new();
    let mut dests: Vec<&ID3D12Resource> = Vec::new();
    for (all, list) in [(reads, &mut sources), (writes, &mut dests)] {
        for &(buffer, ..) in all {
            if !list.iter().any(|b| b.as_raw() == buffer.as_raw()) {
                list.push(buffer);
            }
        }
    }
    let both = |b: &ID3D12Resource| dests.iter().any(|d| d.as_raw() == b.as_raw());
    let constants = source | D3D12_RESOURCE_STATE_VERTEX_AND_CONSTANT_BUFFER;
    let mut barriers = vec![transition(between, dest, constants)];
    barriers.extend(sources.iter().map(|b| transition(b, source, if both(b) { dest } else { common })));
    let done: Vec<D3D12_RESOURCE_BARRIER> = dests.iter().map(|b| transition(b, dest, common)).collect();
    // SAFETY: an open list; live buffers, and the callers' ranges lie in
    // them. The buffers start in the common state (the list is the first of
    // its call) and are promoted by their first use.
    unsafe {
        if first {
            // What earlier lists' shaders wrote, first.
            list.ResourceBarrier(&[D3D12_RESOURCE_BARRIER {
                Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
                Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                Anonymous: D3D12_RESOURCE_BARRIER_0 {
                    UAV: std::mem::ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER {
                        pResource: std::mem::ManuallyDrop::new(None),
                    }),
                },
            }]);
        } else {
            list.ResourceBarrier(&[transition(between, constants, dest)]);
        }
        for &(buffer, offset, at, len) in reads {
            list.CopyBufferRegion(between, at, buffer, offset, len);
        }
        list.ResourceBarrier(&barriers);
        for &(buffer, offset, at, len) in writes {
            list.CopyBufferRegion(buffer, offset, between, at, len);
        }
        if !done.is_empty() {
            list.ResourceBarrier(&done);
        }
    }
}

/// The list in front of a submission's, and its buffer ([`BETWEEN`] bytes).
struct Own {
    list: HostList,
    between: ID3D12Resource,
}

// SAFETY: D3D12 objects are free-threaded, and the list is touched by one
// thread at a time (the submitting one until it is sent, then the one that
// lands it, then nobody until it is taken out of `POOL`).
unsafe impl Send for Own {}

/// Those that have landed: closed, their steps dropped.
static POOL: Mutex<Vec<Own>> = Mutex::new(Vec::new());

/// Since the last frame-rate line: fills and copies done on the card, their
/// bytes, submissions that waited instead, refused by a check, and fills that read where a
/// copy at its place ahead of them takes its bytes from ([`read_behind_placed`]), of
/// submissions done this way.
static DONE: [std::sync::atomic::AtomicU64; 5] = [const { std::sync::atomic::AtomicU64::new(0) }; 5];

/// What [`Host::card_steps`] took off a submission: the list that does it,
/// for the submission to run first, and the steps the CPU leaves out (their
/// list by address, their place in it).
pub(super) struct Taken {
    own: Own,
    steps: std::collections::HashSet<(usize, usize), std::hash::BuildHasherDefault<AddressHash>>,
    copied: Vec<(Arc<Shadow>, usize, usize)>,
    /// The slots to be made by the sending thread ([`steps_off`]).
    slots: Option<Slots>,
}

impl Taken {
    pub(super) fn list(&self) -> &HostList {
        &self.own.list
    }

    /// The slots left to the sending thread, if they were ([`steps_off`]).
    pub(super) fn take_slots(&mut self) -> Option<Slots> {
        self.slots.take()
    }

    /// Whether step `i` of `list` is done by this.
    pub(super) fn takes(&self, list: &HostList, i: usize) -> bool {
        self.steps.contains(&(std::ptr::from_ref(list) as usize, i))
    }

    fn copied(&self) -> impl Iterator<Item = Writer> {
        self.copied.iter().map(|(shadow, from, to)| Writer {
            shadow: Some(shadow.clone()),
            from: *from,
            to: *to,
            copy: true,
        })
    }

    /// The submission has run and landed: the list and its buffer are free.
    pub(super) fn landed(self) {
        // The host copies its steps held go; its commands stay until the
        // next use resets it.
        drop(std::mem::take(&mut *self.own.list.deferred()));
        POOL.lock().unwrap_or_else(|e| e.into_inner()).push(self.own);
    }
}

/// Since the last frame-rate line, in every build: nanoseconds of
/// [`Host::card_steps`] by part (see [`PART_NAMES`]), then the submissions
/// it looked at and those it took steps off, then nanoseconds of the slots
/// made by the sending thread ([`steps_off`]) and the submissions they were
/// of.
static PARTS: [std::sync::atomic::AtomicU64; 14] = [const { std::sync::atomic::AtomicU64::new(0) }; 14];

/// What [`PARTS`] counts, in order.
const PART_NAMES: [&str; 10] = [
    // The line looked at, its writes copied.
    "the line",
    // `blocked_by`.
    "what stops it",
    // `copied_read`.
    "copies read elsewhere",
    // `does_of`, with the checks of copies at their place.
    "the steps",
    // `plan`.
    "the plan",
    // What flights write gathered (`Holders`).
    "what flights write",
    // Holders, places, mapped pages, fill targets.
    "sources and places",
    // Our list: refreshes, copies, closed.
    "our list",
    // The slots pointed at our buffer.
    "the slots",
    // What was taken, noted.
    "the rest",
];

/// Counts into [`PARTS`].
pub(super) struct Parts(std::time::Instant);

impl Parts {
    fn begin() -> Parts {
        Parts(std::time::Instant::now())
    }

    /// What came since the last part was part `i`.
    fn part(&mut self, i: usize) {
        let now = std::time::Instant::now();
        PARTS[i].fetch_add((now - self.0).as_nanos() as u64, Ordering::Relaxed);
        self.0 = now;
    }
}

/// What [`Host::card_steps`] found besides the list it may give.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Looked {
    /// Not asked, or something stops the submission: [`late_blocked`] asks
    /// again.
    Again,
    /// The line had this many ranges written (0: none), and [`blocked_by`]
    /// found nothing of the submission they stop. Under the submission lock
    /// those ranges only go, all at once, when flights are settled
    /// ([`late_clear`]).
    Clear(usize),
}

impl Host {
    /// With flights in the air: if what keeps `runs` from being prepared
    /// now is reads of title memory that can all be done on the card
    /// ([`stage`]), the list that does them. `None` if nothing is in the
    /// way or the old wait is due. Under the submission lock.
    /// `defer_slots`: the descriptor slots are left in the list given
    /// ([`Taken::take_slots`]), for the sending thread ([`steps_off`]).
    pub(super) fn card_steps(&self, runs: &[&HostList], defer_slots: bool) -> (Option<Taken>, Looked) {
        if stage() == 0 || !relay_exact() {
            return (None, Looked::Again);
        }
        PARTS[10].fetch_add(1, Ordering::Relaxed);
        let mut parts = Parts::begin();
        let (written, copies) = {
            let line = line();
            if line.written.is_empty() {
                drop(line);
                parts.part(0);
                return (None, Looked::Clear(0));
            }
            (line.written.clone(), copies(&line))
        };
        parts.part(0);
        let blocked = blocked_by(&written, runs, false);
        parts.part(1);
        if blocked.is_none() {
            return (None, Looked::Clear(written.len()));
        }
        let read = copied_read(&copies, runs);
        parts.part(2);
        IN_PLACE_SEEN.store(false, Ordering::Relaxed);
        let taken = if read {
            Err("a copy done on the card is read through another host copy")
        } else {
            self.take_steps(&written, runs, defer_slots, &mut parts)
        };
        let taken = match taken {
            Ok(taken) => taken,
            Err(why) => {
                DONE[3].fetch_add(1, Ordering::Relaxed);
                count_refusal(why);
                if IN_PLACE_SEEN.load(Ordering::Relaxed) {
                    IN_PLACE_REFUSED.lock().unwrap_or_else(|e| e.into_inner()).0 = Some(why);
                }
                #[cfg(feature = "diagnostics")]
                refused(why);
                let _ = why;
                None
            }
        };
        parts.part(9);
        if taken.is_some() {
            PARTS[11].fetch_add(1, Ordering::Relaxed);
        }
        (taken, Looked::Again)
    }

    fn take_steps(
        &self,
        written: &[(usize, usize)],
        runs: &[&HostList],
        defer_slots: bool,
        parts: &mut Parts,
    ) -> Result<Option<Taken>, &'static str> {
        let mut spent = crate::timeline::span("steps on the card: chosen");
        let mut shader_writes = Vec::new();
        let (mut does, steps) = does_of(written, runs, placed_reads().then_some(&mut shader_writes));
        if does.iter().any(|d| matches!(d, Does::Placed { stale: true, .. })) {
            parts.part(3);
            return Err(STALE_SOURCE);
        }
        let serve = placed_fills();
        // The fills moved to a copy's source, and the host copy the copy reads it from.
        let mut sources = Vec::new();
        let moved = if !serve && placed_reads() { read_behind_placed(&mut does, written, &shader_writes, &mut sources) } else { 0 };
        let by_source = moved > 0;
        if by_source && placed_read_on_cpu(&does, written) {
            parts.part(3);
            return Err(PLACED_READER);
        }
        parts.part(3);
        let mut served = Vec::new();
        let chosen = plan_with(&does, stage(), placed_order() || by_source || serve, serve, &mut None, &mut served);
        parts.part(4);
        let chosen = chosen?;
        if chosen.is_empty() && served.is_empty() {
            return Ok(None);
        }
        // The fills given a copy at its place's bytes: the slot, and where in
        // that copy's host copy on the card they are. Checked before anything
        // is recorded or written.
        let shown = show_placed(written, runs, &does, &steps, &served)?;
        spent.next("steps on the card: what holds their bytes");
        let mut writers = {
            let line = line();
            Holders::of(&line.line, &line.landing)
        };
        parts.part(5);
        let mut ops: Vec<Op> = Vec::with_capacity(chosen.len());
        // The places read (host copy, address, bytes, level): where in the
        // buffer between their bytes are.
        let mut places: HashMap<(usize, usize, usize, u32), u64> = HashMap::default();
        // Some 2,800 fills a frame, of a few hundred places: what holds each
        // is looked for once, as long as no copy is added to the writers.
        let mut held: HashMap<(usize, usize), Arc<Shadow>> = HashMap::default();
        let mut room = HashMap::default();
        let mut end = 0u64;
        // The steps of the list the fills came from last ([`fill_to`]).
        let mut lists = None;
        for &(i, level) in &chosen {
            let Some(((src, _), (dst, _))) = reads_writes(&does[i]) else {
                continue;
            };
            let (Does::Copy { len, .. } | Does::Fill { len, .. }) = does[i] else {
                continue;
            };
            if len == 0 {
                return Err("nothing to read");
            }
            let from = match held.get(&(src, len)) {
                Some(from) => from.clone(),
                None => {
                    let from = writers.holder(src, src + len)?;
                    if from.in_place() {
                        IN_PLACE[0].fetch_add(1, Ordering::Relaxed);
                    }
                    held.insert((src, len), from.clone());
                    from
                }
            };
            // A fill moved to a copy's source reads it where the copy does, or not at all.
            if let Ok(k) = sources.binary_search_by_key(&i, |&(fill, _)| fill)
                && sources[k].1 != 0
                && sources[k].1 != Arc::as_ptr(&from) as usize
            {
                return Err(OTHER_SOURCE);
            }
            let place = (Arc::as_ptr(&from) as usize, src, len, level);
            let at = match places.get(&place) {
                Some(&at) => at,
                None => {
                    if end + len as u64 > BETWEEN {
                        return Err("too much at once");
                    }
                    if !mapped(src, src + len, &mut room) {
                        return Err("not all of what it reads is mapped");
                    }
                    let at = end;
                    end = (end + len as u64).next_multiple_of(256);
                    places.insert(place, at);
                    at
                }
            };
            let to = match does[i] {
                Does::Copy { .. } => {
                    let to = writers.holder(dst, dst + len)?;
                    if to.in_place() {
                        // (Only reads in place: [`in_place_precise`].)
                        return Err("a copy writes title memory in place");
                    }
                    if elsewhere(&does, Arc::as_ptr(&to) as usize, dst, dst + len) {
                        return Err("another host copy of what it writes is read");
                    }
                    if !mapped(dst, dst + len, &mut room) {
                        return Err("not all of what it writes is mapped");
                    }
                    // What the steps behind it read of it is in that host
                    // copy, or nowhere.
                    writers.push(&to, dst, dst + len);
                    held.clear();
                    To::Copy(to, dst)
                }
                _ => match fill_to(runs, steps[i], &mut lists) {
                    Some(FillTo::Slot(heap, index)) => To::Slot(heap, index),
                    Some(FillTo::Buffer(buffer)) => To::Buffer(buffer),
                    None => continue,
                },
            };
            ops.push(Op {
                from: (from, src),
                len,
                at,
                level,
                to,
            });
        }
        drop(lists);
        parts.part(6);
        spent.next("steps on the card: the list");
        let Some(own) = self.own_list() else {
            return Err("no host list or buffer for it");
        };
        // First every refresh, then the writes: the bytes compared with are
        // the title's. (One step for each host copy, over all that is read of
        // it: a flush brings a copy up to date from the first range asked for
        // to the last, whatever the steps.)
        let mut spans: ByCopy<(Arc<Shadow>, usize, usize)> = ByCopy::default();
        for op in &ops {
            let to = match &op.to {
                To::Copy(to, dst) => Some((to, *dst)),
                _ => None,
            };
            for (shadow, at) in std::iter::once((&op.from.0, op.from.1)).chain(to) {
                let span = spans.entry(Arc::as_ptr(shadow) as usize).or_insert_with(|| (shadow.clone(), at, at + op.len));
                (span.1, span.2) = (span.1.min(at), span.2.max(at + op.len));
            }
        }
        for (shadow, from, to) in spans.into_values() {
            shadow.refresh(&own.list, from as u64, (to - from) as u64);
        }
        let mut copied = Vec::new();
        for op in &ops {
            if let To::Copy(to, dst) = &op.to {
                to.gpu_writes(&own.list, *dst as u64, op.len as u64);
                copied.push((to.clone(), *dst, *dst + op.len));
            }
        }
        #[cfg(feature = "diagnostics")]
        own.list.note_op(|| format!("{} copies of title memory done on the card, {end} bytes (VICTORY_CARD_STEPS)", ops.len()));
        // (No level when every taken fill is shown a copy at its place: our
        // list then goes to the card empty.)
        let levels = if ops.is_empty() { 0 } else { ops.iter().map(|op| op.level).max().unwrap_or(0) + 1 };
        for level in 0..levels {
            let mut reads = Vec::new();
            let mut writes = Vec::new();
            for op in ops.iter().filter(|op| op.level == level) {
                let len = op.len as u64;
                let read = (&op.from.0.buffer, op.from.0.offset(op.from.1 as u64), op.at, len);
                // (Each place once.)
                if places.remove(&(Arc::as_ptr(&op.from.0) as usize, op.from.1, op.len, level)).is_some() {
                    reads.push(read);
                }
                match &op.to {
                    To::Copy(to, dst) => writes.push((&to.buffer, to.offset(*dst as u64), op.at, len)),
                    To::Buffer(buffer) => writes.push((buffer, 0, op.at, len)),
                    To::Slot(..) => {}
                }
            }
            record(level == 0, &own.list.list, &own.between, &reads, &writes);
        }
        own.list.close();
        // SAFETY: a live buffer.
        let gpu = unsafe { own.between.GetGPUVirtualAddress() };
        parts.part(7);
        spent.next("steps on the card: the slots");
        let slots = Slots {
            between: own.between.clone(),
            gpu,
            slots: ops
                .iter()
                .filter_map(|op| match &op.to {
                    To::Slot(heap, index) => Some((*heap, *index, op.at, op.len as u32)),
                    _ => None,
                })
                .collect(),
        };
        let slots = if slots.slots.is_empty() {
            None
        } else if defer_slots {
            Some(slots)
        } else {
            slots.make();
            None
        };
        for s in &shown {
            crate::descriptor::constant_slot(s.heap, s.index, &s.shadow.buffer, s.gpu, s.len);
        }
        parts.part(8);
        let copies = ops.iter().filter(|op| matches!(op.to, To::Copy(..))).count();
        DONE[0].fetch_add((ops.len() - copies) as u64, Ordering::Relaxed);
        DONE[1].fetch_add(copies as u64, Ordering::Relaxed);
        DONE[2].fetch_add(ops.iter().map(|op| op.len as u64).sum(), Ordering::Relaxed);
        DONE[4].fetch_add(moved as u64, Ordering::Relaxed);
        IN_PLACE[1].fetch_add(ops.iter().filter(|op| op.from.0.in_place()).count() as u64, Ordering::Relaxed);
        SERVED.fetch_add(shown.len() as u64, Ordering::Relaxed);
        #[cfg(feature = "diagnostics")]
        noted(&ops);
        spent.end();
        Ok(Some(Taken {
            own,
            steps: chosen.iter().map(|&(i, _)| steps[i]).chain(served.iter().map(|&(i, _)| steps[i])).collect(),
            copied,
            slots,
        }))
    }

    /// A list of ours open for recording, and its buffer.
    fn own_list(&self) -> Option<Own> {
        let pooled = POOL.lock().unwrap_or_else(|e| e.into_inner()).pop();
        if let Some(own) = pooled {
            own.list.reset();
            return Some(own);
        }
        let between = self.uav_buffer(BETWEEN)?;
        name(&between, || "copies of title memory on the card".into());
        let list = self.new_list().ok()?;
        Some(Own { list, between })
    }
}

/// Diagnostics: the copies and fills done on the card since the last
/// frame-rate line, by bytes, host copy read and host copy written (start
/// and length; zeros for a fill): how many, and the last title addresses.
#[cfg(feature = "diagnostics")]
type Noted = std::collections::HashMap<(usize, (u64, u64), (u64, u64)), (u64, usize, usize)>;
#[cfg(feature = "diagnostics")]
static NOTED: Mutex<Option<Noted>> = Mutex::new(None);

#[cfg(feature = "diagnostics")]
fn noted(ops: &[Op]) {
    let mut noted = NOTED.lock().unwrap_or_else(|e| e.into_inner());
    let noted = noted.get_or_insert_with(Default::default);
    for op in ops {
        let (to, dst) = match &op.to {
            To::Copy(to, dst) => (to.span(), *dst),
            To::Slot(..) | To::Buffer(_) => ((0, 0), 0),
        };
        let e = noted.entry((op.len, op.from.0.span(), to)).or_default();
        *e = (e.0 + 1, op.from.1, dst);
    }
}

/// Why submissions were refused since the last line, and how often (few a frame: a list is enough).
static REFUSALS: std::sync::Mutex<Vec<(&'static str, u32)>> = std::sync::Mutex::new(Vec::new());

fn count_refusal(why: &'static str) {
    count_in(&REFUSALS, why);
}

/// Counts `why` once more in `counts`.
fn count_in(counts: &Mutex<Vec<(&'static str, u32)>>, why: &'static str) {
    let mut all = counts.lock().unwrap_or_else(|e| e.into_inner());
    match all.iter_mut().find(|(w, _)| std::ptr::eq(*w, why)) {
        Some((_, n)) => *n += 1,
        None => all.push((why, 1)),
    }
}

/// For the frame-rate line.
pub(super) fn log(frames: f64) {
    if stage() == 0 {
        return;
    }
    let refusals = std::mem::take(&mut *REFUSALS.lock().unwrap_or_else(|e| e.into_inner()));
    if !refusals.is_empty() {
        let all: Vec<String> = refusals.iter().map(|(why, n)| format!("{:.2} {why}", f64::from(*n) / frames)).collect();
        tracing::info!("submissions refused for the card's steps, per frame: {}", all.join("; "));
    }
    if crate::inplace::constants_on() {
        let n: [u64; 4] = std::array::from_fn(|i| IN_PLACE[i].swap(0, Ordering::Relaxed));
        let by = std::mem::take(&mut IN_PLACE_REFUSED.lock().unwrap_or_else(|e| e.into_inner()).1);
        let by: Vec<String> =
            by.iter().map(|(why, w, us)| format!("{:.2} waits {:.1} ms {why}", *w as f64 / frames, *us as f64 / 1e3 / frames)).collect();
        tracing::info!(
            "reads of title memory in place under flights' writes, per frame (VICTORY_INPLACE_PRECISE={}): {:.2} checked, {:.2} done on \
             the card without a wait; {:.2} waits, {:.1} ms{}{}",
            u8::from(in_place_precise()),
            n[0] as f64 / frames,
            n[1] as f64 / frames,
            n[2] as f64 / frames,
            n[3] as f64 / 1e3 / frames,
            if by.is_empty() { "" } else { ", by reason: " },
            by.join("; "),
        );
    }
    let d: Vec<f64> = DONE.iter().map(|d| d.swap(0, Ordering::Relaxed) as f64 / frames).collect();
    let left = std::mem::take(&mut *PLACED_LEFT.lock().unwrap_or_else(|e| e.into_inner()));
    let left: Vec<String> = left.iter().map(|(why, n)| format!("{:.2} {why}", f64::from(*n) / frames)).collect();
    tracing::info!(
        "steps done on the card instead of waiting for flights, per frame (VICTORY_CARD_STEPS={}): {:.2} fills, {:.2} buffer \
         copies, {:.1} KB; {:.2} submissions refused and waited; {:.2} fills read where a copy at its place takes its bytes \
         from (VICTORY_PLACED_READS){}{}",
        stage(),
        d[0],
        d[1],
        d[2] / 1024.0,
        d[3],
        d[4],
        if left.is_empty() { "" } else { ", left reading its destination: " },
        left.join("; "),
    );
    let p: [f64; 14] = std::array::from_fn(|i| PARTS[i].swap(0, Ordering::Relaxed) as f64 / frames);
    let ms = |i: usize| p[i] / 1e6;
    let all: f64 = (0..PART_NAMES.len()).map(ms).sum();
    let split: Vec<String> = PART_NAMES.iter().enumerate().map(|(i, name)| format!("{:.2} {name}", ms(i))).collect();
    tracing::info!(
        "planning steps done on the card, per frame: {all:.2} ms over {:.1} submissions looked at ({:.1} with steps taken off): {}; \
         off the submitting thread (VICTORY_STEPS_OFF={}): {:.2} ms the slots made by the sending thread, of {:.1} submissions",
        p[10],
        p[11],
        split.join(", "),
        u8::from(steps_off()),
        ms(12),
        p[13],
    );
    let served = SERVED.swap(0, Ordering::Relaxed) as f64 / frames;
    if placed_fills() {
        tracing::info!(
            "fills behind a copy at its place shown that copy's bytes on the card, per frame (VICTORY_PLACED_FILLS=1): {served:.2}"
        );
    }
    #[cfg(feature = "diagnostics")]
    {
        let noted = NOTED.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default();
        let mut noted: Vec<_> = noted.into_iter().collect();
        noted.sort_unstable_by_key(|(_, e)| std::cmp::Reverse(e.0));
        for ((len, from, to), (n, src, dst)) in noted.into_iter().take(5) {
            let n = n as f64 / frames;
            if to.1 == 0 {
                tracing::info!("done on the card, per frame: {n:.2} fills of {len:#x} bytes from the host copy of {:#x}+{:#x} (last {src:#x})", from.0, from.1);
            } else {
                tracing::info!(
                    "done on the card, per frame: {n:.2} copies of {len:#x} bytes from the host copy of {:#x}+{:#x} (last {src:#x}) \
                     to that of {:#x}+{:#x} (last {dst:#x})",
                    from.0,
                    from.1,
                    to.0,
                    to.1
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(dst: usize, src: usize, len: usize, asked: bool) -> Does {
        Does::Copy { dst, src, len, asked }
    }

    fn fill(src: usize, len: usize, asked: bool) -> Does {
        Does::Fill { src, len, asked, to: true }
    }

    fn stuck(src: usize, len: usize) -> Does {
        Does::Fill { src, len, asked: false, to: false }
    }

    /// [`plan_with`] without fills served by copies at their place.
    fn plan(does: &[Does], stage: u32, by_order: bool, behind: &mut Option<(usize, usize)>) -> Result<Vec<(usize, u32)>, &'static str> {
        plan_with(does, stage, by_order, false, behind, &mut Vec::new())
    }

    /// What is done on the card, as (place, level), in stage 2.
    fn planned(does: &[Does]) -> Vec<(usize, u32)> {
        plan(does, 2, true, &mut None).unwrap()
    }

    /// Only what is asked for is taken, all of it, and a step that stands
    /// in none of their ways stays where it is.
    #[test]
    fn steps_apart_from_one_another_are_taken() {
        let does = [
            copy(1000, 5000, 100, false),
            fill(2000, 64, true),
            Does::Refresh { shadow: 1, from: 0, to: 9000 },
            copy(3000, 6000, 100, true),
            fill(1000, 64, false),
            Does::Read { from: 3100, to: 4000, asked: false },
            stuck(3100, 5),
        ];
        assert_eq!(planned(&does), [(1, 0), (3, 0)]);
        // Two fills of the same bytes.
        assert_eq!(plan(&[fill(0, 64, true), fill(32, 64, true)], 1, true, &mut None), Ok(vec![(0, 0), (1, 0)]));
        assert_eq!(plan(&[fill(0, 64, false)], 1, true, &mut None), Ok(vec![]));
        // Ends that touch are apart.
        let does = [
            copy(1000, 5000, 100, true),
            copy(900, 9000, 100, false),
            copy(1100, 9000, 5, false),
            copy(4900, 9000, 100, false),
        ];
        assert_eq!(planned(&does), [(0, 0)]);
    }

    /// What depends on a taken step, or it on it, is taken too, on the level
    /// the order of the steps asks for.
    #[test]
    fn steps_that_depend_on_one_another_are_taken_in_order() {
        let taken = copy(1000, 5000, 100, true);
        // Reads what it writes, behind and ahead of it.
        assert_eq!(planned(&[taken, fill(1099, 64, false)]), [(0, 0), (1, 1)]);
        assert_eq!(planned(&[fill(1099, 64, false), taken]), [(0, 0), (1, 1)]);
        assert_eq!(planned(&[taken, copy(7000, 1050, 10, false)]), [(0, 0), (1, 1)]);
        // Writes what it reads, and what it writes.
        assert_eq!(planned(&[copy(5099, 9000, 1, false), taken]), [(0, 0), (1, 1)]);
        assert_eq!(planned(&[taken, copy(5099, 9000, 1, false)]), [(0, 0), (1, 1)]);
        assert_eq!(planned(&[taken, copy(999, 9000, 2, false)]), [(0, 0), (1, 1)]);
        // The same list twice.
        assert_eq!(planned(&[taken, taken]), [(0, 0), (1, 1)]);
        // A chain, with steps apart from it in between, and two fills of one
        // copy on one level.
        let does = [
            copy(8000, 7000, 50, false),
            taken,
            copy(2000, 1010, 20, false),
            fill(90_000, 10, false),
            fill(2000, 20, false),
            fill(2010, 20, true),
            copy(1000, 2005, 5, false),
            fill(1000, 100, false),
        ];
        assert_eq!(planned(&does), [(1, 0), (2, 1), (4, 2), (5, 2), (6, 2), (7, 3)]);
        // A fill is in nobody's way.
        assert_eq!(planned(&[taken, fill(5000, 100, false)]), [(0, 0)]);
        // A copy ahead that a taken one only shares its source with.
        assert_eq!(planned(&[copy(7000, 5000, 10, false), taken]), [(1, 0)]);
    }

    /// A copy at its place in a list is in the way of what reads or writes its
    /// bytes behind it, not of what did ahead of it.
    #[test]
    fn copies_at_their_place_stand_in_the_way_of_what_is_behind_them() {
        let placed = Does::Placed { dst: 2000, src: 3000, len: 64, source: 0, stale: false };
        let behind = |does: &[Does]| {
            let mut found = None;
            let refused = plan(does, 2, true, &mut found);
            assert!(refused.is_ok() || found.is_some() && refused == Err(BEHIND_PLACED));
            assert_eq!(plan(does, 2, false, &mut None).is_err(), does.len() > 1 && !matches!(does, [_, Does::Fill { src: 5000, .. }]));
            found
        };
        assert_eq!(behind(&[fill(2032, 64, true), placed]), None);
        assert_eq!(behind(&[placed, fill(2032, 64, true)]), Some((0, 1)));
        assert_eq!(behind(&[placed, fill(5000, 64, true)]), None);
        assert_eq!(behind(&[fill(2000, 8, true), placed, fill(2000, 8, true)]), Some((1, 2)));
        // One that writes what it copies from, and one that writes over it.
        assert_eq!(behind(&[copy(3000, 5000, 8, true), placed]), None);
        assert_eq!(behind(&[placed, copy(3000, 5000, 8, true)]), Some((0, 1)));
        assert_eq!(behind(&[copy(2060, 5000, 8, true), placed]), None);
        assert_eq!(behind(&[placed, copy(2060, 5000, 8, true)]), Some((0, 1)));
    }

    /// With `VICTORY_PLACED_FILLS`: (what is done in front, fills served by a
    /// copy at its place), or why not.
    fn serving(does: &[Does]) -> Result<(Vec<(usize, u32)>, Vec<(usize, usize)>), &'static str> {
        let mut served = Vec::new();
        plan_with(does, 2, true, true, &mut None, &mut served).map(|chosen| (chosen, served))
    }

    /// A fill behind a copy at its place that reads only what the copy writes
    /// is given the copy's bytes and stands in nobody's way; anything else
    /// behind the copy that touches its bytes refuses as before.
    #[test]
    fn fills_behind_a_copy_at_its_place_are_shown_its_bytes() {
        let placed = Does::Placed { dst: 2000, src: 3000, len: 64, source: 0, stale: false };
        // Inside it, at its ends, and twice.
        assert_eq!(serving(&[placed, fill(2032, 32, true)]), Ok((vec![], vec![(1, 0)])));
        assert_eq!(serving(&[placed, fill(2000, 64, true), fill(2000, 8, true)]), Ok((vec![], vec![(1, 0), (2, 0)])));
        // Beside it, the others are still done in front; ahead of it, it
        // reads what was there before.
        assert_eq!(serving(&[placed, fill(2000, 8, true), fill(5000, 8, true)]), Ok((vec![(2, 0)], vec![(1, 0)])));
        assert_eq!(serving(&[fill(2000, 8, true), placed]), Ok((vec![(0, 0)], vec![])));
        // Without the switch, refused as before.
        assert_eq!(plan(&[placed, fill(2032, 32, true)], 2, true, &mut None), Err(BEHIND_PLACED));
        // Past its end: part of it is not the copy's.
        assert_eq!(serving(&[placed, fill(2032, 64, true)]), Err(BEHIND_PLACED));
        // A later copy at its place over part of it decides, and does not
        // hold all of it.
        let over = Does::Placed { dst: 2040, src: 4000, len: 8, source: 0, stale: false };
        assert_eq!(serving(&[placed, over, fill(2000, 64, true)]), Err(BEHIND_PLACED));
        assert_eq!(serving(&[placed, over, fill(2040, 8, true)]), Ok((vec![], vec![(2, 1)])));
        // Something behind it reads its bytes on the CPU: title memory, where
        // they are only once the flights have landed.
        assert_eq!(serving(&[placed, fill(2000, 8, true), Does::Read { from: 2010, to: 2012, asked: false }]), Err(BEHIND_PLACED));
        assert_eq!(serving(&[placed, fill(2000, 8, true), fill(2050, 4, false)]), Err(BEHIND_PLACED));
        assert_eq!(serving(&[placed, fill(2000, 8, true), Does::Placed { dst: 6000, src: 2010, len: 8, source: 0, stale: false }]), Err(BEHIND_PLACED));
        // A copy behind it in its way still refuses.
        assert_eq!(serving(&[placed, fill(2000, 8, true), copy(2000, 5000, 8, true)]), Err(BEHIND_PLACED));
    }

    /// Whatever the steps, done level by level (in a level every read
    /// before every write) they read and leave what they read and leave one
    /// after the other, the CPU's steps ahead of all of them.
    #[test]
    fn levels_do_what_the_order_does() {
        let mut seed = 12345u32;
        let mut random = move |n: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) % n
        };
        let (mut done, mut refused) = (0, 0);
        for _ in 0..4000 {
            let does: Vec<Does> = (0..2 + random(9))
                .map(|_| {
                    let (at, other, len) = (random(60) as usize, random(60) as usize, 1 + random(8) as usize);
                    let asked = random(4) == 0;
                    match random(8) {
                        0..4 => copy(at, other, len, asked),
                        4..6 => fill(at, len, asked),
                        6 => stuck(at, len),
                        _ => Does::Read { from: at, to: at + len, asked: false },
                    }
                })
                .collect();
            let Ok(chosen) = plan(&does, 2, true, &mut None) else {
                refused += 1;
                continue;
            };
            done += 1;
            let start: Vec<u32> = (0..80).collect();
            // One after the other: what each reads, and what is left.
            let mut memory = start.clone();
            let mut wanted = Vec::new();
            for d in &does {
                let (from, to) = match *d {
                    Does::Read { from, to, .. } => (from, to),
                    _ => reads_writes(d).unwrap().0,
                };
                wanted.push(memory[from..to].to_vec());
                if let Does::Copy { dst, src, len, .. } = *d {
                    memory.copy_within(src..src + len, dst);
                }
            }
            // The CPU's, then the card's.
            let mut cpu = start.clone();
            let taken = |i: usize| chosen.iter().any(|c| c.0 == i);
            for (i, d) in does.iter().enumerate().filter(|&(i, _)| !taken(i)) {
                let (from, to) = match *d {
                    Does::Read { from, to, .. } => (from, to),
                    _ => reads_writes(d).unwrap().0,
                };
                assert_eq!(cpu[from..to], wanted[i][..], "step {i} of {does:?}");
                if let Does::Copy { dst, src, len, .. } = *d {
                    cpu.copy_within(src..src + len, dst);
                }
            }
            let mut card = cpu.clone();
            for level in 0..=chosen.iter().map(|c| c.1).max().unwrap_or(0) {
                let of: Vec<usize> = chosen.iter().filter(|c| c.1 == level).map(|c| c.0).collect();
                let before = card.clone();
                for i in of {
                    let ((from, to), (dst, _)) = reads_writes(&does[i]).unwrap();
                    assert_eq!(before[from..to], wanted[i][..], "step {i} of {does:?}: {chosen:?}");
                    if matches!(does[i], Does::Copy { .. }) {
                        card[dst..dst + to - from].copy_from_slice(&before[from..to]);
                    }
                }
            }
            assert_eq!(card, memory, "{does:?}: {chosen:?}");
        }
        assert!(done > 500 && refused > 100, "{done} {refused}");
    }

    /// What cannot be done on the card refuses the lot, where it stands in
    /// the way.
    #[test]
    fn a_fill_behind_a_copy_at_its_place_reads_where_the_copy_does() {
        let fill = |src| Does::Fill { src, len: 0x100, asked: true, to: true };
        let placed = |dst, src| Does::Placed { dst, src, len: 0x200, source: 0, stale: false };
        let moved = |does: &mut [Does], written: &[(usize, usize)], shaders: &[(usize, usize, usize)]| {
            read_behind_placed(does, written, shaders, &mut Vec::new())
        };
        let mut does = vec![fill(0x1000), placed(0x1000, 0x9000), fill(0x1080), fill(0x1180)];
        // Ahead of the copy: as it was. Behind it and inside: from the source. Partly outside: as it was.
        assert_eq!(moved(&mut does, &[(0x1000, 0x1200)], &[]), 1);
        assert!(matches!(does[0], Does::Fill { src: 0x1000, .. }));
        assert!(matches!(does[2], Does::Fill { src: 0x9080, .. }));
        assert!(matches!(does[3], Does::Fill { src: 0x1180, .. }));
        // The one partly outside is still in the copy's way; without it nothing is.
        assert_eq!(plan(&does, 2, true, &mut None), Err(BEHIND_PLACED));
        does.pop();
        assert!(plan(&does, 2, true, &mut None).is_ok());
        // A buffer copy between them that writes what the fill reads: left alone.
        let mut does = vec![placed(0x1000, 0x9000), Does::Copy { dst: 0x1040, src: 0x5000, len: 0x80, asked: false }, fill(0x1080)];
        assert_eq!(moved(&mut does, &[(0x1000, 0x1200)], &[]), 0);
        // Nothing in the air writes any of it: the CPU's fill is right.
        let mut does = vec![placed(0x1000, 0x9000), Does::Fill { src: 0x1080, len: 0x100, asked: false, to: true }];
        assert_eq!(moved(&mut does, &[(0x4000, 0x5000)], &[]), 0);
        // Two copies in a row: left alone.
        let mut does = vec![placed(0x9000, 0x7000), placed(0x1000, 0x9000), fill(0x1080)];
        assert_eq!(moved(&mut does, &[(0x1000, 0x1200)], &[]), 0);
        // Shaders write the source ahead of the copy: left alone; behind it: moved.
        let mut does = vec![placed(0x1000, 0x9000), fill(0x1080)];
        assert_eq!(moved(&mut does, &[(0x1000, 0x1200)], &[(0x9100, 0x9104, 0)]), 0);
        assert_eq!(moved(&mut does, &[(0x1000, 0x1200)], &[(0x9100, 0x9104, 1)]), 1);
    }

    #[test]
    fn steps_in_the_way_are_refused() {
        let taken = copy(1000, 5000, 100, true);
        assert!(plan(&[taken, Does::Run], 2, true, &mut None).is_err());
        // A texture that itself waits for flights; a fill that cannot be
        // taken but waits.
        assert!(plan(&[taken, Does::Read { from: 1, to: 2, asked: true }], 2, true, &mut None).is_err());
        assert!(plan(&[Does::Fill { src: 1, len: 1, asked: true, to: false }], 2, true, &mut None).is_err());
        // Reads on the CPU of what it writes: behind it, not ahead of it.
        for read in [Does::Read { from: 900, to: 1001, asked: false }, stuck(1050, 3)] {
            assert!(plan(&[taken, read], 2, true, &mut None).is_err(), "{read:?} behind");
            assert_eq!(planned(&[read, taken]), [(1, 0)], "{read:?} ahead");
        }
        // Also of what is taken along.
        assert!(plan(&[taken, copy(3000, 1000, 10, false), stuck(3005, 1)], 2, true, &mut None).is_err());
        // Into itself, and copies without stage 2.
        assert!(plan(&[copy(1000, 1050, 100, true)], 2, true, &mut None).is_err());
        assert!(plan(&[taken], 1, true, &mut None).is_err());
        assert!(plan(&[fill(1000, 4, true), copy(1000, 5000, 100, false)], 1, true, &mut None).is_err());
    }

    #[test]
    fn a_refresh_of_another_host_copy_is_seen() {
        let does = [Does::Refresh { shadow: 7, from: 100, to: 200 }];
        assert!(!elsewhere(&does, 7, 100, 200));
        assert!(elsewhere(&does, 8, 199, 300));
        assert!(!elsewhere(&does, 8, 200, 300));
    }

    /// A value written behind a flight, or a read-back, is in no host copy
    /// before it lands.
    #[test]
    fn what_no_host_copy_holds_is_refused() {
        let writers = [Writer { shadow: None, from: 100, to: 108, copy: false }];
        assert!(holder(&writers, 104, 120).is_err());
    }

    /// Reads are all before writes, between two buffers and within one, and
    /// the buffers are usable in the lists that follow in the same call.
    #[test]
    fn the_card_copies_what_is_recorded() {
        let Some(host) = host() else {
            return; // no host GPU
        };
        let (a, a_data) = host.shared_buffer(1 << 16).unwrap();
        let (b, b_data) = host.shared_buffer(1 << 16).unwrap();
        // SAFETY: mappings of 64 KiB.
        let (a_bytes, b_bytes) =
            unsafe { (std::slice::from_raw_parts_mut(a_data, 1 << 16), std::slice::from_raw_parts_mut(b_data, 1 << 16)) };
        for (i, (x, y)) in a_bytes.iter_mut().zip(b_bytes.iter_mut()).enumerate() {
            (*x, *y) = (i as u8 ^ (i >> 8) as u8, 0xee);
        }
        let was = a_bytes.to_vec();
        let own = host.own_list().unwrap();
        // Within `a` (there and back), from `a` to `b`, and a read alone.
        record(
            true,
            &own.list.list,
            &own.between,
            &[(&a, 33, 0, 100), (&a, 2000, 256, 100), (&a, 5001, 512, 7), (&a, 9, 1024, 4)],
            &[(&a, 2000, 0, 100), (&a, 33, 256, 100), (&b, 77, 512, 7)],
        );
        // A level behind it, of what it wrote.
        record(false, &own.list.list, &own.between, &[(&b, 77, 2048, 7)], &[(&b, 1077, 2048, 7)]);
        own.list.close();
        // A list behind it that uses the buffers in other ways.
        let next = host.new_list().unwrap();
        let (out, out_data) = host.shared_buffer(1 << 16).unwrap();
        // SAFETY: an open list; live buffers.
        unsafe {
            next.list.CopyBufferRegion(&out, 0, &own.between, 1024, 4);
            next.list.CopyBufferRegion(&b, 4096, &a, 33, 100);
        }
        next.close();
        host.execute(&[&own.list, &next]);
        // With the debug layer (`VICTORY_D3D12_DEBUG=1`, diagnostics).
        assert_eq!(host.log_messages(), None);
        assert_eq!(a_bytes[2000..2100], was[33..133]);
        assert_eq!(a_bytes[33..133], was[2000..2100]);
        assert_eq!(b_bytes[77..84], was[5001..5008]);
        assert_eq!(b_bytes[1077..1084], was[5001..5008]);
        assert_eq!(b_bytes[4096..4196], was[2000..2100]);
        // SAFETY: a mapping of 64 KiB.
        assert_eq!(unsafe { std::slice::from_raw_parts(out_data, 4) }, &was[9..13]);
        assert!(b_bytes[..77].iter().all(|&x| x == 0xee));
        a_bytes[2000..2100].copy_from_slice(&was[2000..2100]);
        a_bytes[33..133].copy_from_slice(&was[33..133]);
        assert_eq!(a_bytes, &was[..]);
        // As the landing does: its next use records anew.
        POOL.lock().unwrap().push(own);
        let own = host.own_list().unwrap();
        own.list.close();
    }

    /// The whole way, in a process of its own with the relay on:
    /// `VICTORY_RELAY=2 VICTORY_CARD_STEPS=2 cargo test -p victory-gpu --lib
    /// card_steps -- --ignored --test-threads=1`. A flight's list writes
    /// part of what the next submission's copy reads, the title wrote the
    /// rest; the copy is done on the card behind the flight, and a second
    /// one reads what the first wrote. Title memory ends as on the CPU.
    #[test]
    #[ignore = "wants VICTORY_RELAY=2 VICTORY_CARD_STEPS=2 and a process of its own"]
    fn a_copy_behind_a_flight_reads_what_the_flight_wrote() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE, VirtualAlloc};
        const LEN: usize = 4 << 20;
        // Without it (`TEST_UNWATCHED=1`) the title's bytes cannot be put in
        // under a flight's writes: the flights that declared them are waited
        // for.
        let write_watch = if std::env::var_os("TEST_UNWATCHED").is_some() { 0 } else { 0x20_0000 };
        let Some(host) = host() else {
            return;
        };
        assert!(relay_exact() && stage() == 2, "set VICTORY_RELAY=2 VICTORY_CARD_STEPS=2");
        // Two title buffers: in the first a copy within it, from it into the
        // second, and back.
        let (title, start) = {
            // SAFETY: memory of our own, never freed.
            let base = unsafe { VirtualAlloc(std::ptr::null(), LEN, MEM_RESERVE | MEM_COMMIT | write_watch, PAGE_READWRITE) }.cast::<u8>();
            assert!(!base.is_null());
            // SAFETY: `LEN` bytes just committed.
            (unsafe { std::slice::from_raw_parts_mut(base, LEN) }, base as usize)
        };
        const HALF: usize = LEN / 2;
        crate::shadow::register(0x1111, start as u64, HALF as u64);
        crate::shadow::register(0x2222, (start + HALF) as u64, HALF as u64);
        let first = crate::shadow::find(start as u64, 64).unwrap();
        let (slow_from, slow_to) = (host.uav_buffer(64 << 20).unwrap(), host.uav_buffer(64 << 20).unwrap());
        let before = DONE[1].load(Ordering::Relaxed);
        let mut lists = Vec::new();
        for round in 0..8usize {
            // The title writes; then a "shader" of a flight writes 300 bytes
            // of what the copy reads, behind some work.
            let seed = |i: usize| (i * 7 + round * 13 + i / 251) as u8;
            for (i, b) in title[4000..6000].iter_mut().enumerate() {
                *b = seed(i);
            }
            let (upload, data) = host.upload_buffer(4096).unwrap();
            for i in 0..300 {
                // SAFETY: inside the mapping.
                unsafe { data.add(i).write(0x80 | (round * 31 + i) as u8) };
            }
            let a = host.new_list().unwrap();
            first.refresh(&a, start as u64, HALF as u64);
            first.gpu_writes(&a, start as u64, HALF as u64);
            // SAFETY: an open list; live buffers.
            unsafe {
                for _ in 0..24 {
                    a.list.CopyBufferRegion(&slow_to, 0, &slow_from, 0, 64 << 20);
                }
                a.list.CopyBufferRegion(&first.buffer, 4500, &upload, 0, 300);
                a.list
                    .ResourceBarrier(&[transition(&first.buffer, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COMMON)]);
            }
            a.close();
            host.execute_own(&a);
            // With the flight in the air, beside what it writes.
            for (i, b) in title[5300..5400].iter_mut().enumerate() {
                *b = seed(1300 + i) ^ 0x5c;
            }
            // Thousands of runs of bytes of its own.
            for b in title[1_700_000..1_708_000].iter_mut().step_by(2) {
                *b = 1 + round as u8;
            }
            // Into the second buffer, and within the first.
            let b = host.new_list().unwrap();
            b.defer_copy((start + HALF + 100) as *mut u8, (start + 4001) as *const u8, 1500);
            b.defer_copy((start + 900_001) as *mut u8, (start + 4400) as *const u8, 777);
            b.defer_copy((start + HALF + 10_000) as *mut u8, (start + 1_700_000) as *const u8, 8000);
            // What depends on them: a copy of the first copy, upload memory
            // filled from that, and the first one's bytes copied over.
            b.defer_copy((start + 1_500_000) as *mut u8, (start + HALF + 600) as *const u8, 700);
            let (staging, staged) = b.upload(host, 4096).unwrap();
            b.defer_fill_buffer(&staging, staged, (start + 1_500_100) as *const u8, 500);
            b.defer_copy((start + HALF + 300) as *mut u8, (start + 8000) as *const u8, 64);
            b.close();
            host.execute_own(&b);
            // What the first wrote, read by the next submission.
            let c = host.new_list().unwrap();
            c.defer_copy((start + 1_200_000) as *mut u8, (start + HALF + 100) as *const u8, 1500);
            c.close();
            let number = host.execute_own(&c);
            settle_now(WHY_SYNC);
            assert!(FINISHED.load(Ordering::Acquire) >= number);
            let wanted: Vec<u8> = (0..2000)
                .map(|i| match i {
                    500..800 => 0x80 | (round * 31 + i - 500) as u8,
                    1300..1400 => seed(i) ^ 0x5c,
                    _ => seed(i),
                })
                .collect();
            assert!(title[4000..6000] == wanted[..], "what the flight wrote, round {round}");
            // (The copy over the first one's bytes came last.)
            let mut over = wanted[1..1501].to_vec();
            over[200..264].fill(0);
            assert!(title[HALF + 100..HALF + 1600] == over[..], "the copy to the other buffer, round {round}");
            assert!(title[1_500_000..1_500_700] == wanted[501..1201], "the copy behind a copy, round {round}");
            // SAFETY: the mapping, which the flight wrote and has landed.
            let staged = unsafe { std::slice::from_raw_parts(staged, 500) };
            assert!(staged == &wanted[601..1101], "the fill behind it, round {round}");
            assert!(title[900_001..900_778] == wanted[400..1177], "the copy within the buffer, round {round}");
            assert!(title[1_200_000..1_201_500] == over[..], "the copy of the copy, round {round}");
            assert!(title[HALF..HALF + 100].iter().all(|&x| x == 0));
            assert!(title[HALF + 1600..HALF + 10_000].iter().all(|&x| x == 0));
            assert!(title[HALF + 18_000..].iter().all(|&x| x == 0));
            let runs = &title[HALF + 10_000..HALF + 18_000];
            assert!(runs.chunks(2).all(|b| b == [1 + round as u8, 0]), "the runs, round {round}");
            a.keep(&upload);
            lists.extend([a, b, c]);
        }
        assert_eq!(host.log_messages(), None);
        let done = DONE[1].load(Ordering::Relaxed) - before;
        eprintln!("{done} of 48 copies were done on the card, {} submissions waited", DONE[3].load(Ordering::Relaxed));
        eprintln!("settles for title memory under shader writes: {}", LATE_STATS[WHY_STALE].load(Ordering::Relaxed));
        assert!(done >= 20, "only {done} copies were done on the card");
    }
}
