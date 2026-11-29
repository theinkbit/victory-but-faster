//! Microsoft's own texture libraries from the GDKX, loaded at run time as
//! a reference for ours: `xg_xs.dll` (texture layouts) and `BCPack.dll`
//! (BCPack streams). Nothing of them is in the repository; the
//! declarations below cover only the calls made here.
//!
//! They come from the folder `VICTORY_GDKX_BIN` names, else the GDKX's
//! `bin\Scarlett` at its usual install path if that exists. A library that
//! is not there turns its check off, with one info line.
//!
//! - `VICTORY_XG_CHECK=1`: every new texture shape the layer lays out
//!   (format, size, depth or array, mips, swizzle mode, flags; each once)
//!   is laid out by the library too, and the two layouts are compared
//!   field by field (`victory_formats::xglayout`), with the byte offsets of
//!   a few texels of each mip where ours can address them. For a
//!   description that leaves the mode to the library, its suggestion is
//!   compared with ours. Each mismatching shape is logged once (warn,
//!   `xg check:`), with a summary line every 64 shapes.
//! - `VICTORY_BCPACK_CHECK=1`: the first 64 BCPack requests of each BC number are also
//!   unpacked by `BCPackDecompress` and compared byte for byte with ours
//!   (`bcpack check:`).
//! - `VICTORY_BCPACK_GDKX=1`: BCPack requests of every BC number are unpacked by
//!   `BCPackDecompress` instead of ours (ours where the library is absent),
//!   one call at a time; the dstorage summary line gives the time spent.

use std::collections::HashSet;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use victory_formats::texture::Texture;
use victory_formats::xglayout::{self, LayoutOut};

/// A D3D12-style resource description, as the library takes it (and as
/// the console's D3D12 does): the layout field is `0x100 | swizzle mode`,
/// 1 row major, 0 "pick one".
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct XgResourceDesc {
    pub dimension: u32,
    pub alignment: u64,
    pub width: u64,
    pub height: u32,
    pub depth_or_array: u16,
    pub mips: u16,
    pub format: u32,
    pub samples: u32,
    pub quality: u32,
    pub layout: u32,
    pub flags: u32,
}
const _: () = assert!(size_of::<XgResourceDesc>() == 0x38);

const DEFAULT_BIN: &str = r"D:\Microsoft GDKX (10.0.26100.9661-GIT)\261000\GXDK\bin\Scarlett";

fn on(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| v == "1")
}

/// `VICTORY_XG_CHECK=1`.
pub fn xg_check() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on("VICTORY_XG_CHECK"))
}

/// `VICTORY_BCPACK_CHECK=1`.
pub fn bcpack_check_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on("VICTORY_BCPACK_CHECK"))
}

fn folder() -> Option<PathBuf> {
    match std::env::var_os("VICTORY_GDKX_BIN") {
        Some(dir) => Some(PathBuf::from(dir)),
        None => Some(PathBuf::from(DEFAULT_BIN)).filter(|dir| dir.is_dir()),
    }
}

/// Loads `name` from the GDKX folder: its own folder first for the DLLs it
/// needs, then the system's. The module stays loaded for the process.
#[cfg(windows)]
fn load(name: &str) -> Option<*mut c_void> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::LibraryLoader::{
        LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LoadLibraryExW,
    };
    let Some(dir) = folder() else {
        tracing::info!("gdkx: no folder for {name} (set VICTORY_GDKX_BIN); its check is off");
        return None;
    };
    let path = dir.join(name);
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a NUL-terminated full path.
    let module = unsafe {
        LoadLibraryExW(
            wide.as_ptr(),
            std::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
        )
    };
    if module.is_null() {
        tracing::info!(
            "gdkx: {} did not load ({}); its check is off",
            path.display(),
            std::io::Error::last_os_error()
        );
        return None;
    }
    tracing::info!("gdkx: loaded {}", path.display());
    Some(module)
}

#[cfg(not(windows))]
fn load(name: &str) -> Option<*mut c_void> {
    tracing::info!("gdkx: {name} is Windows only; its check is off");
    None
}

#[cfg(windows)]
fn export(module: *mut c_void, name: &std::ffi::CStr) -> Option<*const c_void> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    // SAFETY: a loaded module and a NUL-terminated name.
    let f = unsafe { GetProcAddress(module, name.as_ptr().cast()) }.map(|f| f as *const c_void);
    if f.is_none() {
        tracing::info!(
            "gdkx: no export {}; its check is off",
            name.to_string_lossy()
        );
    }
    f
}

