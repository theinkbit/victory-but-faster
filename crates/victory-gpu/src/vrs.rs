//! The title's shading rates on the host (`VICTORY_VRS=1`, off by default).
//!
//! The console list's `ID3D12GraphicsCommandList5` part has three methods:
//! `RSSetShadingRate(rate, combiners)`, `RSSetShadingRateImage(image)` and
//! the console's `RSSetShadingRateX(settings)` (slots 124 to 126 of the
//! older table, 126 to 128 of the newer). The rate and combiner values are
//! D3D12's on both sides (1x1 0, 1x2 1, 2x1 4, 2x2 5, 2x4 6, 4x2 9, 4x4 10;
//! pass-through, override, min, max, sum 0 to 4; d3d12_xs.h).
//!
//! - `RSSetShadingRate` is kept in the title list's draw state and given to
//!   the host list (`ID3D12GraphicsCommandList5::RSSetShadingRate`) before
//!   the next draw that would run at another rate than the list has. A
//!   list begins and is reset at 1x1 with pass-through combiners on both
//!   sides; the state is per recording ([`crate::draw::State::reset`]) and
//!   a host list that continues one after a cut or after work of ours is
//!   told again by the next draw ([`unknown`]). Setting a pipeline changes
//!   nothing, as on the console.
//! - `RSSetShadingRateImage` is counted and left out: no screen-space image
//!   is bound, which D3D12 takes for 1x1. Whatever the combiner, the result
//!   is then the base rate or finer than the console's, never coarser.
//! - `RSSetShadingRateX` programs the console's rate registers directly:
//!   combiners of the vertex, primitive, HTile and sample-iteration rates,
//!   pixel centre offsets, the HTile and CMask hint encodings. None maps onto
//!   D3D12's two combiners and base rate, so it is counted by type; its
//!   combiner settings replace the rate `RSSetShadingRate` set (they write
//!   the same registers), so after one the list's draws run at 1x1 here.
//!
//! What runs coarse: D3D12 runs a pixel shader that exports depth or
//! stencil, or runs per sample, at the fine rate whatever the rate set
//! (the VRS specification; the host has tier 2, where coverage input and
//! output work with coarse shading too). Draws whose shaders can store to
//! memory run at 1x1 here: a translated shader may store per pixel where
//! the console's output merger broadcast a coarse pixel's colour. Draws of
//! ours on the title's lists (`crate::host` depth planes, external work)
//! run at 1x1 ([`fine`]).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use crate::host::HostList;

/// The host list's rate is not known (work of ours or another library's ran
/// on it): the next draw sets it.
const UNKNOWN: u32 = u32::MAX;

/// What is counted for the frame line ([`line`]).
#[derive(Clone, Copy)]
enum C {
    Calls,
    Invalid,
    Images,
    XCombiners,
    XCentres,
    XHtile,
    XCmask,
    XOther,
    HostSets,
    Coarse,
    Stores,
}
const COUNTERS: usize = C::Stores as usize + 1;
static COUNTS: [AtomicU64; COUNTERS] = [const { AtomicU64::new(0) }; COUNTERS];
/// `RSSetShadingRate` calls by base rate (0 to 10) and by the combiner on
/// the second side (the image's, 0 to 4).
static RATES: [AtomicU64; 11] = [const { AtomicU64::new(0) }; 11];
static IMAGE_COMBINERS: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];

fn add(c: C) {
    COUNTS[c as usize].fetch_add(1, Relaxed);
}

/// Whether the title's rates are given to the host: asked for, and the host
/// has variable rate shading (tier 1 or 2; logged once).
pub(crate) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        if !std::env::var_os("VICTORY_VRS").is_some_and(|v| v == "1") {
            return false;
        }
        let (tier, more) = support();
        tracing::info!(tier, more, "the title's shading rates are given to the host (VICTORY_VRS=1)");
        tier > 0
    })
}

/// The host's tier and whether it has the 2x4, 4x2 and 4x4 rates.
fn support() -> (i32, bool) {
    static SUPPORT: OnceLock<(i32, bool)> = OnceLock::new();
    *SUPPORT.get_or_init(|| {
        let Some(host) = crate::host::host() else {
            return (0, false);
        };
        let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS6::default();
        // SAFETY: writes `options` of the given size.
        let ok = unsafe {
            host.device
                .CheckFeatureSupport(
                    D3D12_FEATURE_D3D12_OPTIONS6,
                    (&raw mut options).cast(),
                    size_of_val(&options) as u32,
                )
                .is_ok()
        };
        if !ok {
            return (0, false);
        }
        (options.VariableShadingRateTier.0, options.AdditionalShadingRatesSupported.as_bool())
    })
}

/// The title's `RSSetShadingRate`: the rate and combiners as the draw state
/// keeps them (bits 0-3 the rate, 4-7 and 8-11 the combiners; 0 is the
/// default). A rate or combiner D3D12 does not name is taken for 1x1 or
/// pass-through.
pub(crate) fn title_rate(rate: u32, combiners: Option<[u32; 2]>) -> u32 {
    add(C::Calls);
    let rate = match rate {
        0 | 1 | 4 | 5 | 6 | 9 | 10 => rate,
        _ => {
            add(C::Invalid);
            0
        }
    };
    RATES[rate as usize].fetch_add(1, Relaxed);
    let [first, second] = combiners.unwrap_or([0; 2]).map(|c| if c <= 4 { c } else { 0 });
    IMAGE_COMBINERS[second as usize].fetch_add(1, Relaxed);
    rate | first << 4 | second << 8
}

