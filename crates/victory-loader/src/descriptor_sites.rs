//! Renderer port #2 (`VICTORY_PORT_DESCRIPTORS=1`, read in `victory-gpu`'s
//! `port_descriptors`): the title's own code that copies descriptor records
//! into its shader-visible heap tells the layer which slots it wrote.
//!
//! Ported from Project Neptune VI v1.0.2 (`descriptor_sites.rs`, GPL-3.0-or-later),
//! with one change: no bytes of the title are kept here. Neptune compares each
//! site with a copy of the title's bytes; here the sites are found at load by
//! the shape of their instructions ([`window`]), written from the instruction
//! set, and patched only if exactly [`EXPECTED`] are found.
//!
//! What the title does (game_scarlett_master.exe 1.0.2.1, from Neptune's
//! notes): each draw's and each dispatch's descriptor tables are allocated
//! from its frame allocator (image +0x4d9f400; its memory is the placed
//! shader-visible view heap) and filled by two functions, +0x4d9efd0
//! (graphics) and +0x4eec8e0 (compute), three loops each, one 32-byte record
//! at a time: `and r32, 7FE0h` (the slot's byte offset in the table),
//! `vmovups ymm, [record]`, `vmovups [table + r], ymm`, then a `movzx` and a
//! `cmp` of the loop. Neptune's search of `.text` for that shape found these
//! six stores and no other.
//!
//! Each store becomes a jump to code of ours that does the store, then, if
//! the address lies in the heap `victory-gpu` names in its marks, sets the
//! slot's byte in a map of slots and its 4 KiB chunk's byte in a map of
//! chunks, and jumps back. The flags are clobbered: the shape requires the
//! next instructions to be a `movzx` (which leaves them) and a `cmp` (which
//! sets every flag the stub changes) before anything can read them. Every
//! register is put back.

/// The cells the stubs read, `#[repr(C)]` in `victory-gpu`: the heap's first
/// byte, its length in bytes (0: none, nothing is marked), the map of slots
/// (a byte each), the map of chunks (a byte for 128 slots).
pub const MARKS_LEN: usize = 32;

/// The record stores of this shape in game_scarlett_master.exe 1.0.2.1
/// (+0x4d9f059, +0x4d9f117, +0x4d9f1a8, +0x4eec968, +0x4eeca12, +0x4eeca8d):
/// with any other count nothing is patched.
pub const EXPECTED: usize = 6;

/// The mask of the slot's byte offset: 256 slots of 32 bytes.
const MASK: u32 = 0x7fe0;

/// A record store found by [`window`]: offsets from the window's first byte
/// (the `and`, or the byte before it that may be its REX prefix).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    /// The store's offset and length.
    pub store: usize,
    pub len: usize,
    /// The window's length, to the end of the `cmp`.
    pub end: usize,
    /// The store's address as a `lea rax, [base+index]`.
    lea: [u8; 4],
}

/// A VEX-encoded `vmovups` with a 256-bit register (map 0F, no prefix, no
/// second source): its prefix's length, the register, the prefix's R, X and
/// B bits (set: the high eight).
fn vmovups(code: &[u8], op: u8) -> Option<(usize, u8, bool, bool, bool)> {
    let (at, r, x, b, rest) = match *code.first()? {
        0xc5 => {
            let p = *code.get(1)?;
            (2, p & 0x80 == 0, false, false, p)
        }
        0xc4 => {
            let (p, q) = (*code.get(1)?, *code.get(2)?);
            if p & 0x1f != 1 {
                return None;
            }
            (3, p & 0x80 == 0, p & 0x40 == 0, p & 0x20 == 0, q)
        }
        _ => return None,
    };
    // vvvv 1111 (none), L 1 (256 bits), pp 00 (vmovups).
    if rest & 0x7f != 0x7c || *code.get(at)? != op {
        return None;
    }
    let modrm = *code.get(at + 1)?;
    Some((at, modrm >> 3 & 7 | u8::from(r) << 3, r, x, b))
}

/// The length of a ModRM byte's memory or register operand behind the ModRM
/// byte itself (SIB and displacement).
fn operand_len(code: &[u8], modrm: u8) -> Option<usize> {
    let (mode, rm) = (modrm >> 6, modrm & 7);
    if mode == 3 {
        return Some(0);
    }
    let mut len = 0;
    if rm == 4 {
        let sib = *code.first()?;
        len = 1 + usize::from(mode == 0 && sib & 7 == 5) * 4;
    } else if mode == 0 && rm == 5 {
        len = 4;
    }
    Some(len + [0, 1, 4][mode as usize])
}

/// An optional REX prefix at `code`: its value (0 for none) and length.
fn rex(code: &[u8]) -> (u8, usize) {
    match code.first() {
        Some(&p) if p & 0xf0 == 0x40 => (p, 1),
        _ => (0, 0),
    }
}