#[cfg(not(windows))]
fn export(_: *mut c_void, _: &std::ffi::CStr) -> Option<*const c_void> {
    None
}

// The layout library's calls (x64, so `__cdecl` is the system convention).

/// `(description, out computer)`.
type CreateComputer = unsafe extern "system" fn(*const XgResourceDesc, *mut *mut Computer) -> i32;
/// `(description, flags, out layout field)`.
type SuggestMode = unsafe extern "system" fn(*const XgResourceDesc, u32, *mut u32) -> i32;
type SetHardware = unsafe extern "system" fn(u32);
type Initialize = unsafe extern "system" fn() -> i32;

/// A texture computer: an object whose first field is its method table.
#[repr(C)]
struct Computer {
    methods: *const *const c_void,
}

/// Method slots used here.
const RELEASE: usize = 1;
const GET_LAYOUT: usize = 2;
const TEXEL_OFFSET: usize = 6;
type Release = unsafe extern "system" fn(*mut Computer) -> u32;
type GetLayout = unsafe extern "system" fn(*mut Computer, *mut LayoutOut) -> i32;
/// `(plane, mip, x, y, z or slice, sample, out bit position)`.
type TexelOffset =
    unsafe extern "system" fn(*mut Computer, u32, u32, u64, u32, u32, u32, *mut u32) -> u64;

/// Method `slot` of a live computer.
///
/// # Safety
/// `c` is a live computer and `T` the slot's type.
unsafe fn method<T: Copy>(c: *mut Computer, slot: usize) -> T {
    // SAFETY: as the caller promises; slots are function pointers.
    unsafe { std::mem::transmute_copy(&*(*c).methods.add(slot)) }
}

struct Xg {
    create: CreateComputer,
    suggest: SuggestMode,
}

// SAFETY: function addresses only; calls are made under `XG_LOCK`.
unsafe impl Send for Xg {}
unsafe impl Sync for Xg {}

/// The library's calls are made one at a time.
static XG_LOCK: Mutex<()> = Mutex::new(());

fn xg() -> Option<&'static Xg> {
    static XG: OnceLock<Option<Xg>> = OnceLock::new();
    XG.get_or_init(|| {
        let module = load("xg_xs.dll")?;
        // SAFETY: each export has the type its name says (`xg_xs.h`).
        unsafe {
            let initialize: Initialize =
                std::mem::transmute(export(module, c"XGInitializeLibrary")?);
            let set: SetHardware = std::mem::transmute(export(module, c"XGSetHardwareVersion")?);
            let xg = Xg {
                create: std::mem::transmute::<*const c_void, CreateComputer>(export(
                    module,
                    c"XGCreateTextureComputer",
                )?),
                suggest: std::mem::transmute::<*const c_void, SuggestMode>(export(
                    module,
                    c"XGSuggestSwizzleMode",
                )?),
            };
            initialize();
            // 4 Series S (Lockhart), 5 Series X (Anaconda).
            let hardware = match crate::console::current() {
                crate::console::Console::SeriesS => 4,
                crate::console::Console::SeriesX => 5,
            };
            set(hardware);
            Some(xg)
        }
    })
    .as_ref()
}

#[derive(Default)]
struct Tally {
    seen: HashSet<(XgResourceDesc, u32)>,
    checked: u32,
    mismatched: u32,
    texels: u64,
    texels_differ: u64,
    xg_rejects: u32,
}

static TALLY: Mutex<Option<Tally>> = Mutex::new(None);

fn shape(d: &XgResourceDesc) -> String {
    format!(
        "dim {} format {} {}x{}x{} mips {} samples {} layout {:#x} flags {:#x}",
        d.dimension,
        d.format,
        d.width,
        d.height,
        d.depth_or_array,
        d.mips,
        d.samples,
        d.layout,
        d.flags
    )
}

