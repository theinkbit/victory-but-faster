# Findings

A detailed record of the performance and correctness work done on this fork of VIctory-NVIDIA
(the Xbox Series compatibility layer) on 2026-11-28 and 2026-11-29. It covers how the layer spends
its time, every experiment with its measured result, what the Xbox GDK documentation says about the
console's memory model and how that maps (or doesn't) onto a PC, the traps that wasted hours, and
what other forks did.

All numbers come from this layer's own logs on one machine. Treat them as measurements of this PC,
not general truths: a faster CPU moves every bottleneck.

Contents:

1. [Machine and method](#1-machine-and-method)
2. [How the layer works (the parts that matter for speed)](#2-how-the-layer-works)
3. [Results over time](#3-results-over-time)
4. [The bottleneck in detail](#4-the-bottleneck-in-detail)
5. [What the GDK documentation says](#5-what-the-gdk-documentation-says)
6. [Resizable BAR](#6-resizable-bar)
7. [Every experiment](#7-every-experiment)
8. [Correctness problems found](#8-correctness-problems-found)
9. [Operational traps](#9-operational-traps)
10. [Other forks and what was taken from them](#10-other-forks)
11. [Numbers reference](#11-numbers-reference)
12. [Open questions](#12-open-questions)

---

## 1. Machine and method

| Part | |
| --- | --- |
| CPU | Intel Core i5-13500: 6 P-cores (12 threads) and 8 E-cores, 20 logical CPUs |
| GPU | NVIDIA RTX 4000 SFF Ada Generation: AD104, 20 GB GDDR6, 70 W, roughly RTX 3070-class raster speed |
| Bus | PCIe 4.0 x16; Resizable BAR enabled during this work (BAR1 256 MiB, then 32 GiB) |
| RAM | 64 GB |
| Board | ASUS PRIME B760M-A D4, UEFI boot |
| OS | Windows 11, NVIDIA driver 621.14 |

Settings used for the comparable runs: Series S profile (or Series X with `-Res 1080`), DLSS Quality,
no frame generation, the "everyday" switch set listed in README.md.

### Reading the logs

The layer writes one log per run to `%LOCALAPPDATA%\VIctory\logs\foxhound-<date>-<time>.log`. The
first line holds the console profile and every `VICTORY_*` switch in effect, which is the first thing
to check when two runs disagree. The lines used throughout this document:

| Log line | What it gives |
| --- | --- |
| `<fps> fps, <ms> ms/frame (<prep> preparing: copies <ms> ms <MB> MB, textures ..., <gpu> on the GPU, <back> copying back ...), <draws> draws/frame, dropped <n> without a host pipeline (<n> being made) ...` | The per-second summary. "preparing" is the submitting thread's time. |
| `preparing per frame, the submitting thread: ...` | That thread's time split: write-watch asking, title bytes under flights' writes, lists' steps (refreshes, copies and fills), snapshots, card-memory copies, sending, waiting for flights. |
| `the card's clock per frame: nothing of ours queued <ms> (the card about <n>% busy by this count) ...; the submitting thread stood waiting for the card <ms>` | Whether the GPU is waiting on us or we on it. |
| `of the waiting for the card in settles, per frame, by what settled: ...` | Why the submitting thread waited for earlier GPU work. |
| `copies by memory class per frame: ...` | Refresh traffic split by the title's memory type (added during this work). |
| `guards' protection calls per frame: ...` | `VirtualProtect` counts and time, and guard-lock waits by source line (added during this work). |
| `frame_times: ...` | Median, p95, p99 and longest frame each second. |

### Comparing runs fairly

Scenes differ by 2-3x in cost. Runs were compared only within the same draw-count band: light (under
3,000 draws a frame, mostly cutscenes and small rooms), busy (3,000-6,000, the prison yard, the diner
table), heavy (over 6,000, the open world and open water). Medians per band, not single readings.

---

## 2. How the layer works

Only the parts that decide speed.

**Title memory and host copies.** The game ("the title") allocates memory through the Xbox memory
APIs, which the layer implements on top of Windows virtual memory. The GPU can't read the title's
memory directly on a PC with a discrete card, so the layer keeps *host copies*: D3D12 resources in
the card's memory or in upload memory. Before each submission it must bring every host copy the
submission reads up to date with title memory. That is a *refresh*.

**Knowing what changed.** Two mechanisms tell the layer which title memory was written:

- **The kernel write watch** (`MEM_WRITE_WATCH`, `GetWriteWatch`) for private memory the title
  allocated normally. Cheap to ask, precise to 4 KiB.
- **Guards** for memory the write watch can't see, notably memory the title maps by physical page
  (its graphics memory and big heaps). A guard makes a 64 KiB block read-only with `VirtualProtect`;
  the title's first write faults, the fault handler opens the block, notes it as written, and the next
  refresh copies it and protects it again.

A *journal* collects what both mechanisms report, by 4 KiB part where it can.

**Submissions and flights.** The title records command lists; worker threads translate them
(`VICTORY_THIN`); the submitting thread prepares each submission (refreshes, copies, descriptor
mirroring, barriers) and sends it. A submission on the GPU is a *flight*. When it finishes, anything
its shaders wrote that the title may read is copied back into title memory: a *landing*. A relay
thread does the landings beside the submitting thread.

**Descriptors.** The title writes descriptor records straight into its descriptor heaps. The layer
mirrors new or changed records into host descriptor heaps.

**Pipelines.** Console shaders (RDNA2 machine code) are translated to host shaders, cached on disk,
then built into host pipelines through the driver, whose own on-disk cache keeps the result. A
pipeline that isn't built yet means its draws are dropped or waited for.

---

## 3. Results over time

Series S unless noted, DLSS Quality unless noted. "Busy" and "heavy" as defined in section 1.

| When | Build and setting | Light | Busy | Heavy | Notes |
| --- | --- | --- | --- | --- | --- |
| 11-28 morning | earlier `ham` build | | 9-13 | 7-10 | starting point |
| 11-28 16:16 | Neptune guard port on | | 58 ms frames indoors | 80-96 ms frames | open world was 100-160 ms before |
| 11-28 23:41 | upstream merge, full descriptor check on | | 9-13 | | submitting thread 94 ms |
| 11-28 23:53 | full descriptor check off | | 12-16 | | submitting thread 66 ms |
| 11-29 00:03-00:23 | DLSS silently off (settings file) | | 13-16.7 | | black flashing textures, GPU ~98% |
| 11-29 03:43 | DLSS back on | 19-22.6 | 12.9 median | | frame gen "ready but off" |
| 11-29 03:48 | `-NoFrameGenReady` | | 15.8 median (11.4-17.5) | | |
| 11-29 03:51 | Series S profile | 19.2 median | 16.8 median | | about 1 fps over Series X |
| 11-29 04:02 | + `VICTORY_RUNS_WIDE` | 16.5 | 17.2 median | | |
| 11-29 06:03 | in-place constants | 13.5 | 14.5 | | GPU waits 40 ms |
| 11-29 07:20 | constants by spans | 19.0 | 17.5 | 10.2 | open world measured properly here |
| 11-29 14:12 | guard batch + 4 KiB guards | 17.0 | 12.9 (open water) | | |
| 11-29 14:23 | guard batch + hot blocks | 19.5 | 13.4 (open water) | | kept |
| 11-29 14:56 | eleven upstream ports | 5-10 in a cutscene | | | reverted |
| 11-29 15:59 | Series X, WC_BAR read-only | 17.1 | | | no visible change |

---

## 4. The bottleneck in detail

### 4.1 It's the CPU, on one thread

In every scene measured after the first day's fixes, the GPU was partly idle and the submitting
thread was busy for nearly the whole frame. Example, heavy scene, 11-29 07:28:

- Submitting thread: **69.7 ms** a frame in its submissions.
  - write-watch asking 8.7 ms
  - title bytes put in under flights' writes 1.3 ms
  - lists' steps 52.1 ms, of which refreshes 31.1 ms (37 flushes of 7,304 refreshes; 5,949 known to copy nothing; 3,127 run on several threads) and copies and fills 6.5 ms
  - copies in the card's memory 6.1 ms
- GPU: about 43% busy by the layer's count; idle 73.6 ms of the frame behind the submitting thread.

Indoors (busy band) the same thread took about 43-46 ms against a 53-58 ms frame.

### 4.2 Where the copying comes from

Counters added during this work split refresh traffic by the memory type the title asked for:

| Scene | Write-combined | Coherent | Graphics, mapped by physical page | of which the constants heap | Copied back |
| --- | --- | --- | --- | --- | --- |
| Busy, 06:55 | 11.8 MB (719 pages, 277 whole) | 0.3 MB | 21.5 MB (361 pages, all whole) | 10.9 MB (176 pages) | 0.9 MB |
| Heavy, 07:28 | 13.4 MB (785 pages, 307 whole) | 0.6 MB | 91.9 MB (1,545 pages, all whole) | 23.0 MB (369 pages) | about 1 MB |

The physically mapped graphics memory is the bulk, and **every page of it is copied whole**, because
only the guards see writes to it and they work in 64 KiB blocks. The constants heap is a single
174 MB region of that memory.

### 4.3 What guarding costs

Measured with the guard counters (open water, 11-29 14:18):

- 765 `VirtualProtect` calls a frame, 18.9 ms in total across threads, **about 23-25 us each**.
- Windows serialises protection changes, so more threads don't make them cheaper.
- A guard cycle on a block (protect, take the fault, open it) costs on the order of 45 us or more. A
  plain copy of a 64 KiB block at this machine's copy speed costs roughly 6-10 us.
- **So for a block the title rewrites every frame, watching it costs more than copying it.** That's
  why leaving hot blocks open (`VICTORY_GUARD_HOT`) helped and finer 4 KiB guards hurt.

### 4.4 Locks

Before `VICTORY_GUARD_BATCH`, threads waited on the guards' lock for 72-82 ms a frame in total (about
204 exclusive waits costing 89 ms and 197 shared waits costing 62 ms in one sample). Most exclusive
takers were range openings for the layer's own and DirectStorage writes into title memory. Taking
those shared, with per-block claims in ascending order, cut the total to about 10 ms.

### 4.5 What doesn't matter here

- **Pixels.** DLSS Performance (half the pixels of Quality) changed nothing measurable while the CPU
  was the limit.
- **Texture streaming.** The texture pass on the loading screen was mostly idle, but that was because
  there was little to do: of 20,123 queued slots, 18,996 were already uploaded and waiting for a
  recheck. The "waiting" figure in the frame line is the queue total, not a backlog.
- **List translation.** About 150-210 ms of CPU a frame across four worker threads, but the
  submitting thread rarely waited for it (0-21 ms, mostly 0).

---

## 5. What the GDK documentation says

The Xbox GDK (GDKX) headers and documentation were used as reference only (nothing copied into this
repository). These are the points that bear on emulating the console's memory on a PC, in our own
words.

### 5.1 Memory types

The console has one physical memory shared by CPU and GPU, but pages carry different cache
behaviour:

- **Write-combined memory ("garlic").** The CPU writes it through write-combining buffers; the GPU
  reads it without keeping coherent with CPU caches. Reading it from the CPU is slow **on the console
  too**, and the documentation discourages CPU reads of it (for example the write pointer the
  descriptor helpers return is write-combined and not meant to be read). Titles therefore already
  avoid reading their garlic memory back on the CPU.
- **Coherent cacheable memory ("onion").** CPU-cached and coherent with the GPU at a cost.
- **Cacheable, GPU non-coherent**, and types that are **CPU read-only with GPU read-write**, or **GPU
  read-only**. The documentation lists all three combinations of CPU read-write and GPU access.
- **Uncached graphics memory.** A dedicated page flag (`PAGE_GRAPHICS_NOCACHE`, which the GDK header
  defines itself because the Windows headers don't carry it yet). Fence writeback and command buffer
  memory use it.

The memory allocation header (`xmem.h`) also carries the allocation attributes: CPU or graphics
memory, a 32-bit-address graphics variant, tool memory, mappable memory, 2 MiB alignment, and
bandwidth classes (standard or GPU-optimal, required or preferred), plus address-width limits from 40
to 46 bits. Graphics pages are 64 KiB.

**What this meant for the work:** a D3D12 GPU upload heap (CPU-writable card memory, enabled by
Resizable BAR) has the same profile as garlic: the CPU writes it, the GPU reads it fast, CPU reads are
painfully slow. So garlic allocations are the right candidates for it, and the title was already
written not to read them. The catch (section 6) is that most of our traffic isn't garlic the title
allocated normally; it's physically mapped graphics memory at addresses the title chooses.

### 5.2 Coherency and flushes

- Before the CPU reads anything the GPU wrote, the console requires an explicit GPU cache writeback
  (`GL2_WRITEBACK` in the sync flags). Signal and bottom-of-pipe sync calls can carry that flag, and
  can carry a base address and size.
- Map and unmap do no cache maintenance on the console; the title manages coherency with fences.
- The frame pacing settings bound how far the CPU may run ahead of the GPU.

**What this meant:** in principle the layer could copy GPU results back only when the title asks for
a writeback, and only the named range. A counter added for this found **no** such flushes in play
(either the title doesn't use those calls on these paths, or the hooks miss them), so the idea was
dropped. The flags are currently ignored by the layer's queue code.

### 5.3 Write tracking

- The documentation gives no reason for tracking at 64 KiB other than graphics pages being 64 KiB. On
  the CPU side, 4 KiB tracking is allowed; the choice is purely an engineering trade-off (and on this
  title it lost, section 7).
- Cache-line write-back instructions (`CLWB`) were considered as a write signal: the guards found
  about 155 blocks a frame that were written but never written back with `CLWB`, so `CLWB` alone can't
  replace the guards.

### 5.4 Constants and descriptors

- Constant buffers are 16-byte aligned and densely packed.
- On the original Xbox One driver, GPU-visible descriptor heaps had a second, CPU-cached read-only
  alias; on the current GDK that alias is gone, descriptor heaps are plain write-combined memory.
- The descriptor write-pointer helper is an inline header function, so there is no call to hook to
  learn about descriptor writes; the layer instead patches the title's record stores (found by
  instruction shape, no bytes copied) or compares heap pages.

### 5.5 Packed graphics pipelines

`DeserializeGraphicsPipelineStateX` builds a pipeline from a packed description. From the GDK header
(read only): the description is 0x108 bytes and holds the root signature, a register packet of 0x200
bytes with its metadata, then seven shader stage entries in the order PS, VS, GS, ES, HS, LS, FS. This
title fills PS and VS, or PS and GS. The pipeline state that a host pipeline needs (blend, depth,
render-target formats, topology) is only present as GFX10 hardware register values in that packet,
and the per-stage metadata is not the shader container format the translator reads. No fork decodes
it yet; one returns "not implemented", as this layer does.

Measured in play: 16,384 calls, in four main packet shapes (6,500 of 0x18c and 4,976 of 0x184 with
PS and VS; 1,083 of 0x1d8 and 609 of 0x1d0 with PS and GS). In a diner cutscene this dropped 680-2,700
draws a frame, often more than were drawn. Compute pipelines have their own deserialize path, which
exists but stays off: the title falls back to creating compute pipelines normally when it fails, and
building from pieces would lose the title's own shader digest that other code matches on.

### 5.6 What the GDK doesn't give us

- No rule that lets the layer skip refreshes outright.
- No call that reports exactly which ranges the title changed.
- The command-list submission flags only control console-side stalls.
- Memory prefetch calls are hints.

---

## 6. Resizable BAR

**Checking it.** `nvidia-smi -q -d MEMORY` shows the CPU-visible window as "BAR1 Memory Usage, Total".
At the start it was **256 MiB**: ReBAR off. On this board it's enabled in the BIOS under Advanced, PCI
Subsystem Settings: Above 4G Decoding and Re-Size BAR Support on, with CSM off (Windows was already
booting UEFI). Afterwards BAR1 showed **32,768 MiB**, so the card supports it (NVIDIA's data sheet
doesn't say either way).

**Why it was wanted.** With ReBAR, D3D12 can give CPU-writable memory that lives on the card (GPU
upload heaps). If title memory the CPU writes and the GPU reads could live there, there'd be nothing
to copy.

**What it actually bought:**

- On its own: nothing. The layer has to use it.
- The constants heap can't be moved there. The title maps it by physical page at addresses it picks,
  and a GPU upload heap's CPU address comes from the driver. You would still copy into it, and the GPU
  writes into that heap (skinning), which would need CPU reads of write-combined card memory (measured
  elsewhere at 10-32 MB/s).
- Write-combined *buffers* can go there: the layer gets to choose the address for those. With a
  ported fix (section 7) the layer placed 3,000 buffers (22.7 MB) in card memory, but only about
  1.7 MB a frame of writes went to them. No visible change.

**Another fork's synthetic measurements** (a benchmark project on an RTX 5080) confirm the in-place
wall: the GPU reading a big heap from system memory over PCIe added about 160 ms of GPU time while
saving about 19 ms of CPU.

---

## 7. Every experiment

Each: the idea, the switch, what was measured, the verdict. "Kept" means on in the everyday command.

### Memory, guards and refreshes

| Idea | Switch | Measured | Verdict |
| --- | --- | --- | --- |
| Guards under a shared lock with per-block claims (port from Project Neptune) | `VICTORY_PORT_GUARD` | Open world: guards' lock waits 358 to 29 ms; submitting thread 94 to 67 ms; frames 100-160 to 80-96 ms | **Kept**, the biggest single win |
| Open ranges with the guards' lock shared | `VICTORY_GUARD_BATCH` | Guard-lock waits 72-82 to about 10 ms a frame (all threads) | **Kept** |
| Leave constantly rewritten blocks open | `VICTORY_GUARD_HOT=50` | Protection calls 765 to 547 a frame (18.9 to 12.6 ms); +10 MB copied; open water 12.9 to 13.4 fps | **Kept** |
| Big refreshes split across a copier pool | `VICTORY_REFRESH_WIDE` | Only refreshes of 128 KiB and up gain; most refreshes are 1-2 pages | Kept, small |
| Changed runs found 8 bytes at a time | `VICTORY_RUNS_WIDE` | Identical output; est. 0.5-1.5 ms | Kept (on by default) |
| One lock per refresh instead of two (port of upstream 0174844a) | none | Behaviour-identical | Kept (always on) |
| 4 KiB guard steps (idea from a private collaboration's PR) | `VICTORY_GUARD_4K` | Only 47 blocks a frame closed in steps (3.1 MB to 0.5 MB); about 6 faults per block; step opens and closes cost about 8 ms | **Off**, a loss |
| Compare pages before refreshing them | `VICTORY_GUARD_PAGE_COMPARE` | 8.4 of 10.8 MB found unchanged; refreshes 13.6 to 18.1 ms on the submitting thread | **Off**, a wash |
| Constants copied by referenced spans | `VICTORY_CONSTANTS_SPANS` | 26.9 to 21.0 MB, but 5.9 ms extra; root constant buffers are declared 64 KiB so blocks stay whole | **Off**, a loss |
| Constants heap read in place by the GPU | `VICTORY_INPLACE_CONSTANTS` | Submitting thread 44 to 34 ms, but it waits 40-46 ms for the GPU; 14.5-14.8 fps against 17.2 | **Off**, a loss |
| Write-combined buffers in ReBAR card memory (fix from crbns/victory-tapin) | `VICTORY_WC_BAR`, `_READONLY` | 1.67 MB a frame written directly; no flicker | Off, too little traffic |
| Asking holds only its pages (from crbns/victory-tapin) | `VICTORY_ASK_HOLD_PAGES` | 30 askings, 195 ranges a frame; no visible change | Off |
| Fault path without asking Windows (from whiteh4cker-tr/VIctory_sm86) | `VICTORY_FAULT_DONE_BIT` | Only applies without the Neptune guard port | Off |
| Journal split into 64 locked parts (port from cool_fox) | `VICTORY_PORT_JOURNAL` | Crashed once 58 s in (null write at a cutscene) | **Off** |
| Non-blocking residency | `VICTORY_RESIDENT_ASYNC` | Textures fine; buffers still waited up to 1.6 s | Off |
| Small constant fills skip waiting for flights | `VICTORY_FILL_TITLE` | Waiting for flights 20.8 to 0.2 ms a frame | **Kept** |

### Descriptors

| Idea | Switch | Measured | Verdict |
| --- | --- | --- | --- |
| Title's descriptor stores patched to report their slots (port from Project Neptune) | `VICTORY_PORT_DESCRIPTORS` | 6 of 6 stores patched | **Kept** |
| Its full safety check | `_CHECK=all`, `_EVERY=1` | About 900,000 slots read a frame, 31-40 ms | **Off**: submitting thread 94 to 66 ms, no visual cost |
| Table-copy hooks | `VICTORY_PORT_COPIES` | Refused to patch (a branch into the stores) | Off |
| Landings compared once at the next round | `VICTORY_PORT_LANDED_EXACT` | 3.5 million slot marks a frame avoided; "taking" 14.2 to 1.1 ms; descriptor work 28 to 11.6 ms | **Kept** (on by default) |
| Wait for dynamic slots instead of dropping draws | `VICTORY_DYNAMIC_WAIT`, `_MS=30` | Water freeze (735 ms frames) gone; 0 drops | **Kept** |

### Presentation and pipelines

| Idea | Switch | Measured | Verdict |
| --- | --- | --- | --- |
| Frame generation fully off, not "ready" | `-NoFrameGenReady` | Busy median 12.9 to 15.8 fps; present waits 17.2 to 14.1 ms | **Kept** |
| DLSS Performance | `-Dlss performance` | No gain while CPU-bound | Quality kept |
| Short pipeline wait | `VICTORY_PIPELINE_WAIT_MS=16` | Missing pipelines pop in instead of stalling a frame up to 500 ms | **Kept** |
| Full pipeline warm after a translator change | `victory.exe warm` | 80,735 pipelines in about 50 minutes; menu back to 700+ fps | Required |

### Imported from upstream

Eleven upstream commits (branch `upstream-ports` in the working repository) were ported together:
sifting refreshes that copy nothing on all threads, root binding shortcuts, moving passes off the
submitting thread, and two defaults: title buffers of 1 MiB and up kept in card memory on 16 GB
cards, and non-temporal stores for big snapshot copies. In a cutscene: copying back went from about
20 to 55-92 ms a frame, snapshots from 0 to 31 ms, and fps from 20 to 5-10. Most likely the 1 MiB
rule (the title reads those buffers back, now across PCIe) and the snapshot copier. All reverted.

---

## 8. Correctness problems found

**Black flashing textures.** Traced to the F1 menu's saved settings file (section 9), which had turned
DLSS off; the title's own upscaler on the Series X profile only handles Series S sizes. Three code
changes were wrongly blamed and bisected first.

**Boot crash 3 seconds in.** Two runs in a row hit the same breakpoint in the patched game image at
frame 0. The only files changed since the last good boot were the pipeline library and its two lists,
saved on exit. Moving them aside fixed it.

**Rainbow or pixelated skin.** Appeared in some runs and not others on faces and arms. Decoding was
ruled out (BCPack and texture layout checks matched the GDK's own libraries on every sample).
Upstream's face fixes (shared memory for the face programs, the heads' blend-shape map, dispatches
waiting for their compute pipeline) are merged.

**Crash with the journal split.** A null write in the title 58 seconds in, at a cutscene load, with
`VICTORY_PORT_JOURNAL` on; consistent with a lost write. The port stays off.

**Missing draws.** Section 5.5: 16,384 packed pipelines can't be built, so their draws are dropped.
The black phone screen in the diner cutscene is the visible case: its video (a looping 720x1280 Bink
movie) decodes fine, about 140 frames of it reach the GPU every second, but the draws that show it
are dropped. 256 sample descriptions were captured locally with `VICTORY_DESERIALIZE_DUMP` for
decoding; they are game data and stay out of the repository.

**Crash upload.** On a crash the title tries to upload its minidump to its crash service; the
layer's network block stops it, as it should.

---

## 9. Operational traps

**The driver's pipeline cache is keyed by the exe's path.** A full warm with one exe path did nothing
for a build run from another path: building 100 pipelines took 4 s from the warmed path and 17 s from
the other (p90 36 ms against 920 ms), and copying the second build over the warmed path brought it to
4 s for 200. The visible symptom was stutter when turning around. Keep one deploy path.

**The F1 menu's settings file overrides the command line.** `victory-settings.txt` beside the
launcher is applied over the switches at every start: a saved `VICTORY_MENU_DLSS=off` beat `-Dlss` on
the command line for a whole evening, and later a saved `VICTORY_MENU_DLSS=quality` stopped a
`-Dlss performance` test from applying. Keep that file empty of DLSS and frame generation lines.

**A saved pipeline library can stop the game booting** (section 8). Keep a copy of the cache folder
before experiments, or move the three files aside when boots start failing.

**Warm after translator changes, and warm everything.** `warm --used` covers only what earlier runs
drew; after a translator change the game re-translated about 860 pipelines on the menu and dropped to
20 fps there. A full `warm` built 80,735 in about 50 minutes.

**Give the CPU back when warming beside a game.** Warming and building at Idle priority still slowed
another game badly; stopping the warm (it resumes where it stopped) and pinning the build to four
E-cores fixed it.

**Compare at equal draw counts**, and read the first log line for the switches before comparing.

---

## 10. Other forks

| Fork | What it offered | What happened here |
| --- | --- | --- |
| trustno1-coder/VIctory-NVIDIA (upstream) | The base. Merged on 11-28 (d4b5d517). By 11-29 it was over a thousand commits ahead after merging many pull requests. | Merged once; later ports of eleven speed commits hurt this PC and were reverted. |
| Project Neptune VI (GPL) | Renderer ports: shared-lock guards, descriptor store patches and table-copy hooks, dynamic slot waits | Guard and descriptor ports kept; table-copy hooks refused to patch safely. |
| cool_fox / CGBJ (GPL mirrors) | Journal lock split, texture guard notes | Journal split crashed; off. |
| VIctory-Hydra | A "max FPS" preset | Mostly level-of-detail and culling cuts measured on a GPU-bound PC, and patch sites verified with bytes from the game's executable (not allowed here). Nothing taken. |
| A private collaboration's fork | 4 KiB write steps, journal, sweep, trim, scheduling changes | Most were already covered; 4 KiB steps lost here; scheduling priority ported, off. |
| crbns/victory-tapin | ReBAR for write-combined buffers (with a flicker fix), page-scoped asking, a decommit fix | All ported; the decommit fix is on; the rest off pending more data. |
| whiteh4cker-tr/VIctory_sm86 | Fault path without asking Windows; a port of foxhound's lock and allocation cuts (partly reverted there for a black sky) | Fault path ported, off; the lock cuts not taken. |
| zexulz/zexulz-port | P-core placement, native build, preload | Native LTO build adopted; the title's own thread pins measured slower elsewhere and weren't taken. |
| POMXARK/victory-city-bench | Synthetic benchmarks of in-place memory, upload heaps, guards | Used as a cross-check: confirms the PCIe wall for in-place memory. |

---

## 11. Numbers reference

| Quantity | Value |
| --- | --- |
| `VirtualProtect` per call | about 23-25 us |
| Protection calls per frame (open water) | 550-1,100 |
| Title memory refreshed per frame | 30-50 MB busy, up to about 100 MB heavy |
| Physically mapped graphics memory copied whole | 21-92 MB a frame |
| Constants heap | one 174 MB region, 11-23 MB refreshed a frame |
| Write-combined buffers placed in ReBAR memory | 3,000 buffers, 22.7 MB; 1.67 MB written a frame |
| Guard-lock waits before and after `GUARD_BATCH` | 72-82 ms, about 10 ms (all threads) |
| Descriptor work before and after `PORT_LANDED_EXACT` | 28 ms, 11.6 ms |
| Waiting for flights before and after `FILL_TITLE` | 20.8 ms, 0.2 ms |
| Packed graphics pipelines not built | 16,384 calls |
| Full pipeline warm | 80,735 pipelines, about 50 minutes |
| Pipeline build from a cold driver cache | p90 about 920 ms (36 ms warm) |
| BAR1 before and after enabling ReBAR | 256 MiB, 32,768 MiB |

---

## 12. Open questions

1. **A cheaper way to see writes to physically mapped memory.** Page protection costs about 23 us a
   call; the title rewrites most of each 64 KiB block it touches. Options: smarter hot-block windows,
   fewer protection changes per frame, or accepting whole copies for blocks proven hot.
2. **Decoding the packed graphics pipelines.** The four main packet shapes cover most calls; the
   register packet holds blend, depth, formats and topology as GFX10 registers. A wrong format risks
   device removal, so anything not decoded with confidence must still be refused.
3. **Whether more title memory can live in ReBAR card memory.** Only memory whose address the layer
   chooses can, and only if nothing reads it back on the CPU.
4. **What upstream's newer submit-path work does on a CPU like this one.** Taken one commit at a time,
   with a game run after each.
