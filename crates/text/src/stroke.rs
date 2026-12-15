//! Vector strokes of flattened paths with line joins (miter, round, bevel) and a miter limit.
//!
//! [`mask::stroke`](crate::mask::stroke) grows a coverage mask by a distance, which always rounds
//! the corners of an outline. This module instead traces the band of a given half-width around
//! every contour edge as polygons, joining edges with a mitre (cut to a bevel past the limit), a
//! bevel or a round arc, so corners stay sharp. Every piece is wound the same way, so filling the
//! result with the non-zero rule gives their union.

use crate::mask::StrokeKind;
use crate::raster::{Mask, Path, fill};

/// How two edges of an outline meet at a corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LineJoin {
    /// Edges extended to a point, cut to a bevel where the point would pass the miter limit.
    #[default]
    Miter,
    /// A circular arc around the corner.
    Round,
    /// A straight cut across the corner.
    Bevel,
}

impl LineJoin {
    /// The join from its index in the line-join choice list (0 miter, 1 round, 2 bevel).
    pub fn from_index(i: u32) -> Self {
        match i {
            1 => LineJoin::Round,
            2 => LineJoin::Bevel,
            _ => LineJoin::Miter,
        }
    }
}

/// Smallest miter limit (a mitre as long as the stroke is wide).
pub const MIN_MITER_LIMIT: f32 = 1.0;

fn sub(a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    (a.0 - b.0, a.1 - b.1)
}

fn add_scaled(a: (f32, f32), d: (f32, f32), s: f32) -> (f32, f32) {
    (a.0 + d.0 * s, a.1 + d.1 * s)
}

fn unit(d: (f32, f32)) -> Option<(f32, f32)> {
    let l = (d.0 * d.0 + d.1 * d.1).sqrt();
    (l > 1e-6 && l.is_finite()).then(|| (d.0 / l, d.1 / l))
}

/// Push `pts` as a closed polygon wound with positive signed area, so pieces union under non-zero.
fn push_piece(out: &mut Path, mut pts: Vec<(f32, f32)>) {
    if pts.len() < 3 || pts.iter().any(|p| !(p.0.is_finite() && p.1.is_finite())) {
        return;
    }
    let area: f32 = (0..pts.len())
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            a.0 * b.1 - b.0 * a.1
        })
        .sum();
    if area.abs() < 1e-9 {
        return;
    }
    if area < 0.0 {
        pts.reverse();
    }
    out.extend(&Path::polygon(&pts));
}

/// The band of half-width `half` around every closed contour of `path`, as one path to fill with
/// the non-zero rule. Corners on the outside of each turn get `join`; a mitre whose length is more
/// than `miter_limit` times the band's full width is cut to a bevel.
pub fn outline(path: &Path, half: f32, join: LineJoin, miter_limit: f32) -> Path {
    let mut out = Path::new();
    if !(half.is_finite() && half > 0.0) {
        return out;
    }
    let limit = if miter_limit.is_finite() { miter_limit.max(MIN_MITER_LIMIT) } else { MIN_MITER_LIMIT };
    for contour in &path.contours {
        // Drop repeated points so every edge has a direction.
        let mut pts: Vec<(f32, f32)> = Vec::with_capacity(contour.len());
        for &p in contour {
            if pts.last().is_none_or(|&q: &(f32, f32)| (p.0 - q.0).abs() > 1e-4 || (p.1 - q.1).abs() > 1e-4) {
                pts.push(p);
            }
        }
        while pts.len() > 1 && pts.first().zip(pts.last()).is_some_and(|(a, b)| (a.0 - b.0).abs() <= 1e-4 && (a.1 - b.1).abs() <= 1e-4) {
            pts.pop();
        }
        let n = pts.len();
        if n < 2 {
            continue;
        }
        let dirs: Vec<Option<(f32, f32)>> = (0..n).map(|i| unit(sub(pts[(i + 1) % n], pts[i]))).collect();
        // One rectangle per edge.
        for i in 0..n {
            let Some(d) = dirs[i] else { continue };
            let nrm = (-d.1, d.0);
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            push_piece(&mut out, vec![add_scaled(a, nrm, half), add_scaled(b, nrm, half), add_scaled(b, nrm, -half), add_scaled(a, nrm, -half)]);
        }
        // One join per corner, on the outside of the turn.
        for i in 0..n {
            let (Some(d0), Some(d1)) = (dirs[(i + n - 1) % n], dirs[i]) else { continue };
            let p = pts[i];
            let cross = d0.0 * d1.1 - d0.1 * d1.0;
            let dot = (d0.0 * d1.0 + d0.1 * d1.1).clamp(-1.0, 1.0);
            if cross.abs() < 1e-6 && dot > 0.0 {
                continue; // straight on
            }
            // The edges turn towards (-d.y, d.x) when `cross` is positive; the outside is opposite.
            let s = if cross > 0.0 { -1.0 } else { 1.0 };
            let n0 = (-d0.1 * s, d0.0 * s);
            let n1 = (-d1.1 * s, d1.0 * s);
            let (a, b) = (add_scaled(p, n0, half), add_scaled(p, n1, half));
            match join {
                LineJoin::Bevel => push_piece(&mut out, vec![p, a, b]),
                LineJoin::Miter => {
                    // Mitre length over stroke width = 1 / sin(interior angle / 2) = 1 / sqrt((1 + dot) / 2).
                    let c = ((1.0 + dot) / 2.0).sqrt();
                    let ratio = if c > 1e-6 { 1.0 / c } else { f32::INFINITY };
                    match unit((n0.0 + n1.0, n0.1 + n1.1)) {
                        Some(bis) if ratio <= limit => push_piece(&mut out, vec![p, a, add_scaled(p, bis, half * ratio), b]),
                        _ => push_piece(&mut out, vec![p, a, b]),
                    }
                }
                LineJoin::Round => {
                    let a0 = n0.1.atan2(n0.0);
                    let mut sweep = n1.1.atan2(n1.0) - a0;
                    while sweep > std::f32::consts::PI {
                        sweep -= std::f32::consts::TAU;
                    }
                    while sweep < -std::f32::consts::PI {
                        sweep += std::f32::consts::TAU;
                    }
                    let steps = ((sweep.abs() * half.sqrt() * 2.0).ceil() as usize).clamp(1, 64);
                    let mut fan = vec![p];
                    for k in 0..=steps {
                        let t = a0 + sweep * k as f32 / steps as f32;
                        fan.push((p.0 + t.cos() * half, p.1 + t.sin() * half));
                    }
                    push_piece(&mut out, fan);
                }
            }
        }
    }
    out
}