/// The record store's window at `code`, which starts with `and r32, 7FE0h`
/// (`81 /4`, a register, with or without a REX prefix): `None` unless it is
/// followed at once by
///
/// - `vmovups ymmN, [reg]` (no SIB, no displacement, not RIP-relative),
/// - `vmovups [base + index], ymmN` (the same register; a SIB byte with a
///   scale of 1, no displacement, neither register the stack pointer, the
///   `and`'s register one of the two), at least 5 bytes (room for a jump),
/// - `movzx r32, byte [m]` (which leaves the flags),
/// - `cmp r/m32, r32` of two registers (which sets them all).
///
/// A byte before the `and` that is a REX prefix is taken as its own; if it
/// was the end of another instruction instead, the register comes out
/// otherwise, the window is refused and the count is short: nothing is
/// patched.
pub fn window(code: &[u8]) -> Option<Found> {
    let (prefix, mut at) = rex(code);
    // A REX prefix that names no other operand (the `and` of a 64-bit
    // register, W, is the same here: the mask clears the top).
    if prefix & 0x06 != 0 {
        return None;
    }
    let modrm = *code.get(at + 1)?;
    if *code.get(at)? != 0x81 || modrm & 0xf8 != 0xe0 || code.get(at + 2..at + 6)? != MASK.to_le_bytes() {
        return None;
    }
    let masked = modrm & 7 | (prefix & 1) << 3;
    at += 6;
    // The record's load.
    let (vex, ymm, ..) = vmovups(code.get(at..)?, 0x10)?;
    let modrm = *code.get(at + vex + 1)?;
    if modrm >> 6 != 0 || matches!(modrm & 7, 4 | 5) {
        return None;
    }
    at += vex + 2;
    // The store.
    let store = at;
    let (vex, stored, _, x, b) = vmovups(code.get(at..)?, 0x11)?;
    let (modrm, sib) = (*code.get(at + vex + 1)?, *code.get(at + vex + 2)?);
    if stored != ymm || modrm & 0xc7 != 0x04 || sib >> 6 != 0 {
        return None;
    }
    let (base, index) = (sib & 7 | u8::from(b) << 3, sib >> 3 & 7 | u8::from(x) << 3);
    // No base (mode 0, base 101: a displacement), the stack pointer as base or as index (none).
    if sib & 7 == 5 || base == 4 || index == 4 || (masked != base && masked != index) {
        return None;
    }
    let len = vex + 3;
    at += len;
    // movzx r32, byte [m]
    let (prefix, p) = rex(code.get(at..)?);
    if prefix & 8 != 0 || code.get(at + p..at + p + 2)? != [0x0f, 0xb6] {
        return None;
    }
    let modrm = *code.get(at + p + 2)?;
    at += p + 3 + operand_len(code.get(at + p + 3..)?, modrm)?;
    // cmp r/m32, r32 of registers
    let (prefix, p) = rex(code.get(at..)?);
    if prefix & 8 != 0 || *code.get(at + p)? != 0x39 || *code.get(at + p + 1)? >> 6 != 3 {
        return None;
    }
    at += p + 2;
    let lea = [0x48 | u8::from(x) << 1 | u8::from(b), 0x8d, 0x04, sib];
    (len >= 5).then_some(Found { store, len, end: at, lea })
}

/// The windows in `code`, where [`window`] takes them, apart from one
/// another: their offsets in `code`.
pub fn find(code: &[u8]) -> Vec<(usize, Found)> {
    let mut out = Vec::new();
    let mut from = 0;
    let mut at = 0;
    while at + 6 <= code.len() {
        // The `and`'s opcode and the mask; the window from its REX prefix if
        // the byte before is one.
        if code[at] != 0x81 || code[at + 2..at + 6] != MASK.to_le_bytes() {
            at += 1;
            continue;
        }
        let start = if at > 0 && code[at - 1] & 0xf0 == 0x40 { at - 1 } else { at };
        if start >= from
            && let Some(found) = window(&code[start..])
        {
            out.push((start, found));
            from = start + found.end;
        }
        at += 1;
    }
    out
}

/// The code at `to` for the store `found` of the window at `window`: the
/// store, the marks read from `marks`, back to the instruction after it.
fn stub(code: &[u8], found: &Found, window: usize, to: usize, marks: usize) -> Option<Vec<u8>> {
    let at = window + found.store;
    let mut out = code.get(found.store..found.store + found.len)?.to_vec();
    out.push(0x50); // push rax
    out.extend(found.lea); // lea rax, [base+index] (neither the stack pointer)
    out.extend([0x52, 0x51]); // push rdx ; push rcx
    out.extend([0x48, 0xba]); // mov rdx, marks
    out.extend((marks as u64).to_le_bytes());
    out.extend([0x48, 0x2b, 0x02]); // sub rax, [rdx]: from the heap's start
    out.extend([0x48, 0x3b, 0x42, 0x08]); // cmp rax, [rdx+8]: its length
    let skip = out.len();
    out.extend([0x73, 0]); // jae past the marks (outside it, or none)
    out.extend([0x48, 0xc1, 0xe8, 0x05]); // shr rax, 5: the slot
    out.extend([0x48, 0x8b, 0x4a, 0x10]); // mov rcx, [rdx+16]
    out.extend([0xc6, 0x04, 0x01, 0x01]); // mov byte [rcx+rax], 1
    out.extend([0x48, 0xc1, 0xe8, 0x07]); // shr rax, 7: its chunk
    out.extend([0x48, 0x8b, 0x4a, 0x18]); // mov rcx, [rdx+24]
    out.extend([0xc6, 0x04, 0x01, 0x01]); // mov byte [rcx+rax], 1
    out[skip + 1] = u8::try_from(out.len() - (skip + 2)).ok()?;
    out.extend([0x59, 0x5a, 0x58]); // pop rcx ; pop rdx ; pop rax
    let back = crate::console_insn::jump(to + out.len(), at + found.len)?;
    out.extend(back);
    Some(out)
}

/// The function of the unwind tables of the image at `base` that `at` lies
/// in (code, not data that looks like it): its first byte and its end.
type Functions = fn(usize, usize) -> Option<(usize, usize)>;

fn function_of(base: usize, at: usize) -> Option<(usize, usize)> {
    use windows_sys::Win32::System::Diagnostics::Debug::RtlLookupFunctionEntry;
    let mut image = 0u64;
    // SAFETY: looks up the tables Windows registered for the mapped image.
    let entry = unsafe { RtlLookupFunctionEntry(at as u64, &mut image, std::ptr::null_mut()) };
    if entry.is_null() || image != base as u64 {
        return None;
    }
    // SAFETY: an entry of the image's tables, as returned.
    let (begin, end) = unsafe { ((*entry).BeginAddress as usize, (*entry).EndAddress as usize) };
    Some((base + begin, base + end))
}