/// Compares the layer's layout of `desc` (`ours`, in mode `swizzle`; `None`
/// if the layer makes none) with the library's, once per shape. Call when
/// [`xg_check`] is on.
pub fn check_layout(desc: &XgResourceDesc, swizzle: u32, ours: Option<&Texture>) {
    let Some(xg) = xg() else { return };
    let mut tally = TALLY.lock().unwrap_or_else(|e| e.into_inner());
    let tally = tally.get_or_insert_with(Tally::default);
    // Alignment is a request to the allocator, not part of the shape.
    let key = XgResourceDesc {
        alignment: 0,
        ..*desc
    };
    if !tally.seen.insert((key, swizzle)) {
        return;
    }
    let _lock = XG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut problems = vec![];
    if desc.layout == 0 {
        let mut theirs = 0;
        // SAFETY: a description and room for the layout field.
        let hr = unsafe { (xg.suggest)(&key, 0, &mut theirs) };
        if hr >= 0 && theirs != 0x100 | swizzle {
            problems.push(format!(
                "suggested mode: ours {:#x}, xg {theirs:#x}",
                0x100 | swizzle
            ));
        }
    }
    // The same mode for both, so the layouts are comparable.
    let asked = XgResourceDesc {
        layout: 0x100 | swizzle,
        ..key
    };
    let mut computer = std::ptr::null_mut();
    // SAFETY: a description and room for the computer.
    let hr = unsafe { (xg.create)(&asked, &mut computer) };
    match (ours, hr >= 0 && !computer.is_null()) {
        (None, false) => {}
        (Some(_), false) => {
            // Combinations the console does not allow (a depth format in a
            // colour mode, ...); the layer lays them out anyway.
            tally.xg_rejects += 1;
            tracing::debug!(
                hr = format_args!("{hr:#x}"),
                "xg check: xg makes no layout for {}",
                shape(&asked)
            );
        }
        (None, true) => problems.push("the layer makes no layout, xg does".into()),
        (Some(t), true) => {
            let mut theirs = LayoutOut::zeroed();
            // SAFETY: a live computer and room for its layout.
            let hr = unsafe { method::<GetLayout>(computer, GET_LAYOUT)(computer, &mut *theirs) };
            if hr < 0 {
                problems.push(format!("xg's layout failed ({hr:#x})"));
            } else {
                let mine = xglayout::describe(t, desc.flags & 2 != 0);
                problems.extend(xglayout::differences(&mine, &theirs));
                if !problems.is_empty() {
                    problems.push(format!(
                        "sizes: ours {:#x} ({} planes), xg {:#x} ({} planes, {} metadata)",
                        mine.size,
                        mine.planes,
                        theirs.size,
                        theirs.planes,
                        xglayout::metadata_planes(&theirs)
                    ));
                }
            }
            // A few texels of each mip of the first plane, where ours can
            // address them (not the XOR modes).
            let plane = &t.planes[0];
            if plane.layout.addressable() {
                // SAFETY: a live computer.
                let offset: TexelOffset = unsafe { method(computer, TEXEL_OFFSET) };
                for (mip, m) in plane.layout.mips.iter().enumerate() {
                    let mip = mip as u32;
                    let depth = if desc.dimension == 4 {
                        m.depth
                    } else {
                        plane.layout.slices
                    };
                    let at = [
                        (0, 0, 0),
                        (m.width - 1, m.height - 1, depth - 1),
                        (m.width / 2, m.height / 3, depth / 2),
                    ];
                    for (x, y, z) in at {
                        let Ok(a) = plane.layout.offset(mip, x, y, z) else {
                            continue;
                        };
                        let a = plane.offset + a;
                        // SAFETY: a live computer; the bit position may be null.
                        let b = unsafe {
                            offset(computer, 0, mip, x.into(), y, z, 0, std::ptr::null_mut())
                        };
                        tally.texels += 1;
                        if a != b {
                            tally.texels_differ += 1;
                            problems.push(format!(
                                "texel mip {mip} ({x}, {y}, {z}): ours {a:#x}, xg {b:#x}"
                            ));
                        }
                    }
                }
            }
        }
    }
    if !computer.is_null() {
        // SAFETY: the computer the library made, released once.
        unsafe { method::<Release>(computer, RELEASE)(computer) };
    }
    tally.checked += 1;
    if !problems.is_empty() {
        tally.mismatched += 1;
        const MOST: usize = 24;
        let more = problems.len().saturating_sub(MOST);
        problems.truncate(MOST);
        tracing::warn!(
            "xg check: {} differs: {}{} ({} of {} shapes differ so far)",
            shape(&asked),
            problems.join("; "),
            if more > 0 {
                format!("; {more} more")
            } else {
                String::new()
            },
            tally.mismatched,
            tally.checked
        );
    }
    if tally.checked.is_multiple_of(64) {
        tracing::info!(
            "xg check: {} shapes checked, {} mismatched, {} the console does not allow; {} texels checked, {} differ",
            tally.checked,
            tally.mismatched,
            tally.xg_rejects,
            tally.texels,
            tally.texels_differ
        );
    }
}

