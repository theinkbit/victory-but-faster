//! `VICTORY_CLWB_COUNT=1`: the title's cache write-back loops tell
//! `victory_gpu` what they write back, for a count of how well they cover
//! what its CPU writes to cached, GPU non-coherent memory (`victory_gpu`'s
//! `clwbcount`). Off by default; with it on the title runs as before, the
//! loops one jump away.
//!
//! The retail executable (1.0.2.1) writes back with eight loops of the same
//! form, one cache line a pass, the first line's address in `base` and the
//! last byte's in `last`:
//!
//! ```text
//! top: clwb [base]; add base, 0x40; cmp base, last; jbe top
//! ```
//!
//! one in its write-back helper (`0x144e4b670`, `(pointer, bytes)` in
//! `rcx`/`rdx`, 33 callers), five inlined in `0x14532f140`, and one each at
//! `0x144ecc84a` and `0x1450f75f5`. No other code branches into them. Each
//! loop becomes a jump to a copy of it behind a few instructions that put
//! `(base, last)` into the ring (`victory_gpu::clwb_ring`): two registers
//! saved and restored, one `lock xadd`, two stores. The flags are not kept:
//! the loop sets them before it reads them, and nothing after it reads them
//! before the loop's own `cmp`. The title has not run when they are patched,
//! so no thread is inside one. Its streaming stores with `sfence` are not
//! counted.

/// A loop: where it is in the image, its bytes, and its registers' numbers.
struct Site {
    rva: usize,
    bytes: &'static [u8],
    base: u8,
    last: u8,
}

const RAX: u8 = 0;
const RCX: u8 = 1;
const R8: u8 = 8;
const R9: u8 = 9;

const SITES: [Site; 8] = [
    // The helper: clwb [rcx]; add rcx, 0x40; cmp rcx, rax; jbe.
    Site { rva: 0x04e4_b680, bytes: &[0x66, 0x0f, 0xae, 0x31, 0x48, 0x83, 0xc1, 0x40, 0x48, 0x39, 0xc1, 0x76, 0xf3], base: RCX, last: RAX },
    // 0x14532f140: clwb [rax]; add rax, 0x40; cmp rax, rcx; jbe.
    Site { rva: 0x0532_f1b0, bytes: &[0x66, 0x0f, 0xae, 0x30, 0x48, 0x83, 0xc0, 0x40, 0x48, 0x39, 0xc8, 0x76, 0xf3], base: RAX, last: RCX },
    Site { rva: 0x0532_f1f0, bytes: &[0x66, 0x0f, 0xae, 0x30, 0x48, 0x83, 0xc0, 0x40, 0x48, 0x39, 0xc8, 0x76, 0xf3], base: RAX, last: RCX },
    Site { rva: 0x0532_f230, bytes: &[0x66, 0x0f, 0xae, 0x30, 0x48, 0x83, 0xc0, 0x40, 0x48, 0x39, 0xc8, 0x76, 0xf3], base: RAX, last: RCX },
    Site { rva: 0x0532_f280, bytes: &[0x66, 0x0f, 0xae, 0x30, 0x48, 0x83, 0xc0, 0x40, 0x48, 0x39, 0xc8, 0x76, 0xf3], base: RAX, last: RCX },
    Site { rva: 0x0532_f2ba, bytes: &[0x66, 0x0f, 0xae, 0x30, 0x48, 0x83, 0xc0, 0x40, 0x48, 0x39, 0xc8, 0x76, 0xf3], base: RAX, last: RCX },
    // clwb [r9]; add r9, 0x40; cmp r9, rax; jbe.
    Site { rva: 0x04ec_c84a, bytes: &[0x66, 0x41, 0x0f, 0xae, 0x31, 0x49, 0x83, 0xc1, 0x40, 0x49, 0x39, 0xc1, 0x76, 0xf2], base: R9, last: RAX },
    // clwb [r8]; add r8, 0x40; cmp r8, r9; jbe.
    Site { rva: 0x050f_75f5, bytes: &[0x66, 0x41, 0x0f, 0xae, 0x30, 0x49, 0x83, 0xc0, 0x40, 0x4d, 0x39, 0xc8, 0x76, 0xf2], base: R8, last: R9 },
];

/// `jmp rel32` at `at` to `to`, if it reaches.
fn jump(at: usize, to: usize) -> Option<[u8; 5]> {
    let rel = i32::try_from(to as i64 - (at as i64 + 5)).ok()?;
    let [a, b, c, d] = rel.to_le_bytes();
    Some([0xe9, a, b, c, d])
}