/// Whether `from..to` lies in one function ([`Functions`]).
fn in_one(functions: Functions, base: usize, from: usize, to: usize) -> bool {
    functions(base, from).is_some_and(|(begin, end)| begin <= from && to <= end)
}

/// Finds the record stores in the executable sections `code` (image offsets
/// and lengths) of the image of `size` bytes at `base`, and if there are
/// exactly `expected`, hooks them all; the stubs read the cells at `marks`
/// ([`MARKS_LEN`] bytes). The stores patched (all or none, their addresses),
/// said in the log.
///
/// # Safety
/// The image stays mapped and no thread runs its code yet; `marks` stays
/// valid for as long as the image runs.
pub unsafe fn apply(base: usize, size: usize, code: &[(usize, usize)], marks: usize, expected: usize) -> Vec<usize> {
    // SAFETY: by the caller.
    unsafe { apply_in(base, size, code, marks, expected, function_of) }
}

/// [`apply`], `functions` saying which function a place lies in.
///
/// # Safety
/// As [`apply`].
unsafe fn apply_in(
    base: usize,
    size: usize,
    code: &[(usize, usize)],
    marks: usize,
    expected: usize,
    functions: Functions,
) -> Vec<usize> {
    let began = std::time::Instant::now();
    let mut sites: Vec<(usize, Found)> = Vec::new();
    let mut scanned = 0;
    for &(offset, len) in code {
        let Some(end) = offset.checked_add(len).filter(|&end| end <= size) else {
            continue;
        };
        // SAFETY: an executable section of the mapped image.
        let bytes = unsafe { std::slice::from_raw_parts((base + offset) as *const u8, end - offset) };
        sites.extend(find(bytes).into_iter().map(|(at, found)| (offset + at, found)));
        scanned += len;
    }
    let outside: Vec<String> = sites
        .iter()
        .filter(|(at, found)| !in_one(functions, base, base + at, base + at + found.end))
        .map(|(at, found)| format!("{:#x}", at + found.store))
        .collect();
    let all: Vec<String> = sites.iter().map(|(at, found)| format!("{:#x}", at + found.store)).collect();
    let ms = began.elapsed().as_secs_f64() * 1e3;
    if sites.len() != expected || !outside.is_empty() {
        tracing::warn!(
            found = sites.len(),
            expected,
            sites = all.join(" "),
            not_in_a_function = outside.join(" "),
            scanned_mb = scanned >> 20,
            ms,
            "renderer port 2: not patched, the title's descriptor record stores are not the ones expected (another build?); \
             the heap's pages are looked at as before (VICTORY_PORT_DESCRIPTORS)"
        );
        return Vec::new();
    }
    let mut room: Option<(usize, usize)> = None;
    let mut planned: Vec<(usize, Vec<u8>, [u8; 5], usize)> = Vec::new();
    for &(offset, found) in &sites {
        let window = base + offset;
        let at = window + found.store;
        if room.is_none() {
            room = crate::console_insn::near(at).map(|place| (place, 0));
        }
        let Some((place, used)) = room.as_mut() else {
            tracing::warn!("renderer port 2: not patched, no room for code near the title's (VICTORY_PORT_DESCRIPTORS)");
            return Vec::new();
        };
        let to = *place + *used;
        // SAFETY: inside the section the window was found in.
        let bytes = unsafe { std::slice::from_raw_parts(window as *const u8, found.end) };
        let (Some(body), Some(jump)) = (stub(bytes, &found, window, to, marks), crate::console_insn::jump(at, to)) else {
            tracing::warn!(site = format_args!("{:#x}", offset + found.store), "renderer port 2: not patched, out of reach (VICTORY_PORT_DESCRIPTORS)");
            return Vec::new();
        };
        if *used + body.len() > crate::console_insn::STUBS_LEN {
            tracing::warn!("renderer port 2: not patched, no room for code near the title's (VICTORY_PORT_DESCRIPTORS)");
            return Vec::new();
        }
        // SAFETY: our own code memory, which nothing runs yet.
        unsafe { std::ptr::copy_nonoverlapping(body.as_ptr(), to as *mut u8, body.len()) };
        *used += body.len().next_multiple_of(16);
        planned.push((at, body, jump, found.len));
    }
    // Every stub is in place: now the stores, each a jump and `nop`s.
    let mut done = Vec::new();
    for (at, _, jump, len) in &planned {
        // SAFETY: the title's store, which nothing runs yet.
        if unsafe { write_code(*at, jump, *len) } {
            done.push(*at);
        } else {
            tracing::error!(site = format_args!("{:#x}", at - base), "renderer port 2: Windows would not make a store writable, it is left as it was");
        }
    }
    tracing::info!(
        patched = done.len(),
        sites = all.join(" "),
        ms,
        "renderer port 2: the title's descriptor record stores patched to tell the layer their slots (VICTORY_PORT_DESCRIPTORS)"
    );
    done
}

/// Copies `bytes` over `len` bytes of the title's code at `at` (the rest
/// `nop`s): whether Windows let it.
///
/// # Safety
/// `at..at + len` is the title's code, which nothing runs yet.
unsafe fn write_code(at: usize, bytes: &[u8], len: usize) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut old = 0;
    // SAFETY: by the caller; the page is made writable and put back.
    unsafe {
        if VirtualProtect(at as *const _, len, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return false;
        }
        std::ptr::write_bytes(at as *mut u8, 0x90, len);
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len());
        VirtualProtect(at as *const _, len, old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as *const _, len);
    }
    true
}

