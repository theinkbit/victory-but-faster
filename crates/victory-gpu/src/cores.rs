//! Which processors our own threads run on, where a processor has two kinds
//! of cores. `cpu_sets` and `keep_on_fast_cores` are fxceless/victory-fork's
//! (`framelog.rs`, commit 0b0074e0, GPL-3.0-or-later, as this).

/// One of the system's processor sets.
#[derive(Clone, Copy)]
struct CpuSet {
    id: u32,
    /// Higher is faster.
    class: u8,
    /// The logical processor's number in group 0.
    number: u8,
    /// The physical core it is a thread of.
    core: u8,
}

/// The system's processor sets of group 0.
fn cpu_sets() -> Vec<CpuSet> {
    use windows_sys::Win32::System::SystemInformation::{GetSystemCpuSetInformation, SYSTEM_CPU_SET_INFORMATION};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut bytes = 0u32;
    // SAFETY: a size query, then the call into a buffer of that size.
    unsafe { GetSystemCpuSetInformation(std::ptr::null_mut(), 0, &mut bytes, GetCurrentProcess(), 0) };
    let mut buffer = vec![0u64; (bytes as usize).div_ceil(8).max(1)];
    // SAFETY: as above; the buffer holds `bytes` bytes, aligned for the records.
    let ok = unsafe { GetSystemCpuSetInformation(buffer.as_mut_ptr().cast(), bytes, &mut bytes, GetCurrentProcess(), 0) };
    let mut sets = Vec::new();
    let mut at = 0usize;
    while ok != 0 && at + size_of::<SYSTEM_CPU_SET_INFORMATION>() <= bytes as usize {
        // SAFETY: a record inside the buffer; each says its own size.
        let info = unsafe { &*(buffer.as_ptr().cast::<u8>().add(at).cast::<SYSTEM_CPU_SET_INFORMATION>()) };
        if info.Size == 0 {
            break;
        }
        // SAFETY: the record's type is CpuSet (the only one there is).
        let set = unsafe { &info.Anonymous.CpuSet };
        if set.Group == 0 {
            sets.push(CpuSet {
                id: set.Id,
                class: set.EfficiencyClass,
                number: set.LogicalProcessorIndex,
                core: set.CoreIndex,
            });
        }
        at += info.Size as usize;
    }
    sets
}

/// The sets of the fastest class, if there are slower ones too.
fn fast_of(sets: &[CpuSet]) -> Vec<CpuSet> {
    let best = sets.iter().map(|c| c.class).max().unwrap_or(0);
    let fast: Vec<CpuSet> = sets.iter().filter(|c| c.class == best).copied().collect();
    if fast.len() == sets.len() { Vec::new() } else { fast }
}

/// One logical processor of each physical core of `fast`, in order: where
/// the threads a frame waits for one by one are each asked to run first.
fn one_a_core(fast: &[CpuSet]) -> Vec<u8> {
    let mut cores: Vec<(u8, u8)> = Vec::new();
    for set in fast {
        if !cores.iter().any(|&(core, _)| core == set.core) {
            cores.push((set.core, set.number));
        }
    }
    cores.into_iter().map(|(_, number)| number).collect()
}

/// `VICTORY_PCORE_PIN` (on unless `0`): our threads below ask for the fast
/// cores (`VICTORY_FAST_CORES` says which), are opted out of the system's
/// power throttling (EcoQoS: a thread it judges to be background work runs
/// on the slow cores at a lower clock), as the process is, and those a frame
/// waits for one by one are each given a physical core of their own to
/// start on. All are hints the scheduler may pass over. `0`: none of it, as
/// `VICTORY_FAST_CORES=0`.
fn pin() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_PCORE_PIN").is_none_or(|v| v != "0"))
}

/// `VICTORY_FAST_CORES`: 0: no thread asks; 1: the threads a frame waits for
/// one by one; 2 (the default): the threads they share their work with too;
/// 3: those that work beside the rest as well (lists translated, descriptors
/// made): more threads by then than the fast cores run at a time, while the
/// slow ones stood idle. (Power throttling is off for all of them whatever
/// this says, with [`pin`].)
fn stage() -> u32 {
    static STAGE: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *STAGE.get_or_init(|| std::env::var("VICTORY_FAST_CORES").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(2))
}

