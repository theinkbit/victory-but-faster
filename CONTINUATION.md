# Continuation notes

Where the performance work stood on 2026-11-29, what was measured, what was tried and what to do
next. Read [README.md](README.md) first for the build, the launch command and the traps, and
[FINDINGS.md](FINDINGS.md) for the full detail.

Branch names below (`ham-up2`, `upstream-ports`) refer to the working repository
`theinkbit/victory-ham`, which keeps the full history. This repository's `main` is the same code as
`ham-up2` at the time of the snapshot.

## Where it stands

- **Speed on this PC** (i5-13500, RTX 4000 SFF Ada, Series S profile, DLSS Quality):
  - about 17-20 fps indoors and in cutscenes;
  - about 13 fps in the open world and open water;
  - the morning before this work, the same spots ran 9-13 fps indoors and 7-10 fps in the open world.
- **The limit is the CPU.** The submitting thread spends about 45 ms a frame indoors and about
  60-70 ms in the open world. The GPU is often idle, waiting on it.
- **Where that thread's time goes** in the open world:
  - refreshing title memory into host copies, about 26 ms;
  - list steps, about 42 ms in total (including the refreshes);
  - write-watch asking, about 8 ms;
  - copies in card memory, about 6 ms.
- **The bulk of the copying** is physically mapped graphics memory: 20-90 MB a frame, copied as
  whole 64 KiB blocks found by the page-protection guards. Each `VirtualProtect` costs about 23 us,
  and there are 550-1,100 a frame. A full guard cycle on a block costs more than copying the block.
- **Known open problems:**
  - `DeserializeGraphicsPipelineStateX` isn't implemented: 16,384 calls, so their draws are dropped
    (missing objects in cutscenes, and the black phone screen). 256 sample descriptions were dumped
    locally with `VICTORY_DESERIALIZE_DUMP`; they are game data and must stay out of the repository.
  - Rainbow or pixelated skin appeared in some runs and not others; it was traced towards compute
    pipelines that weren't ready in time, and upstream's face fixes are merged.

## What's in `ham-up2`, and the switches

On in the everyday command (see README.md):

| Switch | What it does |
| --- | --- |
| `VICTORY_PORT_GUARD` | Guards under a shared lock with per-block claims (from Project Neptune). The biggest open-world win. |
| `VICTORY_PORT_DESCRIPTORS` | The title's descriptor stores patched (found by instruction shape) to report their slots. Its full check (`_CHECK=all`, `_EVERY=1`) cost about 30 ms a frame and is off. |
| `VICTORY_DYNAMIC_WAIT`, `_MS=30` | Waits for dynamic descriptor slots instead of dropping draws (fixed the water freeze). |
| `VICTORY_FILL_TITLE` | Small constant fills don't wait for every flight. Removed about 21 ms of waiting. |
| `VICTORY_GUARD_BATCH` | Ranges opened with the guard lock shared. Guard-lock waits went from 72-82 ms to about 10 ms a frame (all threads). |
| `VICTORY_GUARD_HOT=50` | Blocks rewritten constantly stay open and are copied whole instead of guarded. About 30% fewer protection calls. |
| `VICTORY_REFRESH_WIDE` | Big refreshes copied in 64 KiB parts across a copier pool. A small gain. |

Always on (no switch): `VICTORY_PORT_LANDED_EXACT` (landings compared once at the next round, not
marked slot by slot), the shadow copy lock cut (port of upstream 0174844a), memory-class and guard
counters, and decommitted or released title memory noted as written (port of crbns/victory-tapin
3dba942c).

Built but off, because they lost or didn't help on this PC:

| Switch | Result |
| --- | --- |
| `VICTORY_GUARD_4K` | 4 KiB guard steps. The title writes about 6 steps per block, so faults cost more than they save. |
| `VICTORY_CONSTANTS_SPANS` | Constants copied by referenced spans. Root CBVs are declared 64 KiB, so it saved about 6 MB but cost about 6 ms. |
| `VICTORY_GUARD_PAGE_COMPARE` | Compare before copy. Saved GPU work, cost CPU on the limiting thread. |
| `VICTORY_INPLACE_CONSTANTS` | GPU reads the 174 MB constants heap over PCIe. CPU -10 ms, GPU +40 ms. A loss, also confirmed elsewhere on an RTX 5080. |
| `VICTORY_RESIDENT_ASYNC`, `VICTORY_PORT_COPIES`, `VICTORY_PORT_JOURNAL` | No gain, refused to patch, or crashed (journal: a null write at a cutscene). |
| `VICTORY_WC_BAR` (+ `_READONLY`) | Write-combined buffers in ReBAR memory (fix from crbns/victory-tapin 7343b3e6). Works, but only about 1.7 MB a frame qualifies. |
| `VICTORY_ASK_HOLD_PAGES`, `VICTORY_FAULT_DONE_BIT`, `VICTORY_MMCSS` | Ported; no measurable change yet. |

## Dead ends (don't repeat without a new idea)

- DLSS Performance: no help while the CPU is the limit.
- The eleven upstream speed commits on `upstream-ports`: "1 MiB+ title buffers on the card" and
  the non-temporal snapshot copier made copy-back go from about 20 to 55-92 ms.
- A loading-screen texture drain: the loading screen already loads; the "waiting" count is the
  queue's total, not a backlog.
- PalmVI's 4 KiB step watch, sweep and trim changes: equivalent already, or a clash with our guard
  state machine.
- Hybrid-CPU pins for the title's own threads (zexulz-port): measured slower on an i5-14400F.

## Next steps, most promising first

1. **Graphics pipeline deserialize.** It's correctness, not speed (more draws means somewhat fewer
   fps), but it brings back missing cutscene objects and the phone screen. The description layout
   is 0x108 bytes: root signature, a 0x200-byte GFX10 register packet, then seven stages (PS, VS, GS,
   ES, HS, LS, FS). Four packet shapes cover most calls. Decode with the local samples, never commit
   them.
2. **The guard cost itself.** Ideas: fewer `VirtualProtect` calls per frame (larger hot windows,
   tune `VICTORY_GUARD_HOT`), or a cheaper way to learn what the title wrote for the physically
   mapped graphics memory.
3. **ReBAR for more memory.** Only write-combined buffers fit today. The constants heap can't move,
   because the title picks its addresses (`XMemMapPhysicalPages`).
4. **Upstream.** `origin/main` is over a thousand commits ahead. Merging means many conflicts and a
   full re-warm; port single commits only after reading them, and test each one in game.

## Logs

Logs are in `%LOCALAPPDATA%\VIctory\logs\foxhound-*.log`. Useful lines: the per-second frame line
(fps, preparing, copies, draws), `preparing per frame, the submitting thread`, `copies by memory
class per frame`, `guards' protection calls per frame`, `the card's clock per frame`, and
`frame_times`. Compare runs at equal draw counts (light under 3,000, busy 3,000-6,000, heavy over
6,000), because scenes differ a lot.