/// Code of ours near `at`, from `room` (the place found before, and what is
/// used of it): `body(to)` is the code for its address `to`; where it went.
fn place(at: usize, room: &mut Option<(usize, usize)>, body: impl FnOnce(usize) -> Option<Vec<u8>>) -> Option<usize> {
    if room.is_none() {
        *room = crate::console_insn::near(at).map(|place| (place, 0));
    }
    let (place, used) = room.as_mut()?;
    let to = *place + *used;
    let body = body(to)?;
    if *used + body.len() > crate::console_insn::STUBS_LEN {
        return None;
    }
    // SAFETY: our own code memory, which nothing runs yet.
    unsafe { std::ptr::copy_nonoverlapping(body.as_ptr(), to as *mut u8, body.len()) };
    *used += body.len().next_multiple_of(16);
    Some(to)
}

/// `VICTORY_PORT_COPIES=1` (with the stores patched): the frame allocator's
/// table copies, which the six stores do not cover, mark their slots too.
///
/// What the title does (game_scarlett_master.exe 1.0.2.1, from Neptune's
/// notes, image offsets): two copiers of the frame allocator write tables
/// into the heap with no record store. +0x4d9f200 copies a table of exactly
/// 128 bytes with four stores, `vmovups [rbx+60h], ymm3` down to
/// `vmovups [rbx], ymm0` (+0x4d9f25f), and one of another size with the
/// title's own `memcpy` (+0x5f40560): `memcpy(rbx, r12, r14)` (+0x4d9f386).
/// The allocator (+0x4d9f400), which both table fillers call, copies with
/// `memcpy(rax, r15, rbx)` (+0x4d9f54c). Neptune's fallback found 150-300
/// view records a frame no store had told of; these cut that by a third.
///
/// Found here by shape and by relation, not by bytes:
///
/// 1. the 128-byte copy ([`table`]), exactly one in all executable code, in
///    one function, and no branch of that function into the bytes replaced;
/// 2. the title's `memcpy`: the target of the one `call rel32` in that
///    function whose `rcx` is moved from the table's base register just
///    before it ([`call_args`]);
/// 3. the allocator: the functions called by at least two of the copy's and
///    the two fillers' functions (those of the six stores); the place: the
///    one call of `memcpy` within [`NEAR_ALLOCATOR`] bytes of the start of
///    such a function whose `rcx` is moved from `rax`.
///
/// Each call becomes a call of code of ours that goes on to a function of
/// `victory-gpu` with `memcpy`'s arguments (the title's `memcpy`, then the
/// slots written marked): what the title's call did, the same registers
/// read and left. The 128-byte copy's last two stores become a jump to code
/// that does them and marks the table's four slots (the table begins on a
/// slot, as every table of the heap does). All three or none.
pub const COPIES: usize = 3;

/// How far from the allocator's first byte its call of `memcpy` may be
/// (+0x14c in 1.0.2.1).
const NEAR_ALLOCATOR: usize = 0x400;

/// `vmovups [base + disp8], ymm` or `vmovups [base], ymm` (no SIB, not
/// RIP-relative): its length, base register and displacement.
fn store_at(code: &[u8]) -> Option<(usize, u8, u8)> {
    let (at, _, _, x, b) = vmovups(code, 0x11)?;
    let modrm = *code.get(at + 1)?;
    let (mode, rm) = (modrm >> 6, modrm & 7);
    if x || rm == 4 || mode == 0 && rm == 5 {
        return None;
    }
    let base = rm | u8::from(b) << 3;
    match mode {
        0 => Some((at + 2, base, 0)),
        1 => Some((at + 3, base, *code.get(at + 2)?)),
        _ => None,
    }
}

/// A `mov r64, r64` (REX.W, `89` or `8B`, two registers): destination, source.
fn mov64(code: &[u8]) -> Option<(u8, u8)> {
    let (&prefix, &op, &modrm) = (code.first()?, code.get(1)?, code.get(2)?);
    if prefix & 0xf8 != 0x48 || modrm >> 6 != 3 {
        return None;
    }
    let (reg, rm) = (modrm >> 3 & 7 | (prefix & 4) << 1, modrm & 7 | (prefix & 1) << 3);
    match op {
        0x89 => Some((rm, reg)),
        0x8b => Some((reg, rm)),
        _ => None,
    }
}

/// The 128-byte table copy found by [`table`]: offsets from its first store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Table {
    /// The last two stores, replaced by the jump.
    pub store: usize,
    pub len: usize,
    /// The table's register.
    pub base: u8,
    /// The window's length, to the end of the `xor`.
    pub end: usize,
}

/// The 128-byte table copy at `code`: `vmovups [b+60h], ymm`, `[b+40h]`,
/// `[b+20h]`, `[b]`, one base register throughout, then up to four
/// `mov r64, r64` (which leave the flags) and a `xor r32, r32` of registers
/// (which sets every flag the stub changes).
pub fn table(code: &[u8]) -> Option<Table> {
    let mut at = 0;
    let (mut base, mut store) = (None, 0);
    for (k, disp) in [0x60u8, 0x40, 0x20, 0].into_iter().enumerate() {
        let (len, b, d) = store_at(code.get(at..)?)?;
        if d != disp || base.is_some_and(|x| x != b) {
            return None;
        }
        if k == 2 {
            store = at;
        }
        base = Some(b);
        at += len;
    }
    let len = at - store;
    for _ in 0..4 {
        if mov64(code.get(at..)?).is_none() {
            break;
        }
        at += 3;
    }
    let (prefix, p) = rex(code.get(at..)?);
    if prefix & 8 != 0 || !matches!(*code.get(at + p)?, 0x31 | 0x33) || *code.get(at + p + 1)? >> 6 != 3 {
        return None;
    }
    at += p + 2;
    (len >= 5).then_some(Table { store, len, base: base?, end: at })
}

/// The sources of `rcx`, `rdx` and `r8` for the `call rel32` at `code[at]`,
/// moved by the `mov r64, r64` just before it (up to four, the last move of
/// each); `None` unless all three are.
fn call_args(code: &[u8], at: usize) -> Option<[u8; 3]> {
    if *code.get(at)? != 0xe8 {
        return None;
    }
    let mut args = [None; 3];
    for k in 1..=4 {
        let Some((to, from)) = at.checked_sub(3 * k).and_then(|i| mov64(&code[i..])) else {
            break;
        };
        if let Some(n) = [1, 2, 8].iter().position(|&r| r == to) {
            args[n].get_or_insert(from);
        }
    }
    Some([args[0]?, args[1]?, args[2]?])
}