/// `(BC number, out, out size, packed, packed size)` (`BCPack.h`).
type Decompress = unsafe extern "system" fn(usize, *mut c_void, usize, *const c_void, usize) -> i32;

/// `VICTORY_BCPACK_GDKX=1`: BCPack requests are unpacked by `BCPackDecompress`
/// instead of ours when the library loads (ours if it does not).
pub fn bcpack_gdkx_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| on("VICTORY_BCPACK_GDKX"))
}

/// Nanoseconds spent in [`bcpack_decompress`], waits for the lock included.
static BCPACK_NANOS: AtomicU64 = AtomicU64::new(0);

/// Takes the time [`bcpack_decompress`] has spent since the last call.
pub fn take_bcpack_time() -> std::time::Duration {
    std::time::Duration::from_nanos(BCPACK_NANOS.swap(0, Ordering::Relaxed))
}

/// The header says nothing of threads, so calls are made one at a time.
static BCPACK_LOCK: Mutex<()> = Mutex::new(());

fn decompress_fn() -> Option<Decompress> {
    static DECOMPRESS: OnceLock<Option<Decompress>> = OnceLock::new();
    *DECOMPRESS.get_or_init(|| {
        let module = load("BCPack.dll")?;
        // SAFETY: the export has the header's signature.
        export(module, c"BCPackDecompress")
            .map(|f| unsafe { std::mem::transmute::<*const c_void, Decompress>(f) })
    })
}

/// Unpacks `packed` (BC number `bc`) into `out` with the library: `None`
/// if it did not load, else its HRESULT.
pub fn bcpack_decompress(bc: u8, packed: &[u8], out: &mut [u8]) -> Option<i32> {
    let decompress = decompress_fn()?;
    let started = std::time::Instant::now();
    let _lock = BCPACK_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: room for `out.len()` bytes, and the packed bytes.
    let hr = unsafe {
        decompress(
            usize::from(bc),
            out.as_mut_ptr().cast(),
            out.len(),
            packed.as_ptr().cast(),
            packed.len(),
        )
    };
    BCPACK_NANOS.fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
    Some(hr)
}

/// BCPack requests compared per BC number.
const BCPACK_REQUESTS: u32 = 64;

/// Unpacks `packed` (BC number `bc`) with the library and compares the
/// bytes with ours (`None`: ours failed; `out_size` bytes were asked), for
/// the first 64 requests of each BC number. Call when [`bcpack_check_on`]
/// is on.
pub fn check_bcpack(bc: u8, packed: &[u8], out_size: usize, ours: Option<&[u8]>) {
    static TAKEN: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];
    static MATCHED: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];
    if decompress_fn().is_none() {
        return;
    }
    let slot = usize::from(bc & 7);
    let n = TAKEN[slot].fetch_add(1, Ordering::Relaxed);
    if n >= BCPACK_REQUESTS {
        return;
    }
    let mut theirs = vec![0u8; out_size];
    let Some(hr) = bcpack_decompress(bc, packed, &mut theirs) else {
        return;
    };
    let which = format!(
        "request {n}: BC{bc}, {} packed bytes into {out_size}",
        packed.len()
    );
    match (ours, hr >= 0) {
        (Some(ours), true) => match ours.iter().zip(&theirs).position(|(a, b)| a != b) {
            None => {
                MATCHED[slot].fetch_add(1, Ordering::Relaxed);
                tracing::info!("bcpack check: {which}: match");
            }
            Some(at) => {
                let end = (at + 16).min(out_size);
                tracing::warn!(
                    "bcpack check: {which}: first difference at {at:#x} (block {}): ours {:02x?}, BCPackDecompress {:02x?}",
                    at / if matches!(bc, 1 | 4) { 8 } else { 16 },
                    &ours[at..end],
                    &theirs[at..end]
                );
            }
        },
        (Some(_), false) => tracing::warn!(
            "bcpack check: {which}: ours unpacked it, BCPackDecompress failed ({hr:#x})"
        ),
        (None, true) => {
            tracing::warn!("bcpack check: {which}: ours failed, BCPackDecompress unpacked it")
        }
        (None, false) => tracing::info!("bcpack check: {which}: both fail ({hr:#x})"),
    }
    if n + 1 == BCPACK_REQUESTS {
        tracing::info!(
            "bcpack check: BC{bc}: {BCPACK_REQUESTS} requests compared, {} matched",
            MATCHED[slot].load(Ordering::Relaxed)
        );
    }
}
