# victory-but-faster

A private fork of [VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA), the Xbox Series
compatibility layer, tuned and measured on one mid-range PC. This repository is a clean snapshot of
that work with a fresh history. This README is mostly about **what we found**: where the time goes,
what made it faster, what didn't, and the traps that cost hours. The build and play steps are at the
end.

**The full write-up, with every experiment, the GDK memory model and all the numbers, is in
[FINDINGS.md](FINDINGS.md).**

**No game files are in this repository**, and none may be added: no archives, executables, shaders,
textures, logs that quote them, or bytes copied out of the game's executable. You run your own dump.

The upstream README is kept in [docs/README-upstream.md](docs/README-upstream.md). Where to pick the
work up next is in [CONTINUATION.md](CONTINUATION.md).

## The machine

| Part | |
| --- | --- |
| CPU | Intel i5-13500 (6 P-cores, 8 E-cores, 20 threads) |
| GPU | NVIDIA RTX 4000 SFF Ada, 20 GB, 70 W, PCIe 4.0 x16, Resizable BAR on |
| RAM | 64 GB |
| OS | Windows 11 |

## Results

Series S profile, DLSS Quality, no frame generation, everyday switches (see "Play").

| Scene | Before (start of 2026-11-28) | Now |
| --- | --- | --- |
| Indoors, cutscenes | 9-13 fps | 17-20 fps |
| Open world, open water | 7-10 fps | about 13 fps |

The Series X profile (`-Res 1080`) runs about 1 fps behind Series S with no visible quality
difference, so Series S is the everyday choice.

## The core finding: this is a memory problem, and it's CPU-bound

On the console, the CPU and GPU share one pool of memory. On a PC they don't, so every frame the
layer has to work out what the game changed in its memory and copy it to the GPU. That bookkeeping
runs on one thread (the submitting thread), and it is the frame rate limit:

- **The submitting thread spends about 45 ms a frame indoors and 60-70 ms in the open world.** The
  GPU is often half idle, waiting on it.
- **20-90 MB of game memory is copied every frame.** Most of it is physically mapped graphics memory
  that only the page-protection guards can track, and they track it in 64 KiB blocks, so whole blocks
  are copied.
- **Each `VirtualProtect` call costs about 23 microseconds**, and there are 550-1,100 a frame. A full
  guard cycle on a block (protect, fault, unprotect) costs more than simply copying the 64 KiB block.
- Lowering the resolution doesn't help. DLSS Performance (half the pixels) made no difference,
  because the pixels aren't the problem.

The split of copying, measured with the memory-class counters in one heavy scene:

| Memory | MB per frame | How it's copied |
| --- | --- | --- |
| Graphics memory mapped by physical page | about 22-92 | whole 64 KiB blocks |
| of which the 174 MB constants heap | about 11-23 | whole blocks |
| Write-combined ("garlic") | about 12-15 | about half in 4 KiB parts |
| Coherent ("onion") | under 1 | |
| Copied back from the GPU | about 1 | |

## What helped

| Change | Effect |
| --- | --- |
| `VICTORY_PORT_GUARD` (guards under a shared lock, from Project Neptune) | The biggest open-world win: guard-lock waits from 358 ms to about 29 ms, frames from 100-160 ms to 80-96 ms. |
| DLSS actually on (see "Traps") | Removed black flashing textures and a maxed GPU. |
| Full descriptor check off (`VICTORY_PORT_DESCRIPTORS_CHECK` unset) | Submitting thread from 94 ms to 66 ms. |
| `VICTORY_FILL_TITLE` | Removed about 21 ms a frame of waiting for the GPU on a small constants fill. |
| `VICTORY_PORT_LANDED_EXACT` | Descriptor marks from GPU landings compared once instead of slot by slot: about 14 ms less. |
| `-NoFrameGenReady` | Frame generation loaded "ready but off" still hooks the present. Busy scenes from a 12.9 to a 15.8 fps median. |
| `VICTORY_GUARD_BATCH` | Guard-lock waits from 72-82 ms to about 10 ms a frame (summed over threads). |
| `VICTORY_GUARD_HOT=50` | Constantly rewritten blocks stay open and are copied whole: about 30% fewer protection calls. |
| `VICTORY_DYNAMIC_WAIT` | Waits for dynamic descriptor slots instead of dropping draws: fixed a freeze on entering water. |
| Series S profile | Slightly faster than Series X at the same picture quality. |

## What didn't help (tried and measured)

| Idea | What happened |
| --- | --- |
| Constants heap read in place by the GPU (`VICTORY_INPLACE_CONSTANTS`) | CPU 10 ms faster, but the GPU waits 40+ ms reading over PCIe. A net loss, even at DLSS Performance. Another fork measured the same wall on an RTX 5080. |
| 4 KiB guard steps (`VICTORY_GUARD_4K`) | The game writes about 6 steps per 64 KiB block, so the extra faults cost more than the copying saved. |
| Constants copied by referenced spans (`VICTORY_CONSTANTS_SPANS`) | Root constant buffers are declared 64 KiB, so almost every block is still copied whole. Saved about 6 MB, cost about 6 ms. |
| Compare before copy (`VICTORY_GUARD_PAGE_COMPARE`) | Saved GPU uploads but cost CPU time on the limiting thread. A wash. |
| Write-combined buffers in ReBAR memory (`VICTORY_WC_BAR`) | Works with no glitches, but only about 1.7 MB a frame qualifies. No visible change. |
| Eleven upstream speed commits (branch `upstream-ports`) | Copy-back went from about 20 to 55-92 ms and snapshots from 0 to 31 ms. A cutscene dropped from 20 to 10 fps. Reverted. |
| Journal lock split (`VICTORY_PORT_JOURNAL`) | Crashed once with a null write in a cutscene. Off. |
| Async residency (`VICTORY_RESIDENT_ASYNC`) | Buffers still blocked, with up to 1.6 s stalls. Off. |
| Hybrid-CPU pins for the game's own threads | Measured slower in another fork on an i5-14400F. Our own threads are already placed on P-cores. |
| Resizable BAR alone | Nothing by itself; code has to use it, and the constants heap can't move because the game picks its addresses. |