/// The target of a `call rel32` or `jmp rel32` at `code[i]`, `code` being at
/// `address`.
fn rel32(code: &[u8], i: usize, op: usize, address: usize) -> Option<usize> {
    let d = i32::from_le_bytes(code.get(i + op..i + op + 4)?.try_into().ok()?);
    usize::try_from((address + i + op + 4) as i64 + i64::from(d)).ok()
}

/// Whether any branch of `code` (at `address`), taking each byte as one may
/// begin there, goes into `from + 1..to`.
fn branch_into(code: &[u8], address: usize, from: usize, to: usize) -> bool {
    (0..code.len()).any(|i| {
        let target = match code[i] {
            0xeb | 0x70..=0x7f | 0xe0..=0xe3 => code.get(i + 1).map(|&d| (address + i + 2).wrapping_add_signed(isize::from(d as i8))),
            0xe8 | 0xe9 => rel32(code, i, 1, address),
            0x0f if code.get(i + 1).is_some_and(|b| b & 0xf0 == 0x80) => rel32(code, i, 2, address),
            _ => None,
        };
        target.is_some_and(|t| from < t && t < to)
    })
}

/// The code at `to` for the table copy `t` at `window`: its last two stores,
/// the four slots of the table marked if it lies whole in the heap, back.
fn table_stub(code: &[u8], t: &Table, window: usize, to: usize, marks: usize) -> Option<Vec<u8>> {
    let mut out = code.get(t.store..t.store + t.len)?.to_vec();
    out.extend([0x50, 0x52, 0x51]); // push rax ; push rdx ; push rcx
    out.extend([0x48 | (t.base >> 3) << 2, 0x89, 0xc0 | (t.base & 7) << 3]); // mov rax, base
    out.extend([0x48, 0xba]); // mov rdx, marks
    out.extend((marks as u64).to_le_bytes());
    out.extend([0x48, 0x2b, 0x02]); // sub rax, [rdx]
    out.extend([0x48, 0x3b, 0x42, 0x08]); // cmp rax, [rdx+8]
    let below = out.len();
    out.extend([0x73, 0]); // jae past the marks
    out.extend([0x48, 0x8d, 0x88, 0x80, 0, 0, 0]); // lea rcx, [rax+80h]
    out.extend([0x48, 0x3b, 0x4a, 0x08]); // cmp rcx, [rdx+8]
    let over = out.len();
    out.extend([0x77, 0]); // ja past the marks
    out.extend([0x48, 0xc1, 0xe8, 0x05]); // shr rax, 5: the first slot
    out.extend([0x48, 0x8b, 0x4a, 0x10]); // mov rcx, [rdx+16]
    out.extend([0xc7, 0x04, 0x01, 1, 1, 1, 1]); // mov dword [rcx+rax], 01010101h: four slots
    out.extend([0x48, 0x8b, 0x4a, 0x18]); // mov rcx, [rdx+24]
    out.extend([0x48, 0x89, 0xc2]); // mov rdx, rax
    out.extend([0x48, 0xc1, 0xea, 0x07]); // shr rdx, 7: the first slot's chunk
    out.extend([0xc6, 0x04, 0x11, 0x01]); // mov byte [rcx+rdx], 1
    out.extend([0x48, 0x83, 0xc0, 0x03]); // add rax, 3
    out.extend([0x48, 0xc1, 0xe8, 0x07]); // shr rax, 7: the last slot's chunk
    out.extend([0xc6, 0x04, 0x01, 0x01]); // mov byte [rcx+rax], 1
    let past = out.len();
    out[below + 1] = u8::try_from(past - (below + 2)).ok()?;
    out[over + 1] = u8::try_from(past - (over + 2)).ok()?;
    out.extend([0x59, 0x5a, 0x58]); // pop rcx ; pop rdx ; pop rax
    out.extend(crate::console_insn::jump(to + out.len(), window + t.store + t.len)?);
    Some(out)
}

/// Finds and hooks the frame allocator's table copies ([`COPIES`]) in the
/// image of `size` bytes at `base`, whose executable sections are `code`
/// (image offsets and lengths) and whose record stores [`apply`] patched at
/// `stores`. `hook(memcpy)` is the function of ours the calls go to, given
/// the title's `memcpy`. How many were hooked (all or none), said in the log.
///
/// # Safety
/// As [`apply`]; `hook` gives a function with `memcpy`'s arguments that
/// copies as the title's does, alive as long as the image runs.
pub unsafe fn apply_copies(
    base: usize,
    size: usize,
    code: &[(usize, usize)],
    stores: &[usize],
    marks: usize,
    hook: impl FnOnce(usize) -> usize,
) -> usize {
    // SAFETY: by the caller.
    unsafe { apply_copies_in(base, size, code, stores, marks, hook, function_of) }
}