/// The code at `stub` for the loop at `at`: the range into the ring, the
/// loop (its `jbe` relative to itself, so as it was), back after it.
fn stub(site: &Site, at: usize, stub: usize, (next, slots, mask): (usize, usize, u32)) -> Option<Vec<u8>> {
    // r10 and r11 are saved: inlined, the loop's function may hold anything
    // in them.
    if [site.base, site.last].iter().any(|&r| r == 4 || r == 10 || r == 11) {
        return None;
    }
    let mut code = vec![0x41, 0x52, 0x41, 0x53]; // push r10; push r11
    code.extend([0x49, 0xba]); // mov r10, the ring's counter
    code.extend((next as u64).to_le_bytes());
    code.extend([0x41, 0xbb, 1, 0, 0, 0]); // mov r11d, 1
    code.extend([0xf0, 0x4d, 0x0f, 0xc1, 0x1a]); // lock xadd [r10], r11
    code.extend([0x41, 0x81, 0xe3]); // and r11d, mask
    code.extend(mask.to_le_bytes());
    code.extend([0x49, 0xc1, 0xe3, 0x04]); // shl r11, 4
    code.extend([0x49, 0xba]); // mov r10, the slots
    code.extend((slots as u64).to_le_bytes());
    code.extend([0x4d, 0x01, 0xda]); // add r10, r11
    // mov [r10], base; mov [r10 + 8], last
    let rex = |r: u8| 0x49 | if r >= 8 { 0x04 } else { 0 };
    code.extend([rex(site.base), 0x89, (site.base & 7) << 3 | 2]);
    code.extend([rex(site.last), 0x89, 0x40 | (site.last & 7) << 3 | 2, 8]);
    code.extend([0x41, 0x5b, 0x41, 0x5a]); // pop r11; pop r10
    code.extend(site.bytes);
    let end = stub + code.len();
    code.extend(jump(end, at + site.bytes.len())?);
    Some(code)
}

/// Memory for code within reach of a `jmp rel32` from `at`.
fn near(at: usize, len: usize) -> Option<usize> {
    use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};
    let at = at & !0xffff;
    (0x10_0000..0x7000_0000).step_by(0x10_0000).flat_map(|d| [at.checked_sub(d), at.checked_add(d)]).flatten().find_map(|place| {
        // SAFETY: reserves free memory at that address or fails.
        let got = unsafe { VirtualAlloc(place as *const _, len, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE) } as usize;
        (got != 0).then_some(got)
    })
}

/// With `VICTORY_CLWB_COUNT=1`, hooks the write-back loops of the title
/// mapped at `base` (`size` bytes), before it runs. Nothing is patched if a
/// loop's bytes are not the retail build's.
pub fn install(base: usize, size: usize) {
    use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
    use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // `VICTORY_CLWB_TRACK=1` needs the same hooks, and tracks only once all
    // of them are in.
    if !victory_gpu::clwb_count_on() && !victory_gpu::clwb_track_on() {
        return;
    }
    let fits = SITES.iter().all(|s| {
        s.rva + s.bytes.len() <= size
            // SAFETY: inside the mapped image.
            && unsafe { std::slice::from_raw_parts((base + s.rva) as *const u8, s.bytes.len()) } == s.bytes
    });
    if !fits {
        tracing::warn!("VICTORY_CLWB_COUNT: the title's write-back loops are not the retail build's: not hooked, nothing counted");
        return;
    }
    const ROOM: usize = 4096;
    let Some(room) = near(base + SITES[0].rva, ROOM) else {
        tracing::warn!("VICTORY_CLWB_COUNT: no memory near the title's code: not hooked");
        return;
    };
    let ring = victory_gpu::clwb_ring();
    let mut used = 0;
    let mut plan = Vec::new();
    for s in &SITES {
        let at = base + s.rva;
        let place = room + used;
        let (Some(code), Some(jump)) = (stub(s, at, place, ring), jump(at, place)) else {
            tracing::warn!("VICTORY_CLWB_COUNT: a write-back loop out of reach: not hooked");
            return;
        };
        used += code.len().next_multiple_of(16);
        if used > ROOM {
            return;
        }
        plan.push((at, place, code, jump, s.bytes.len()));
    }
    let mut all = true;
    for (at, place, code, jump, len) in plan {
        let mut patch = vec![0xcc; len];
        patch[..5].copy_from_slice(&jump);
        let mut old = 0u32;
        // SAFETY: the stub goes into memory made for it; the loop's bytes are
        // the title's code, which nothing runs yet, made writable for the
        // patch and put back.
        unsafe {
            std::ptr::copy_nonoverlapping(code.as_ptr(), place as *mut u8, code.len());
            if VirtualProtect(at as *const _, len, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
                tracing::warn!(at = format_args!("{at:#x}"), "VICTORY_CLWB_COUNT: a write-back loop could not be written: not hooked");
                all = false;
                continue;
            }
            std::ptr::copy_nonoverlapping(patch.as_ptr(), at as *mut u8, len);
            VirtualProtect(at as *const _, len, old, &mut old);
            FlushInstructionCache(GetCurrentProcess(), at as *const _, len);
        }
    }
    // SAFETY: our own memory, written above.
    unsafe { FlushInstructionCache(GetCurrentProcess(), room as *const _, used) };
    if all {
        victory_gpu::clwb_hooked();
    }
    tracing::info!(
        loops = SITES.len(),
        stubs = format_args!("{room:#x}"),
        "VICTORY_CLWB_COUNT: the title's cache write-back loops are counted (the helper at +0x4e4b670 and seven inlined)"
    );
}