/// Asks the system to run the calling thread, which a frame waits for, on
/// the fast cores only, where the processor has two kinds. That fork's submit
/// thread was found on a slow one in 1,529 looks of 24,021. (A selection of
/// processors is a preference the scheduler keeps unless nothing of it is
/// free.) The title's threads are not asked for.
pub(crate) fn keep_on_fast_cores(what: &str) {
    ask(what, 1);
}

/// [`keep_on_fast_cores`] for one of the threads a submission's preparing or
/// a landing shares its work with.
pub(crate) fn keep_helper_on_fast_cores(what: &str) {
    ask(what, 2);
}

/// [`keep_on_fast_cores`] for one of many threads whose work is ahead of what
/// a frame waits for.
pub(crate) fn keep_many_on_fast_cores(what: &str) {
    ask(what, 3);
}

/// The priority our own threads that a frame waits for, and those they share
/// their work with, run at (`VICTORY_HELPER_PRIORITY=<n>`, a thread priority
/// from -2 to 2; not given: as made, normal, the submitting thread above
/// normal). A frame's timeline in the first gameplay area (run timeline,
/// 2026-11-26) had such threads woken and not running yet for 4-11 ms of its
/// chain: the listing threads up to 5.4 ms at a time, while the title's own
/// workers held every processor.
fn helper_priority() -> Option<i32> {
    static PRIORITY: std::sync::OnceLock<Option<i32>> = std::sync::OnceLock::new();
    *PRIORITY.get_or_init(|| {
        std::env::var("VICTORY_HELPER_PRIORITY").ok().and_then(|v| v.trim().parse::<i32>().ok()).map(|p| p.clamp(-2, 2))
    })
}

/// The process, then the calling thread, run at full speed whatever the
/// system thinks of their work: execution speed throttling off.
fn not_throttled(process: bool) -> bool {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThread, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE, ProcessPowerThrottling,
        SetProcessInformation, SetThreadInformation, THREAD_POWER_THROTTLING_CURRENT_VERSION,
        THREAD_POWER_THROTTLING_EXECUTION_SPEED, THREAD_POWER_THROTTLING_STATE, ThreadPowerThrottling,
    };
    if process {
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: 0,
        };
        // SAFETY: our own process and a state of the size given.
        return unsafe {
            SetProcessInformation(
                GetCurrentProcess(),
                ProcessPowerThrottling,
                (&raw const state).cast(),
                size_of::<PROCESS_POWER_THROTTLING_STATE>() as u32,
            )
        } != 0;
    }
    let state = THREAD_POWER_THROTTLING_STATE {
        Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    // SAFETY: our own thread and a state of the size given.
    let ok = unsafe {
        SetThreadInformation(
            GetCurrentThread(),
            ThreadPowerThrottling,
            (&raw const state).cast(),
            size_of::<THREAD_POWER_THROTTLING_STATE>() as u32,
        )
    };
    ok != 0
}

struct Fast {
    ids: Vec<u32>,
    /// [`one_a_core`] of them.
    cores: Vec<u8>,
    /// The threads given a core of their own so far.
    given: std::sync::atomic::AtomicUsize,
}

