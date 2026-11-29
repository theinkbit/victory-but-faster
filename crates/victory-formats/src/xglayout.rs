//! A texture's layout in the shape the console's layout library
//! (`xg_xs.dll`) reports it: the whole texture, then per plane and per mip
//! sizes, offsets, pitches and mip tail positions, filled from a
//! [`Texture`]. `victory-hle`'s `xg` hands titles this description, and
//! `victory-gpu`'s layout check (`VICTORY_XG_CHECK`) compares it field by
//! field with the one the library itself fills ([`differences`]).

use crate::texture::{Dimension, Layout, Texture};

/// Mips a plane has room for.
pub const MIPS: usize = 15;

/// One mip (the title reads offsets 0x00, 0x08, 0x10 and 0x1c). The bank
/// rotation fields are not modelled here (left 0) and not compared.
#[repr(C)]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct MipOut {
    pub size: u64,
    pub offset: u64,
    pub slice_size: u64,
    pub pitch_texels: u32,
    pub pitch_bytes: u32,
    pub alignment: u32,
    /// Width, height in elements, depth or array size.
    pub padded: [u32; 3],
    pub elements: [u32; 2],
    pub texels: [u32; 2],
    pub depth_or_array: u32,
    pub samples: u32,
    pub swizzle: u32,
    pub bank_rotation: [u64; 2],
    pub slice_depth: u32,
    pub in_tail: u32,
    /// Where a tail mip starts in elements: x bits 0-10, y 11-21, z 22-31.
    pub tail_position: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct PlaneOut {
    /// 1 data, 5 luma, 6 chroma, 7 depth, 8 stencil; 2-4 and 9 are
    /// compression metadata (not made here).
    pub usage: u32,
    pub size: u64,
    pub slice_size: u64,
    pub offset: u64,
    pub alignment: u64,
    pub element_bytes: u32,
    pub standard_mips: u32,
    pub tail_mips: u32,
    pub mips: [MipOut; MIPS],
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct LayoutOut {
    pub size: u64,
    pub alignment: u64,
    pub mips: u32,
    pub planes: u32,
    pub plane: [PlaneOut; 4],
    /// The D3D12 dimension: 2 1D, 3 2D, 4 3D.
    pub dimension: u32,
}
const _: () = assert!(size_of::<MipOut>() == 0x70);
const _: () = assert!(size_of::<PlaneOut>() == 0x6c8);
const _: () = assert!(size_of::<LayoutOut>() == 0x1b40);

impl LayoutOut {
    pub fn zeroed() -> Box<LayoutOut> {
        // SAFETY: plain integers only; zero is valid for each.
        Box::new(unsafe { std::mem::zeroed() })
    }
}

/// Whether a plane of this usage holds texels (not compression metadata).
pub fn data_plane(usage: u32) -> bool {
    matches!(usage, 1 | 5..=8)
}

fn mip_out(l: &Layout, i: usize) -> MipOut {
    let m = &l.mips[i];
    let d = &l.desc;
    let bpe = u64::from(d.element_bytes);
    let three_d = d.dimension == Dimension::Tex3d;
    let array = d.depth.max(1);
    let mut out = MipOut {
        pitch_texels: m.pitch * d.block,
        pitch_bytes: m.pitch * d.element_bytes,
        padded: [m.pitch, m.rows, if three_d { m.depth_pitch } else { array }],
        elements: [m.width, m.height],
        texels: [(d.width >> i).max(1), (d.height >> i).max(1)],
        depth_or_array: if three_d { m.depth } else { array },
        samples: d.samples,
        slice_depth: l.block[2],
        ..MipOut::default()
    };
    let slice = u64::from(m.pitch) * u64::from(m.rows) * bpe;
    let depth = u64::from(if three_d { m.depth_pitch } else { 1 });
    match m.tail {
        None => {
            out.offset = m.offset;
            out.slice_size = slice * u64::from(d.samples);
            out.size = out.slice_size * depth;
            out.alignment = l.alignment as u32;
            out.swizzle = d.swizzle.0;
        }
        Some(t) => {
            // The library reports a tail mip in the texture's own mode and
            // gives its position in elements in every dimension.
            out.in_tail = 1;
            out.alignment = 256;
            out.swizzle = d.swizzle.0;
            out.tail_position = t.x | t.y << 11;
            if three_d {
                // A 3D tail mip (thin modes too) is placed by position, not
                // by offset, in a slice of the whole tail block.
                out.slice_size = l.alignment / u64::from(l.block[2]);
            } else {
                out.offset = u64::from(t.offset);
                out.slice_size = slice;
            }
            out.size = out.slice_size * depth;
        }
    }
    out
}

/// The description of `texture` (`depth_stencil`: the resource allows
/// depth, which names its first plane "depth" beside stencil or without
/// mips, as the library does).
pub fn describe(texture: &Texture, depth_stencil: bool) -> Box<LayoutOut> {
    let mut out = LayoutOut::zeroed();
    let first = &texture.planes[0].layout;
    let mips = first.mips.len() as u32;
    out.size = texture.size;
    out.alignment = texture.alignment;
    out.mips = mips;
    out.planes = texture.planes.len() as u32;
    out.dimension = match first.desc.dimension {
        Dimension::Tex1d => 2,
        Dimension::Tex2d => 3,
        Dimension::Tex3d => 4,
    };
    let depth = depth_stencil && (texture.planes.len() > 1 || mips == 1);
    for (plane, p) in out.plane.iter_mut().zip(&texture.planes) {
        let l = &p.layout;
        plane.usage = match (p.stencil, depth) {
            (true, _) => 8,
            (false, true) => 7,
            (false, false) => 1,
        };
        plane.size = l.size;
        plane.slice_size = l.slice_size;
        plane.offset = p.offset;
        plane.alignment = l.alignment;
        plane.element_bytes = l.desc.element_bytes;
        plane.standard_mips = l.first_tail_mip;
        plane.tail_mips = mips - l.first_tail_mip;
        for (i, mip) in plane.mips.iter_mut().take(l.mips.len()).enumerate() {
            *mip = mip_out(l, i);
        }
    }
    out
}

/// What the library fills that `ours` leaves out on purpose: compression
/// metadata planes (`Texture` makes data planes only).
pub fn metadata_planes(theirs: &LayoutOut) -> usize {
    let n = (theirs.planes as usize).min(4);
    theirs.plane[..n]
        .iter()
        .filter(|p| !data_plane(p.usage))
        .count()
}

/// Every field where `ours` and `theirs` (the library's) disagree, as
/// `"<where> <field>: ours <value>, xg <value>"`. Data planes are matched
/// in order; the whole texture's size and alignment are compared only when
/// the library adds no metadata planes (they grow both). Bank rotation is
/// not compared.
pub fn differences(ours: &LayoutOut, theirs: &LayoutOut) -> Vec<String> {
    let mut out = vec![];
    let mut check = |at: &str, field: &str, a: u64, b: u64| {
        if a != b {
            out.push(format!("{at}{field}: ours {a:#x}, xg {b:#x}"));
        }
    };
    let n = (theirs.planes as usize).min(4);
    let data: Vec<&PlaneOut> = theirs.plane[..n]
        .iter()
        .filter(|p| data_plane(p.usage))
        .collect();
    if data.len() == n {
        check("", "size", ours.size, theirs.size);
        check("", "alignment", ours.alignment, theirs.alignment);
    }
    check("", "mips", ours.mips.into(), theirs.mips.into());
    check(
        "",
        "dimension",
        ours.dimension.into(),
        theirs.dimension.into(),
    );
    check("", "data planes", ours.planes.into(), data.len() as u64);
    let mips = (ours.mips.min(theirs.mips) as usize).min(MIPS);
    // Metadata planes (HTILE) can come first: data planes are compared by
    // their offsets from the first data plane.
    let base = data.first().map_or(0, |p| p.offset);
    for (index, (a, b)) in ours.plane.iter().zip(data).enumerate() {
        let at = format!("plane {index} ");
        check(&at, "usage", a.usage.into(), b.usage.into());
        check(&at, "size", a.size, b.size);
        check(&at, "slice size", a.slice_size, b.slice_size);
        check(&at, "offset", a.offset, b.offset - base);
        check(&at, "alignment", a.alignment, b.alignment);
        check(
            &at,
            "element bytes",
            a.element_bytes.into(),
            b.element_bytes.into(),
        );
        check(
            &at,
            "standard mips",
            a.standard_mips.into(),
            b.standard_mips.into(),
        );
        check(&at, "tail mips", a.tail_mips.into(), b.tail_mips.into());
        for (i, (x, y)) in a.mips[..mips].iter().zip(&b.mips[..mips]).enumerate() {
            let at = format!("plane {index} mip {i} ");
            check(&at, "size", x.size, y.size);
            check(&at, "offset", x.offset, y.offset);
            check(&at, "slice size", x.slice_size, y.slice_size);
            check(
                &at,
                "pitch texels",
                x.pitch_texels.into(),
                y.pitch_texels.into(),
            );
            check(
                &at,
                "pitch bytes",
                x.pitch_bytes.into(),
                y.pitch_bytes.into(),
            );
            check(&at, "alignment", x.alignment.into(), y.alignment.into());
            for (k, axis) in ["padded width", "padded height", "padded depth"]
                .iter()
                .enumerate()
            {
                check(&at, axis, x.padded[k].into(), y.padded[k].into());
            }
            check(
                &at,
                "width elements",
                x.elements[0].into(),
                y.elements[0].into(),
            );
            check(
                &at,
                "height elements",
                x.elements[1].into(),
                y.elements[1].into(),
            );
            check(&at, "width texels", x.texels[0].into(), y.texels[0].into());
            check(&at, "height texels", x.texels[1].into(), y.texels[1].into());
            check(
                &at,
                "depth or array",
                x.depth_or_array.into(),
                y.depth_or_array.into(),
            );
            check(&at, "samples", x.samples.into(), y.samples.into());
            check(&at, "swizzle", x.swizzle.into(), y.swizzle.into());
            check(
                &at,
                "slice depth",
                x.slice_depth.into(),
                y.slice_depth.into(),
            );
            check(&at, "in tail", x.in_tail.into(), y.in_tail.into());
            check(
                &at,
                "tail position",
                x.tail_position.into(),
                y.tail_position.into(),
            );
        }
    }
    out
}