/// Stroke coverage of `width` pixels for the shape `path`, whose own coverage is `cover` (the
/// same pixel grid, `path` offset by `offset` into it), with sharp joins. Outer strokes include
/// the shape (as [`mask::stroke`](crate::mask::stroke) does), inner strokes stay inside it.
pub fn stroke_path(path: &Path, cover: &Mask, width: f32, kind: StrokeKind, join: LineJoin, miter_limit: f32, offset: (f32, f32)) -> Mask {
    let (dx, dy) = offset;
    let half = match kind {
        StrokeKind::Center => width / 2.0,
        StrokeKind::Outer | StrokeKind::Inner => width,
    };
    let band = fill(&outline(path, half, join, miter_limit), cover.w, cover.h, dx, dy);
    let a = band
        .a
        .iter()
        .zip(&cover.a)
        .map(|(&b, &c)| match kind {
            StrokeKind::Outer => b.max(c).min(1.0),
            StrokeKind::Center => b.min(1.0),
            StrokeKind::Inner => b.min(c),
        })
        .collect();
    Mask { w: cover.w, h: cover.h, a }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x0: f32, y0: f32, s: f32) -> Path {
        Path::polygon(&[(x0, y0), (x0 + s, y0), (x0 + s, y0 + s), (x0, y0 + s)])
    }

    /// Coverage just outside a corner, on the diagonal.
    fn corner_cover(join: LineJoin) -> f32 {
        let p = square(20.0, 20.0, 20.0);
        let cover = fill(&p, 64, 64, (0.0, 0.0));
        let m = stroke_path(&p, &cover, 6.0, StrokeKind::Outer, join, 4.0, (0.0, 0.0));
        // 7.8 px out along the diagonal from the corner (20, 20): inside a 6 px mitre (8.5 px), outside a
        // 6 px round or bevel join.
        m.get(14, 14)
    }

    #[test]
    fn miter_keeps_the_corner_sharp_and_round_and_bevel_cut_it() {
        assert!(corner_cover(LineJoin::Miter) > 0.9);
        assert!(corner_cover(LineJoin::Round) < 0.1);
        assert!(corner_cover(LineJoin::Bevel) < 0.1);
    }

    #[test]
    fn a_miter_past_the_limit_becomes_a_bevel() {
        // A square's corners need a ratio of about 1.41; a limit below that bevels them.
        let p = square(20.0, 20.0, 20.0);
        let cover = fill(&p, 64, 64, (0.0, 0.0));
        let sharp = stroke_path(&p, &cover, 6.0, StrokeKind::Outer, LineJoin::Miter, 2.0, (0.0, 0.0));
        let cut = stroke_path(&p, &cover, 6.0, StrokeKind::Outer, LineJoin::Miter, 1.2, (0.0, 0.0));
        assert!(sharp.get(14, 14) > cut.get(14, 14));
    }

    #[test]
    fn outer_covers_the_shape_and_inner_stays_inside() {
        let p = square(20.0, 20.0, 20.0);
        let cover = fill(&p, 64, 64, (0.0, 0.0));
        let outer = stroke_path(&p, &cover, 4.0, StrokeKind::Outer, LineJoin::Miter, 4.0, (0.0, 0.0));
        let inner = stroke_path(&p, &cover, 4.0, StrokeKind::Inner, LineJoin::Miter, 4.0, (0.0, 0.0));
        assert!(outer.get(30, 30) > 0.99, "outer includes the fill");
        assert!(outer.get(30, 17) > 0.99, "outer reaches outside the edge");
        assert!(inner.get(30, 17) < 0.01, "inner stays inside");
        assert!(inner.get(30, 21) > 0.99, "inner covers the inside of the edge");
        assert!(inner.get(30, 30) < 0.01, "inner leaves the middle");
    }

    #[test]
    fn a_hole_is_stroked_too() {
        // A ring: outer square and an inner square hole (opposite winding).
        let mut p = square(10.0, 10.0, 40.0);
        p.extend(&Path::polygon(&[(20.0, 20.0), (20.0, 40.0), (40.0, 40.0), (40.0, 20.0)]));
        let cover = fill(&p, 64, 64, (0.0, 0.0));
        let m = stroke_path(&p, &cover, 3.0, StrokeKind::Center, LineJoin::Miter, 4.0, (0.0, 0.0));
        assert!(m.get(30, 20) > 0.5, "the hole's edge carries a stroke");
        assert!(m.get(30, 30) < 0.01, "the hole's middle stays empty");
    }
}