fn ask(what: &str, from: u32) {
    use windows_sys::Win32::System::Kernel::PROCESSOR_NUMBER;
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadIdealProcessorEx, SetThreadPriority, SetThreadSelectedCpuSets,
    };
    if let Some(priority) = helper_priority() {
        // SAFETY: this thread's own priority.
        let set = unsafe { SetThreadPriority(GetCurrentThread(), priority) } != 0;
        tracing::debug!(what, priority, set, "the thread's priority (VICTORY_HELPER_PRIORITY)");
    }
    if !pin() {
        return;
    }
    static FAST: std::sync::OnceLock<Fast> = std::sync::OnceLock::new();
    let fast = FAST.get_or_init(|| {
        let sets = cpu_sets();
        let fast = fast_of(&sets);
        let process = not_throttled(true);
        let cores = one_a_core(&fast);
        tracing::info!(
            fast = fast.len(),
            of = sets.len(),
            cores = cores.len(),
            process_unthrottled = process,
            "our frame threads: fast cores, power throttling off (VICTORY_PCORE_PIN=0: neither)"
        );
        Fast { ids: fast.iter().map(|c| c.id).collect(), cores, given: std::sync::atomic::AtomicUsize::new(0) }
    });
    let unthrottled = not_throttled(false);
    // All alike (or nothing known): no cores to ask for.
    if stage() < from || fast.ids.is_empty() {
        tracing::debug!(what, unthrottled, "the thread runs unthrottled");
        return;
    }
    // SAFETY: our own thread and a list of the system's own set ids.
    let ok = unsafe { SetThreadSelectedCpuSets(GetCurrentThread(), fast.ids.as_ptr(), fast.ids.len() as u32) };
    if ok == 0 {
        tracing::warn!(what, error = %std::io::Error::last_os_error(), "the thread could not be kept on the fast cores");
        return;
    }
    // The threads a frame waits for one by one: each starts on a core of
    // its own, not on the other half of one another runs on.
    let mut core = None;
    if from == 1 && !fast.cores.is_empty() {
        let i = fast.given.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % fast.cores.len();
        let number = PROCESSOR_NUMBER { Group: 0, Number: fast.cores[i], Reserved: 0 };
        // SAFETY: our own thread and a processor of group 0.
        if unsafe { SetThreadIdealProcessorEx(GetCurrentThread(), &number, std::ptr::null_mut()) } != 0 {
            core = Some(fast.cores[i]);
        }
    }
    tracing::info!(what, fast = fast.ids.len(), ideal = ?core, unthrottled, "the thread is kept on the fast cores");
}

/// Whether the threads the submitting thread waits for run at its priority
/// (`VICTORY_HELPER_PRIORITY`, on unless `0`; `VICTORY_AB` can flip it while
/// the title runs): above normal, ahead of the title's threads and of the
/// threads that translate lists. They are the threads that spread its work
/// (`shadow::wide`, the pools of `land`), the one that makes the heaps'
/// records and the one that passes over the heap's views beside the lists.
///
/// On a processor with six cores (i5-12400F, 12 threads) the title's threads
/// and eight translating lists kept every core busy, and the submitting
/// thread (above normal since `queue::behind`) stood waiting for helpers at
/// normal priority that were not running. Measured with `VICTORY_AB` in one
/// run (run10, Series S at 540p, medians of 5-second windows in the world,
/// off / on): 8.6 / 9.6 fps, refreshes 23.1 / 17.6 ms a frame, waiting for
/// the heaps' records 6.2 / 2.5 ms, the card idle behind the submitting
/// thread 24.7 / 13.2 ms. Lowering the translating threads below normal as
/// well made each list call about 5 % slower, with no clear gain of its own.
fn helpers_raised() -> bool {
    crate::toggled!("VICTORY_HELPER_PRIORITY")
}

/// A helper's priority ([`helpers_raised`]). [`Self::keep`] is called before
/// each piece of work; it asks the system only when the switch has changed.
pub(crate) struct Priority {
    applied: Option<bool>,
}

impl Priority {
    pub(crate) fn new() -> Self {
        let mut priority = Self { applied: None };
        priority.keep();
        priority
    }

    pub(crate) fn keep(&mut self) {
        use windows_sys::Win32::System::Threading::{
            GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_NORMAL,
        };
        let on = helpers_raised();
        if self.applied == Some(on) {
            return;
        }
        let priority = if on { THREAD_PRIORITY_ABOVE_NORMAL } else { THREAD_PRIORITY_NORMAL };
        // SAFETY: our own thread.
        unsafe { SetThreadPriority(GetCurrentThread(), priority) };
        self.applied = Some(on);
    }
}


/// [`cpu_sets`] as (id, efficiency class, logical processor, core index), for
/// the V-Cache placement below (from upstream).
fn tuple_sets() -> Vec<(u32, u8, u8, u8)> {
    cpu_sets().iter().map(|s| (s.id, s.class, s.number, s.core)).collect()
}