## Traps that cost hours

- **The driver cache is keyed by the exe's path.** The NVIDIA driver files its pipeline cache under
  the full path of the exe, not its contents. A warm done with one path does nothing for an exe run
  from another: each new pipeline took a p90 of 920 ms instead of 35 ms, which showed up as lag when
  turning around. Always swap new builds into the warmed path.
- **The F1 menu writes a settings file that overrides the command line.** `victory-settings.txt` next
  to the launcher is applied over your switches at every start. A saved "DLSS off" silently turned
  DLSS off for every run after it, which caused black flashing textures and a 98% busy GPU, and
  sent us chasing the wrong code changes. Keep DLSS and frame generation in the command, and check
  this file first when visuals or speed change.
- **A saved pipeline cache can stop the game booting.** A pipeline library written at exit once made
  every later start hit the same breakpoint 3 seconds in. Moving `host-pipelines.bin`,
  `early-pipelines.txt` and `slow-pipelines.txt` out of `%LOCALAPPDATA%\VIctory\cache\pipelines`
  fixed it.
- **Warm after any translator change.** New shader translation means new cache keys: run
  `victory.exe warm` from the deploy path (all known pipelines, about 50 minutes here). `warm --used`
  only covers what the last runs drew with.
- **Compare runs at equal draw counts.** A cutscene and the open world differ by 2-3x in cost, so
  compare light (under 3,000 draws), busy (3,000-6,000) and heavy (over 6,000) separately.
- **The "waiting" count in the frame line is the texture queue's total**, not a backlog.

## Still open

- **`DeserializeGraphicsPipelineStateX` isn't implemented.** The game calls it 16,384 times; those
  pipelines are skipped and their draws dropped, which leaves objects missing in cutscenes (a black
  phone screen, for one). The packed format is understood in outline (a 0x108-byte description with
  a 0x200-byte GFX10 register packet and seven stages) but not yet decoded.
- **The guard cost itself.** Learning what the game wrote to physically mapped memory needs a
  cheaper method than page protection.
- More in [CONTINUATION.md](CONTINUATION.md).

## Where this comes from

This snapshot is upstream VIctory-NVIDIA as of 2026-11-28 (d4b5d517) plus the work above. The full
commit history, with each change as its own commit citing its source, lives in the private working
repository `theinkbit/victory-ham` (branch `ham-up2`; the reverted upstream ports are on
`upstream-ports` there).

## Credits and licence

GPL-3.0, as upstream (see [LICENSE](LICENSE)). Built on VIctory and VIctory-NVIDIA
(trustno1-coder and contributors), with ported work from Project Neptune VI, cool_fox,
crbns/victory-tapin, whiteh4cker-tr/VIctory_sm86 and zexulz/zexulz-port. Each port is credited in
the commit history of the working repository.

## Build

```powershell
$env:CARGO_TARGET_DIR = 'D:\VIctory-trustno1\target-hamup2'
$env:RUSTFLAGS = '-C target-cpu=native'
cargo build --profile release-lto --locked -p victory
Copy-Item D:\VIctory-trustno1\target-hamup2\release-lto\victory.exe D:\VIctory-trustno1\target-hamup\release\victory.exe
```

`release-lto` is fat LTO with one codegen unit, compiled for this CPU. A plain
`cargo build --release` works too and builds faster. Always copy the result to the same path.

Tests (the parallel run is flaky in the watch and descriptor tests, on the unmodified baseline too):

```powershell
cargo test --release -p victory-gpu -- --test-threads=1
cargo test --release -p victory-hle
```

## Play

```powershell
& D:\VIctory-trustno1\scripts\play-foxhound.ps1 -Exe '<your dump>\game_scarlett_master.exe' -Victory D:\VIctory-trustno1\target-hamup\release\victory.exe -SeriesS -Dlss quality -NoFrameGenReady -More @{VICTORY_BARRIER_PRECISE='1'; VICTORY_BARRIER_BUFFERS='1'; VICTORY_TWIN_CACHE='1'; VICTORY_VIEW_CACHE_SHARED='1'; VICTORY_UNDER_NARROW='1'; VICTORY_STEPS_OFF='1'; VICTORY_REFRESH_PREFILTER='1'; VICTORY_PLACED_READS='1'; VICTORY_JOIN_WIDE='1'; VICTORY_CLAMP_BATCH='1'; VICTORY_AVX2_RUNS='1'; VICTORY_THIN_THREADS='4'; VICTORY_TITLE_WRITE_RANGE='1'; VICTORY_DYNAMIC_WAIT='1'; VICTORY_DYNAMIC_WAIT_MS='30'; VICTORY_PORT_GUARD='1'; VICTORY_PORT_DESCRIPTORS='1'; VICTORY_PIPELINE_WAIT_MS='16'; VICTORY_FILL_TITLE='1'; VICTORY_REFRESH_WIDE='1'; VICTORY_GUARD_BATCH='1'; VICTORY_GUARD_HOT='50'}
```

For the Series X profile, use `-Res 1080` instead of `-SeriesS`. Logs are in
`%LOCALAPPDATA%\VIctory\logs`.

## Rules

- No game data, ever.
- No keys, decryption or protection workarounds.
- Nothing online for the game (crash uploads are blocked by the layer).
- Risky changes go behind a `VICTORY_*` switch, off by default, until a game run proves them.
- No filler tests.