/// The title's `RSSetShadingRateImage`: counted only.
pub(crate) fn image() {
    add(C::Images);
}

/// The title's `RSSetShadingRateX` of the settings type `kind` (null: none):
/// true if the list's rate goes back to the default (combiner settings).
pub(crate) fn settings(kind: Option<u32>) -> bool {
    let c = match kind {
        Some(0) => C::XCombiners,
        Some(1) => C::XCentres,
        Some(2) => C::XHtile,
        Some(3) => C::XCmask,
        _ => C::XOther,
    };
    add(c);
    kind == Some(0)
}

/// Gives `list` the rate `word` ([`title_rate`]) if it has another one.
fn set(list: &HostList, word: u32) {
    if list.shading.load(Relaxed) == word {
        return;
    }
    let Ok(l5) = list.list.cast::<ID3D12GraphicsCommandList5>() else {
        return;
    };
    let (tier, more) = support();
    let mut rate = word & 0xf;
    if !more && matches!(rate, 6 | 9 | 10) {
        // 2x4, 4x2 and 4x4 are a cap the console does not have either.
        rate = 5;
    }
    let combiners = [(word >> 4) & 0xf, (word >> 8) & 0xf].map(|c| D3D12_SHADING_RATE_COMBINER(c as i32));
    // Tier 1 has no combiners.
    let combiners = (tier >= 2).then_some(&combiners);
    // SAFETY: an open list on a device with variable rate shading; valid
    // rate and combiner values.
    unsafe { l5.RSSetShadingRate(D3D12_SHADING_RATE(rate as i32), combiners.map(|c| c.as_ptr())) };
    list.shading.store(word, Relaxed);
    add(C::HostSets);
}

/// Before a draw of the title's with the pipeline `p`: the list gets the
/// rate the title set (`word`), or 1x1 if the draw's shaders can store to
/// memory.
pub(crate) fn draw(list: &HostList, word: u32, p: &crate::pipeline::host::HostPipeline) {
    if !on() {
        return;
    }
    let coarse = word & 0xf != 0;
    let stores = coarse && p.stages.iter().any(|s| s.translated().stores);
    if stores {
        add(C::Stores);
        set(list, 0);
        return;
    }
    if coarse {
        add(C::Coarse);
    }
    set(list, word);
}

/// Before a draw of ours on a title's list: at 1x1.
pub(crate) fn fine(list: &HostList) {
    if on() {
        set(list, 0);
    }
}

/// The list's rate is not known any more (work recorded by others, a list
/// that continues another): the next draw sets it.
pub(crate) fn unknown(list: &HostList) {
    if on() {
        list.shading.store(UNKNOWN, Relaxed);
    }
}

/// For the frame-rate line.
pub(crate) fn line(frames: f64) {
    let s: Vec<f64> = COUNTS.iter().map(|c| c.swap(0, Relaxed) as f64 / frames).collect();
    let rates: Vec<f64> = RATES.iter().map(|c| c.swap(0, Relaxed) as f64 / frames).collect();
    let images: Vec<f64> = IMAGE_COMBINERS.iter().map(|c| c.swap(0, Relaxed) as f64 / frames).collect();
    let x = s[C::XCombiners as usize] + s[C::XCentres as usize] + s[C::XHtile as usize] + s[C::XCmask as usize] + s[C::XOther as usize];
    if s[C::Calls as usize] + s[C::Images as usize] + x == 0.0 {
        return;
    }
    let g = |c: C| s[c as usize];
    tracing::info!(
        "shading rates per frame (VICTORY_VRS={}): {:.1} RSSetShadingRate ({:.1} invalid; by rate 1x1 {:.1} 1x2 {:.1} 2x1 {:.1} \
         2x2 {:.1} 2x4 {:.1} 4x2 {:.1} 4x4 {:.1}; image combiner pass {:.1} override {:.1} min {:.1} max {:.1} sum {:.1}), {:.1} \
         RSSetShadingRateImage left out, \
         {:.1} RSSetShadingRateX left out ({:.1} combiners, {:.1} centres, {:.1} HTile, {:.1} CMask, {:.1} other); host \
         {:.1} rates set, {:.1} draws coarse, {:.1} draws at 1x1 for their stores",
        u8::from(on()),
        g(C::Calls),
        g(C::Invalid),
        rates[0],
        rates[1],
        rates[4],
        rates[5],
        rates[6],
        rates[9],
        rates[10],
        images[0],
        images[1],
        images[2],
        images[3],
        images[4],
        g(C::Images),
        x,
        g(C::XCombiners),
        g(C::XCentres),
        g(C::XHtile),
        g(C::XCmask),
        g(C::XOther),
        g(C::HostSets),
        g(C::Coarse),
        g(C::Stores),
    );
}