/// Group 0's last-level caches: the logical processors under each (a mask)
/// and its bytes.
fn last_level_caches() -> Vec<(usize, u32)> {
    use windows_sys::Win32::System::SystemInformation::{
        CACHE_RELATIONSHIP, GetLogicalProcessorInformationEx, RelationCache, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
    };
    let mut bytes = 0u32;
    // SAFETY: a size query, then the call into a buffer of that size.
    unsafe { GetLogicalProcessorInformationEx(RelationCache, std::ptr::null_mut(), &mut bytes) };
    let mut buffer = vec![0u64; (bytes as usize).div_ceil(8).max(1)];
    // SAFETY: as above; the buffer holds `bytes` bytes, aligned for the records.
    let ok = unsafe { GetLogicalProcessorInformationEx(RelationCache, buffer.as_mut_ptr().cast(), &mut bytes) };
    let (start, bytes) = (buffer.as_ptr().cast::<u8>(), bytes as usize);
    // A record is shorter than its type (a union of the kinds): its fields are read one by one.
    let body = std::mem::offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous);
    let mut caches: Vec<(u8, usize, u32)> = Vec::new();
    let mut at = 0usize;
    while ok != 0 && at + body <= bytes {
        // SAFETY: a record's relationship and size, inside the buffer.
        let (relationship, size) = unsafe { (start.add(at).cast::<i32>().read_unaligned(), start.add(at + 4).cast::<u32>().read_unaligned() as usize) };
        if size == 0 || at + size > bytes {
            break;
        }
        if relationship == RelationCache && size >= body + size_of::<CACHE_RELATIONSHIP>() {
            // SAFETY: a cache's record, whole inside the buffer; its first mask.
            let (cache, mask) = unsafe {
                let cache = start.add(at + body).cast::<CACHE_RELATIONSHIP>().read_unaligned();
                (cache, cache.Anonymous.GroupMask)
            };
            if mask.Group == 0 {
                caches.push((cache.Level, mask.Mask, cache.CacheSize));
            }
        }
        at += size;
    }
    let last = caches.iter().map(|c| c.0).max().unwrap_or(0);
    caches.into_iter().filter(|c| c.0 == last).map(|c| (c.1, c.2)).collect()
}

/// The sets (id, logical processor) under the largest last-level cache, if
/// others have a smaller one: the half with 3D V-Cache of a processor that has it on one only.
fn big_cache_of(sets: &[(u32, u8)], caches: &[(usize, u32)]) -> Vec<u32> {
    let most = caches.iter().map(|c| c.1).max().unwrap_or(0);
    let under = caches.iter().filter(|c| c.1 == most).fold(0usize, |all, c| all | c.0);
    let big: Vec<u32> = sets.iter().filter(|s| u32::from(s.1) < usize::BITS && under >> s.1 & 1 != 0).map(|s| s.0).collect();
    if big.len() == sets.len() { Vec::new() } else { big }
}

/// The ids of `sets` (id, class, logical processor, core index) under the largest of `caches` (mask, bytes) and the others,
/// where all cores are of one class and that part has 16 or more and no fewer than the rest (3D V-Cache).
fn split(sets: &[(u32, u8, u8, u8)], caches: &[(usize, u32)]) -> Option<(Vec<u32>, Vec<u32>)> {
    // Two kinds of cores (a hybrid processor): not this split.
    let best = sets.iter().map(|s| s.1).max().unwrap_or(0);
    if sets.iter().any(|s| s.1 != best) {
        return None;
    }
    let places: Vec<(u32, u8)> = sets.iter().map(|s| (s.0, s.2)).collect();
    let big = big_cache_of(&places, caches);
    let rest: Vec<u32> = places.iter().map(|p| p.0).filter(|id| !big.contains(id)).collect();
    (big.len() >= 16 && big.len() >= rest.len()).then_some((big, rest))
}

/// How the submitting thread is placed on a dual-CCD V-Cache processor
/// (`VICTORY_SUBMIT_CORE`: `1` (default) = own dedicated physical core on the V-Cache half,
/// `0` = share all V-Cache cores, `ccd1` = dedicated physical core on the frequency half).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SubmitCore {
    Off,
    VcacheCore,
    OtherCore,
}