/// [`apply_copies`], `functions` saying which function a place lies in.
///
/// # Safety
/// As [`apply_copies`].
unsafe fn apply_copies_in(
    base: usize,
    size: usize,
    code: &[(usize, usize)],
    stores: &[usize],
    marks: usize,
    hook: impl FnOnce(usize) -> usize,
    functions: Functions,
) -> usize {
    let began = std::time::Instant::now();
    let sections: Vec<(usize, usize)> =
        code.iter().filter_map(|&(offset, len)| Some((base + offset, base + offset.checked_add(len).filter(|&end| end <= size)?))).collect();
    // The title's code from `from` to `to`, in one executable section.
    let bytes = |from: usize, to: usize| -> Option<&[u8]> {
        sections.iter().find(|&&(start, end)| start <= from && from <= to && to <= end)?;
        // SAFETY: inside an executable section of the mapped image.
        Some(unsafe { std::slice::from_raw_parts(from as *const u8, to - from) })
    };
    let fail = |why: &str| {
        tracing::warn!(
            why,
            ms = began.elapsed().as_secs_f64() * 1e3,
            "renderer port 2: the frame allocator's table copies not patched, not as expected (another build?); they are left to the fallback (VICTORY_PORT_COPIES)"
        );
        0
    };
    let offset = |at: usize| format!("{:#x}", at - base);
    // 1. The 128-byte copy.
    let mut tables: Vec<(usize, Table)> = Vec::new();
    for &(start, end) in &sections {
        let Some(code) = bytes(start, end) else { continue };
        let mut i = 0;
        while i < code.len() {
            if matches!(code[i], 0xc4 | 0xc5)
                && let Some(t) = table(&code[i..])
            {
                tables.push((start + i, t));
                i += t.end;
            } else {
                i += 1;
            }
        }
    }
    tables.retain(|&(at, t)| in_one(functions, base, at, at + t.end));
    let [(window, t)] = tables[..] else {
        return fail(&format!("{} 128-byte table copies found, not 1: {}", tables.len(), tables.iter().map(|&(at, _)| offset(at)).collect::<Vec<_>>().join(" ")));
    };
    let at = window + t.store;
    let Some(copier) = functions(base, window) else { return fail("the 128-byte copy in no function") };
    let Some(copier_code) = bytes(copier.0, copier.1) else { return fail("the copier's function not in one section") };
    if branch_into(copier_code, copier.0, at, at + t.len) {
        return fail("a branch of the copier may go into the stores to be replaced");
    }
    // 2. The title's memcpy: the call whose destination is the table's.
    let calls: Vec<usize> = (0..copier_code.len()).filter(|&i| call_args(copier_code, i).is_some_and(|args| args[0] == t.base)).collect();
    let [call] = calls[..] else {
        return fail(&format!("{} calls of the copier with the table as destination, not 1", calls.len()));
    };
    let Some(memcpy) = rel32(copier_code, call, 1, copier.0).filter(|&m| functions(base, m).is_some_and(|f| f.0 == m)) else {
        return fail("the copier's call goes to no function's start");
    };
    let first_call = copier.0 + call;
    // 3. The allocator, called by two of the copier and the two fillers; its call of memcpy.
    let mut fillers: Vec<(usize, usize)> = stores.iter().filter_map(|&s| functions(base, s)).collect();
    fillers.sort_unstable();
    fillers.dedup();
    if fillers.len() != 2 {
        return fail(&format!("the record stores lie in {} functions, not 2", fillers.len()));
    }
    let mut callers: std::collections::BTreeMap<usize, usize> = std::collections::BTreeMap::new();
    for f in [copier, fillers[0], fillers[1]] {
        let Some(code) = bytes(f.0, f.1) else { continue };
        let mut called: Vec<usize> = (0..code.len())
            .filter(|&i| code[i] == 0xe8)
            .filter_map(|i| rel32(code, i, 1, f.0))
            .filter(|&target| target != memcpy && functions(base, target).is_some_and(|g| g.0 == target))
            .collect();
        called.sort_unstable();
        called.dedup();
        for target in called {
            *callers.entry(target).or_default() += 1;
        }
    }
    let mut seconds = std::collections::BTreeSet::new();
    for (&allocator, _) in callers.iter().filter(|&(_, &n)| n >= 2) {
        let Some(code) = bytes(allocator, allocator + NEAR_ALLOCATOR).or_else(|| {
            let end = sections.iter().find(|&&(s, e)| s <= allocator && allocator < e)?.1;
            bytes(allocator, end)
        }) else {
            continue;
        };
        for i in 0..code.len() {
            if call_args(code, i).is_some_and(|args| args[0] == 0)
                && rel32(code, i, 1, allocator) == Some(memcpy)
                && in_one(functions, base, allocator + i, allocator + i + 5)
            {
                seconds.insert(allocator + i);
            }
        }
    }
    let [second] = seconds.iter().copied().collect::<Vec<_>>()[..] else {
        return fail(&format!(
            "{} calls of memcpy into a fresh allocation near the {} functions two of the copier and the fillers call, not 1",
            seconds.len(),
            callers.values().filter(|&&n| n >= 2).count()
        ));
    };
    // The code of ours, then the title's.
    let target = hook(memcpy);
    let mut room = None;
    let Some(table_code) = bytes(window, window + t.end) else { return fail("the 128-byte copy not in one section") };
    let Some(table_to) = place(at, &mut room, |to| table_stub(table_code, &t, window, to, marks)) else {
        return fail("no room for code near the title's, or out of reach");
    };
    let mut onward = vec![0x48, 0xb8]; // mov rax, hook
    onward.extend((target as u64).to_le_bytes());
    onward.extend([0xff, 0xe0]); // jmp rax
    let Some(onward_to) = place(first_call, &mut room, |_| Some(onward)) else {
        return fail("no room for code near the title's");
    };
    let (Some(jump), Some(call_a), Some(call_b)) =
        (crate::console_insn::jump(at, table_to), crate::console_insn::jump(first_call, onward_to), crate::console_insn::jump(second, onward_to))
    else {
        return fail("out of reach");
    };
    let [call_a, call_b] = [call_a, call_b].map(|mut c| {
        c[0] = 0xe8;
        c
    });
    let mut done = 0;
    for (at, code, len) in [(at, &jump[..], t.len), (first_call, &call_a[..], 5), (second, &call_b[..], 5)] {
        // SAFETY: the title's code found above, which nothing runs yet.
        if unsafe { write_code(at, code, len) } {
            done += 1;
        } else {
            tracing::error!(site = offset(at), "renderer port 2: Windows would not make a table copy writable, it is left as it was");
        }
    }
    tracing::info!(
        patched = done,
        table = offset(at),
        memcpy = offset(memcpy),
        calls = format!("{} {}", offset(first_call), offset(second)),
        ms = began.elapsed().as_secs_f64() * 1e3,
        "renderer port 2: the frame allocator's table copies patched to tell the layer their slots (VICTORY_PORT_COPIES)"
    );
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows of the shape, assembled by hand from the instruction set (not
    /// the title's): with and without REX prefixes, the mask's register as
    /// index or base; and what is not one.
    fn windows() -> [Vec<u8>; 2] {
        [
            // and edx, 7FE0h ; vmovups ymm1, [r8] ; vmovups [rbx+rdx], ymm1 ;
            // movzx eax, byte [rdi+5] ; cmp eax, ebp
            [&[0x81, 0xe2][..], &MASK.to_le_bytes(), &[0xc4, 0xc1, 0x7c, 0x10, 0x08], &[0xc5, 0xfc, 0x11, 0x0c, 0x13], &[0x0f, 0xb6, 0x47, 0x05], &[0x39, 0xe8]].concat(),
            // and r11d, 7FE0h ; vmovups ymm2, [rsi] ; vmovups [r11+r10], ymm2 ;
            // movzx r9d, byte [rcx+0Ch] ; cmp r9d, eax
            [&[0x41, 0x81, 0xe3][..], &MASK.to_le_bytes(), &[0xc5, 0xfc, 0x10, 0x16], &[0xc4, 0x81, 0x7c, 0x11, 0x14, 0x13], &[0x44, 0x0f, 0xb6, 0x49, 0x0c], &[0x41, 0x39, 0xc1]].concat(),
        ]
    }

    #[test]
    fn the_shape_is_found_and_nothing_else() {
        let [a, b] = windows();
        assert_eq!(window(&a).map(|f| (f.store, f.len, f.end, f.lea)), Some((11, 5, 22, [0x48, 0x8d, 0x04, 0x13])));
        assert_eq!(window(&b).map(|f| (f.store, f.len, f.end, f.lea)), Some((11, 6, 25, [0x4b, 0x8d, 0x04, 0x13])));
        // Found in code around them, at their offsets.
        let code = [&[0xcc, 0x90][..], &a, &[0x90; 7], &b, &[0xc3]].concat();
        assert_eq!(find(&code).iter().map(|(at, _)| *at).collect::<Vec<_>>(), [2, 31]);
        // Not of the shape: another mask, another load register, the mask's
        // register not in the address, a displacement, the stack pointer as
        // base, no cmp after the movzx, a REX that names another register.
        let changed = |at: usize, to: u8| {
            let mut c = a.clone();
            c[at] = to;
            window(&c)
        };
        assert!(changed(3, 0x7e).is_none());
        assert!(changed(10, 0x10).is_none()); // vmovups ymm2, [r8]
        assert!(changed(15, 0x0b).is_none()); // [rbx+rcx]
        assert!(changed(14, 0x4c).is_none()); // [rbx+rdx+disp8]
        assert!(changed(15, 0x14).is_none()); // [rsp+rdx]
        assert!(changed(20, 0x3b).is_none()); // cmp r32, r/m32
        assert!(window(&[&[0x44][..], &a].concat()).is_none());
    }

    /// The marks `victory-gpu` keeps, for the test.
    #[repr(C)]
    struct Marks {
        start: u64,
        len: u64,
        slots: *mut u8,
        chunks: *mut u8,
    }

    /// A window in code of the test's, patched and run: the record is stored
    /// as before, every register comes back, and the slot and its chunk are
    /// marked when the table is in the heap, nothing otherwise.
    #[test]
    fn a_patched_store_stores_and_marks_its_slot() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_READWRITE, VirtualAlloc};
        let [_, b] = windows();
        // fn(offset: rcx, table: rdx, record: r8) -> rax: r11 masked, the
        // table in r10, the record from rsi; rax the store's address again.
        let mut code: Vec<u8> = vec![0x56]; // push rsi
        code.extend([0x49, 0x89, 0xcb]); // mov r11, rcx
        code.extend([0x49, 0x89, 0xd2]); // mov r10, rdx
        code.extend([0x4c, 0x89, 0xc6]); // mov rsi, r8
        code.extend([0x48, 0x89, 0xe1]); // mov rcx, rsp: what the movzx reads
        let at = code.len();
        code.extend(&b);
        code.extend([0x4b, 0x8d, 0x04, 0x13]); // lea rax, [r11+r10]
        code.extend([0x5e, 0xc5, 0xf8, 0x77, 0xc3]); // pop rsi ; vzeroupper ; ret
        type F = unsafe extern "system" fn(u64, *mut u8, *const u8) -> u64;
        // SAFETY: fresh memory of the test's, the code patched before it runs.
        unsafe {
            let place = VirtualAlloc(std::ptr::null(), 0x10000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as usize;
            let heap = VirtualAlloc(std::ptr::null(), 0x10000, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as *mut u8;
            assert!(place != 0 && !heap.is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), (place + 0x100) as *mut u8, code.len());
            let (mut slots, mut chunks) = (vec![0u8; 0x8000 / 32], vec![0u8; 0x8000 / 32 / 128]);
            let marks = Box::new(Marks { start: heap as u64 + 0x2000, len: 0x8000, slots: slots.as_mut_ptr(), chunks: chunks.as_mut_ptr() });
            let mine = [(0x100 + at, at + b.len())];
            // (No unwind tables for the test's code: taken as one function.)
            let any: Functions = |base, _| Some((base, base + 0x10000));
            assert_eq!(apply_in(place, 0x10000, &mine, &raw const *marks as usize, 2, any), [], "not the count expected");
            assert_eq!(*((place + 0x100 + at + 11) as *const u8), 0xc4);
            assert_eq!(apply_in(place, 0x10000, &mine, &raw const *marks as usize, 1, any), [place + 0x100 + at + 11]);
            assert_eq!(*((place + 0x100 + at + 11) as *const u8), 0xe9);
            let f: F = std::mem::transmute(place + 0x100);
            let record: [u8; 32] = std::array::from_fn(|k| k as u8 ^ 0x5a);
            // Slot 130 of the heap: chunk 1. The mask keeps 0x40 of the offset.
            let table = heap.add(0x2000 + 128 * 32);
            assert_eq!(f(0x40 | 0x8000_0000, table, record.as_ptr()), table as u64 + 0x40);
            assert_eq!(std::slice::from_raw_parts(table.add(0x40), 32), &record);
            assert_eq!((slots[130], slots.iter().filter(|&&s| s != 0).count(), &chunks[..]), (1, 1, &[0, 1, 0, 0, 0, 0, 0, 0][..]));
            // Before the heap: stored, not marked.
            slots.fill(0);
            chunks.fill(0);
            let below = heap.add(0x1000);
            assert_eq!(f(0x20, below, record.as_ptr()), below as u64 + 0x20);
            assert_eq!(std::slice::from_raw_parts(below.add(0x20), 32), &record);
            assert!(slots.iter().chain(&chunks).all(|&s| s == 0));
            drop(marks);
        }
    }

    /// The 128-byte copy (by hand, base rdi) found, patched and run: the four
    /// records stored as before, the four slots and their chunks marked; and
    /// the arguments of a call read from the moves before it.
    #[test]
    fn the_table_copy_is_found_and_marks_its_slots() {
        use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, PAGE_READWRITE, VirtualAlloc};
        // mov rcx, rdi ; mov rdx, rbp ; mov r8, r13 ; mov r14, rax ; call
        let call = [0x48, 0x89, 0xf9, 0x48, 0x89, 0xea, 0x4d, 0x89, 0xe8, 0x49, 0x89, 0xc6, 0xe8, 0, 0, 0, 0];
        assert_eq!(call_args(&call, 12), Some([7, 5, 13]));
        assert_eq!(call_args(&call[3..], 9), None, "rcx not moved");
        // vmovups [rdi+60h], ymm3 ; [rdi+40h], ymm2 ; [rdi+20h], ymm1 ; [rdi], ymm0 ;
        // mov rcx, rsi ; xor r9d, r9d
        let window = [0xc5, 0xfc, 0x11, 0x5f, 0x60, 0xc5, 0xfc, 0x11, 0x57, 0x40, 0xc5, 0xfc, 0x11, 0x4f, 0x20, 0xc5, 0xfc, 0x11, 0x07, 0x48, 0x89, 0xf1, 0x45, 0x31, 0xc9];
        let t = table(&window).unwrap();
        assert_eq!((t.store, t.len, t.base, t.end), (10, 9, 7, 25));
        assert!(table(&window[..22]).is_none(), "no xor");
        assert!(table(&[&window[..3], &[0x5e], &window[4..]].concat()).is_none(), "another base");
        // fn(table: rcx, records: rdx)
        let mut code: Vec<u8> = vec![0x57, 0x48, 0x89, 0xcf]; // push rdi ; mov rdi, rcx
        code.extend([0xc5, 0xfc, 0x10, 0x02, 0xc5, 0xfc, 0x10, 0x4a, 0x20, 0xc5, 0xfc, 0x10, 0x52, 0x40, 0xc5, 0xfc, 0x10, 0x5a, 0x60]); // ymm0..3 from [rdx..]
        let at = code.len();
        code.extend(window);
        code.extend([0x5f, 0xc5, 0xf8, 0x77, 0xc3]); // pop rdi ; vzeroupper ; ret
        type F = unsafe extern "system" fn(*mut u8, *const u8);
        // SAFETY: fresh memory of the test's, the code patched before it runs.
        unsafe {
            let place = VirtualAlloc(std::ptr::null(), 0x10000, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) as usize;
            let heap = VirtualAlloc(std::ptr::null(), 0x10000, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE) as *mut u8;
            assert!(place != 0 && !heap.is_null());
            std::ptr::copy_nonoverlapping(code.as_ptr(), place as *mut u8, code.len());
            let (mut slots, mut chunks) = (vec![0u8; 0x8000 / 32], vec![0u8; 0x8000 / 32 / 128]);
            let marks = Box::new(Marks { start: heap as u64 + 0x2000, len: 0x8000, slots: slots.as_mut_ptr(), chunks: chunks.as_mut_ptr() });
            let to = place + 0x2000;
            let body = table_stub(&window, &t, place + at, to, &raw const *marks as usize).unwrap();
            std::ptr::copy_nonoverlapping(body.as_ptr(), to as *mut u8, body.len());
            assert!(write_code(place + at + t.store, &crate::console_insn::jump(place + at + t.store, to).unwrap(), t.len));
            let f: F = std::mem::transmute(place);
            let records: [u8; 128] = std::array::from_fn(|k| (k as u8).wrapping_mul(7) ^ 0x3c);
            // Slots 126..130: over the end of chunk 0.
            let table = heap.add(0x2000 + 126 * 32);
            f(table, records.as_ptr());
            assert_eq!(std::slice::from_raw_parts(table, 128), &records);
            assert_eq!((&slots[125..131], slots.iter().filter(|&&s| s != 0).count(), &chunks[..2]), (&[0, 1, 1, 1, 1, 0][..], 4, &[1, 1][..]));
            // Over the heap's end: stored, not marked.
            slots.fill(0);
            chunks.fill(0);
            let over = heap.add(0x2000 + 0x8000 - 64);
            f(over, records.as_ptr());
            assert_eq!(std::slice::from_raw_parts(over, 128), &records);
            assert!(slots.iter().chain(&chunks).all(|&s| s == 0));
            drop(marks);
        }
    }
}