fn submit_core_mode() -> SubmitCore {
    static MODE: std::sync::OnceLock<SubmitCore> = std::sync::OnceLock::new();
    *MODE.get_or_init(|| match std::env::var("VICTORY_SUBMIT_CORE").ok().as_deref().map(str::trim) {
        Some("0") => SubmitCore::Off,
        Some("ccd1") | Some("other") => SubmitCore::OtherCore,
        _ => SubmitCore::VcacheCore,
    })
}

/// Splits one dedicated physical core (its primary logical processor's CPU set id)
/// out of `group` (removing both SMT siblings of that physical core from the remainder).
fn carve_core(sets: &[(u32, u8, u8, u8)], group: &[u32]) -> Option<(u32, Vec<u32>)> {
    let &(primary_id, _, _, core_idx) = sets.iter().find(|s| group.contains(&s.0))?;
    let others: Vec<u32> = sets
        .iter()
        .filter(|s| group.contains(&s.0) && s.3 != core_idx)
        .map(|s| s.0)
        .collect();
    (!others.is_empty()).then_some((primary_id, others))
}

/// This PC's [`split`].
fn halves() -> Option<&'static (Vec<u32>, Vec<u32>)> {
    static HALVES: std::sync::OnceLock<Option<(Vec<u32>, Vec<u32>)>> = std::sync::OnceLock::new();
    HALVES.get_or_init(|| split(&tuple_sets(), &last_level_caches())).as_ref()
}

/// Whether [`place_process`] put the process on one half.
static PLACED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Reserved CPU set id for `victory-submit` when [`submit_core_mode`] carves a dedicated core.
static SUBMIT_SET: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Default CPU sets actually given to the process (for tests).
static PROCESS_SETS: std::sync::OnceLock<Vec<u32>> = std::sync::OnceLock::new();

/// The whole process, the title's threads too, on the part with the larger cache ([`halves`]),
/// unless `VICTORY_CACHE_CORES=0` or the process was started with an affinity mask.
pub(crate) fn place_process() {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessAffinityMask, SetProcessDefaultCpuSets};
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let Some((big, rest)) = halves() else {
            tracing::info!("no larger cache on a part of 16 logical processors or more: the process is not placed");
            return;
        };
        let sets = tuple_sets();
        let mode = submit_core_mode();
        let (proc_sets, carved) = match mode {
            SubmitCore::VcacheCore => match carve_core(&sets, big) {
                Some((id, others)) => (others, Some(id)),
                None => (big.clone(), None),
            },
            SubmitCore::OtherCore => (big.clone(), carve_core(&sets, rest).map(|(id, _)| id)),
            SubmitCore::Off => (big.clone(), None),
        };
        let lps = sets.iter().filter(|s| proc_sets.contains(&s.0)).fold(0usize, |m, s| m | 1 << s.2);
        let every = sets.iter().fold(0usize, |m, s| m | 1 << s.2);
        let on = format!("{lps:#x}");
        if std::env::var_os("VICTORY_CACHE_CORES").is_some_and(|v| v == "0") {
            tracing::info!(on, "VICTORY_CACHE_CORES=0: the process is not put on the logical processors under the larger cache");
            return;
        }
        let (mut ours, mut all) = (0usize, 0usize);
        // SAFETY: this process's own masks.
        if unsafe { GetProcessAffinityMask(GetCurrentProcess(), &mut ours, &mut all) } != 0 && ours & every != every {
            tracing::warn!(on, mask = %format!("{ours:#x}"), "the process was started with an affinity mask: it is not placed");
            return;
        }
        // SAFETY: our own process and a list of the system's own set ids.
        if unsafe { SetProcessDefaultCpuSets(GetCurrentProcess(), proc_sets.as_ptr(), proc_sets.len() as u32) } == 0 {
            tracing::warn!(error = %std::io::Error::last_os_error(), "the process could not be put on the larger cache's processors");
            return;
        }
        let _ = PROCESS_SETS.set(proc_sets);
        if let Some(id) = carved {
            SUBMIT_SET.store(id, std::sync::atomic::Ordering::Release);
        }
        PLACED.store(true, std::sync::atomic::Ordering::Release);
        tracing::info!(
            on,
            others = rest.len(),
            submit_core = ?mode,
            submit_set = carved.unwrap_or(0),
            "the process runs on the logical processors under the larger cache, pipeline makers, DirectStorage and the runtime's background compiles on the others (VICTORY_CACHE_CORES=0: not)"
        );
        let watch = std::thread::Builder::new().name("victory-cores".to_owned()).spawn(|| {
            keep_off_the_frames_cores("victory-cores");
            loop {
                keep_runtime_compiles_off_the_frames_cores();
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
        });
        if let Err(error) = watch {
            tracing::warn!(%error, "the runtime's background compiles stay on the frames' cores");
        }
    });
}

/// The runtime's "D3D Background Thread"s (shaders compiled again, for minutes after pipelines are
/// made or loaded) on the other half too: as threads of the process they take its default sets.
fn keep_runtime_compiles_off_the_frames_cores() {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE, LocalFree};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcessId, GetThreadDescription, OpenThread, SetThreadSelectedCpuSets, THREAD_QUERY_LIMITED_INFORMATION,
        THREAD_SET_LIMITED_INFORMATION,
    };
    static MOVED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let Some((_, rest)) = placed() else { return };
    let mut moved = 0;
    // SAFETY: a snapshot of our own, walked with a sized entry; handles opened here are closed, names freed as asked.
    unsafe {
        let own = GetCurrentProcessId();
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return;
        }
        let mut entry = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut more = Thread32First(snapshot, &mut entry) != 0;
        while more {
            let thread = if entry.th32OwnerProcessID == own {
                OpenThread(THREAD_QUERY_LIMITED_INFORMATION | THREAD_SET_LIMITED_INFORMATION, 0, entry.th32ThreadID)
            } else {
                std::ptr::null_mut()
            };
            if !thread.is_null() {
                let mut name = std::ptr::null_mut();
                if GetThreadDescription(thread, &mut name) >= 0 && !name.is_null() {
                    let len = (0..).take_while(|&i| *name.add(i) != 0).count();
                    let text = String::from_utf16_lossy(std::slice::from_raw_parts(name, len));
                    LocalFree(name.cast());
                    if text.starts_with("D3D") && text.to_lowercase().contains("background") {
                        moved += usize::from(SetThreadSelectedCpuSets(thread, rest.as_ptr(), rest.len() as u32) != 0);
                    }
                }
                CloseHandle(thread);
            }
            more = Thread32Next(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    if moved > MOVED.swap(moved, std::sync::atomic::Ordering::Relaxed) {
        tracing::info!(threads = moved, "the runtime's background compiles run on the half the frames' are not on");
    }
}

/// The half the process was put on and the other one; `None` where it was not put on one.
fn placed() -> Option<&'static (Vec<u32>, Vec<u32>)> {
    halves().filter(|_| PLACED.load(std::sync::atomic::Ordering::Relaxed))
}

/// Asks the system to run the calling thread, one below the frame's in priority (a pipeline maker, DirectStorage's), on
/// the half the process was not put on ([`place_process`]); nothing where it was not. Parking goes before it.
pub(crate) fn keep_off_the_frames_cores(what: &str) {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadSelectedCpuSets};
    let Some((_, rest)) = placed() else { return };
    // SAFETY: our own thread and a list of the system's own set ids.
    if unsafe { SetThreadSelectedCpuSets(GetCurrentThread(), rest.as_ptr(), rest.len() as u32) } == 0 {
        tracing::warn!(what, error = %std::io::Error::last_os_error(), "the thread could not be kept off the frames' cores");
    }
}

/// The logical processors [`keep_off_the_frames_cores`] puts a thread on: the other half where
/// the process was placed, else all of them.
pub(crate) fn off_the_frames_cores() -> usize {
    placed().map_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get()), |h| h.1.len())
}

/// Places the single submitting thread (`victory-submit`): on a dual-CCD V-Cache processor
/// with [`SubmitCore::VcacheCore`] / [`SubmitCore::OtherCore`], gives it its own dedicated
/// physical core (no SMT sibling contention) and `THREAD_PRIORITY_HIGHEST` (unless
/// `VICTORY_SUBMIT_PRIORITY` overrides it).
pub(crate) fn keep_submit_core(what: &str) {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, SetThreadSelectedCpuSets, THREAD_PRIORITY_ABOVE_NORMAL,
        THREAD_PRIORITY_HIGHEST,
    };
    keep_on_fast_cores(what);
    mmcss(what);
    let prio = match std::env::var("VICTORY_SUBMIT_PRIORITY").ok().and_then(|v| v.trim().parse::<i32>().ok()) {
        Some(p) => p.clamp(-2, 2),
        None => if PLACED.load(std::sync::atomic::Ordering::Acquire) { THREAD_PRIORITY_HIGHEST } else { THREAD_PRIORITY_ABOVE_NORMAL },
    };
    // SAFETY: our own thread.
    unsafe { SetThreadPriority(GetCurrentThread(), prio) };
    let id = SUBMIT_SET.load(std::sync::atomic::Ordering::Acquire);
    if id != 0 {
        let ids = [id];
        // SAFETY: our own thread and a valid system CPU set id.
        if unsafe { SetThreadSelectedCpuSets(GetCurrentThread(), ids.as_ptr(), 1) } != 0 {
            tracing::info!(what, set = id, priority = prio, "submitting thread placed on dedicated core (VICTORY_SUBMIT_CORE)");
        } else {
            tracing::warn!(what, error = %std::io::Error::last_os_error(), "could not pin submitting thread to dedicated core");
        }
    }
}

/// Whether the submitting and relay threads join the multimedia scheduler's
/// "Games" task (`VICTORY_MMCSS=1`; off by default). Ported from PalmVI
/// pull request #410 (869c42d2). The scheduler raises a task's threads
/// above ordinary work for a share of each period, so the thread a frame
/// waits on is not left behind the title's own busy threads on a part with
/// few fast cores.
fn mmcss_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("VICTORY_MMCSS").is_some_and(|v| v == "1"))
}

/// The calling thread's place in the "Games" task, given back when the
/// thread ends.
struct Games(windows_sys::Win32::Foundation::HANDLE);

impl Drop for Games {
    fn drop(&mut self) {
        // SAFETY: the handle `AvSetMmThreadCharacteristicsW` gave this thread.
        unsafe { windows_sys::Win32::System::Threading::AvRevertMmThreadCharacteristics(self.0) };
    }
}

/// With `VICTORY_MMCSS=1`: the calling thread joins the "Games" task (said
/// once a thread), and leaves it when it ends.
pub(crate) fn mmcss(what: &str) {
    thread_local! {
        static GAMES: std::cell::RefCell<Option<Games>> = const { std::cell::RefCell::new(None) };
    }
    if !mmcss_on() || GAMES.with_borrow(Option::is_some) {
        return;
    }
    let name: Vec<u16> = "Games\0".encode_utf16().collect();
    let mut index = 0u32;
    // SAFETY: a NUL-ended name and our own thread.
    let handle = unsafe { windows_sys::Win32::System::Threading::AvSetMmThreadCharacteristicsW(name.as_ptr(), &mut index) };
    if handle.is_null() {
        tracing::warn!(what, error = %std::io::Error::last_os_error(), "VICTORY_MMCSS: the thread could not join the \"Games\" task");
        return;
    }
    tracing::info!(what, index, "VICTORY_MMCSS: the thread runs in the multimedia scheduler's \"Games\" task");
    GAMES.with_borrow_mut(|g| *g = Some(Games(handle)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fast_cores_are_those_of_the_best_class_if_there_is_a_worse_one() {
        let set = |id, class, core| CpuSet { id, class, number: id as u8, core };
        let ids = |sets: Vec<CpuSet>| sets.iter().map(|c| c.id).collect::<Vec<_>>();
        let hybrid = [set(0, 1, 0), set(1, 1, 0), set(2, 1, 1), set(3, 1, 1), set(4, 0, 2)];
        assert_eq!(ids(fast_of(&hybrid)), [0, 1, 2, 3]);
        // One logical processor of each core, not both halves of one.
        assert_eq!(one_a_core(&fast_of(&hybrid)), [0, 2]);
        assert!(fast_of(&[set(0, 0, 0), set(1, 0, 1)]).is_empty());
        assert!(fast_of(&[]).is_empty());
        assert!(!cpu_sets().is_empty());
        std::thread::spawn(|| keep_on_fast_cores("test")).join().unwrap();
    }
}
