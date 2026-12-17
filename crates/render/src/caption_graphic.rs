//! Captions drawn as graphic text: a caption track's style becomes a text layer (font, caps, faux styles, tracking,
//! fill, outline with its type and corners, background box, drop shadow), drawn by the graphic renderer. The same
//! layer is what Upgrade Caption to Graphic places, so an upgraded caption looks exactly as the caption did, and a
//! caption has every text option a graphic has without being upgraded.

use filmcraft_geom::{Affine, Vec2};
use filmcraft_project::graphic::{self};
use filmcraft_project::graphic_design::{CharStyle, LayerExtra, apply_char_style};
use filmcraft_project::{Caption, CaptionAlign, CaptionAnchor, CaptionStyle, EffectInstance, Param, ParamValue};
use filmcraft_time::Tick;

use crate::graphic_clip::{composite_raster, graphic_specs, layer_matrix, raster_layer_cached, xform};
use crate::image::Image;

/// Caption text with `<i>`/`<b>`/`<u>` → plain text and character style runs.
pub fn caption_runs(text: &str) -> (String, Vec<filmcraft_project::StyleRun>) {
    let mut out = String::new();
    let mut runs: Vec<filmcraft_project::StyleRun> = Vec::new();
    let (mut it, mut bo, mut ul) = (false, false, false);
    let mut rest = text;
    let mut n = 0usize;
    while let Some(ch) = rest.chars().next() {
        if ch == '<'
            && let Some(end) = rest.find('>')
        {
            match rest[1..end].trim().to_ascii_lowercase().as_str() {
                "i" => it = true,
                "/i" => it = false,
                "b" => bo = true,
                "/b" => bo = false,
                "u" => ul = true,
                "/u" => ul = false,
                _ => {}
            }
            rest = &rest[end + 1..];
            continue;
        }
        let decoded = match ch {
            '&' if rest.starts_with("&amp;") => ('&', 5),
            '&' if rest.starts_with("&lt;") => ('<', 4),
            '&' if rest.starts_with("&gt;") => ('>', 4),
            c => (c, c.len_utf8()),
        };
        out.push(decoded.0);
        if it || bo || ul {
            let st = CharStyle { faux_italic: it.then_some(true), faux_bold: bo.then_some(true), underline: ul.then_some(true), ..Default::default() };
            runs = apply_char_style(&runs, n + 1, n, n + 1, &st);
        }
        n += 1;
        rest = &rest[decoded.1..];
    }
    (out, runs)
}

/// The text layer that draws caption text `text` (with `<i>`/`<b>`/`<u>` markup) in `st` on a `w`×`h` frame: lines
/// wrapped to 90% of the width, placed by the style's alignment, anchor and margin, sizes scaled from 1080 lines.
pub fn caption_layer(text: &str, st: &CaptionStyle, w: u32, h: u32) -> EffectInstance {
    let k = f64::from(h.max(1)) / 1080.0;
    let size = (f64::from(st.size.clamp(4.0, 400.0)) * k).max(1.0);
    let (plain, runs) = caption_runs(text);
    // wrap at spaces (a space becomes a line break, so character positions and style runs stay put)
    let face = filmcraft_captions::burn::caption_style(&st.font, &st.font_style, size as f32);
    let face = filmcraft_text::TextStyle {
        tracking: st.tracking,
        faux_bold: st.faux_bold,
        faux_italic: st.faux_italic,
        caps: crate::graphic_clip::caps_of(st.caps),
        ..face
    };
    let max_w = w as f32 * 0.9;
    let wrapped: Vec<String> = plain.lines().flat_map(|l| filmcraft_captions::burn::wrap(l, &face, max_w)).collect();
    let text = wrapped.join("\n");
    let lines = wrapped.len().max(1) as f64;
    let line_h = size * f64::from(st.line_spacing.clamp(0.8, 4.0));
    let x = match st.align {
        CaptionAlign::Left => f64::from(w) * 0.1,
        CaptionAlign::Center => f64::from(w) / 2.0,
        CaptionAlign::Right => f64::from(w) * 0.9,
    };
    let margin = f64::from(st.margin.clamp(0.0, 0.45)) * f64::from(h);
    let first_baseline = match st.anchor {
        CaptionAnchor::Bottom => f64::from(h) - margin - (lines - 1.0) * line_h - size * 0.25,
        CaptionAnchor::Top => margin + size,
        CaptionAnchor::Middle => f64::from(h) / 2.0 - (lines - 1.0) * line_h / 2.0 + size * 0.35,
    };
    let mut layer = graphic::new_text_layer(&text, Vec2::new(x, first_baseline), size);
    let set = |e: &mut EffectInstance, key: &str, v: ParamValue| {
        e.params.insert(key.into(), Param::new(v));
    };
    let col = |c: [u8; 4]| [f32::from(c[0]) / 255.0, f32::from(c[1]) / 255.0, f32::from(c[2]) / 255.0, 1.0];
    let opacity = |c: [u8; 4]| f64::from(c[3]) / 2.55;
    set(&mut layer, "font", ParamValue::Text(st.font.clone()));
    let font_style = if st.font_style.trim().is_empty() { "SemiBold" } else { st.font_style.trim() };
    set(&mut layer, "font_style", ParamValue::Text(font_style.into()));
    set(&mut layer, "align", ParamValue::Choice(st.align as u32));
    set(&mut layer, "fill_color", ParamValue::Color([col(st.color)[0], col(st.color)[1], col(st.color)[2], f32::from(st.color[3]) / 255.0]));
    set(&mut layer, "leading", ParamValue::Float(line_h - size * 1.21));
    set(&mut layer, "caps", ParamValue::Choice(st.caps.min(2)));
    set(&mut layer, "faux_bold", ParamValue::Bool(st.faux_bold));
    set(&mut layer, "faux_italic", ParamValue::Bool(st.faux_italic));
    set(&mut layer, "underline", ParamValue::Bool(st.underline));
    set(&mut layer, "strikethrough", ParamValue::Bool(st.strikethrough));
    set(&mut layer, "tracking", ParamValue::Float(f64::from(st.tracking)));
    if st.background {
        set(&mut layer, "background", ParamValue::Bool(true));
        set(&mut layer, "background_color", ParamValue::Color(col(st.background_color)));
        set(&mut layer, "background_opacity", ParamValue::Float(opacity(st.background_color)));
        set(&mut layer, "background_size", ParamValue::Float(f64::from(st.background_padding.max(0.0)) * k));
        set(&mut layer, "background_radius", ParamValue::Float(f64::from(st.background_radius.max(0.0)) * k));
    }
    if st.outline > 0.0 {
        set(&mut layer, "stroke", ParamValue::Bool(true));
        set(&mut layer, "stroke_color", ParamValue::Color(col(st.outline_color)));
        set(&mut layer, "stroke_width", ParamValue::Float(f64::from(st.outline) * k));
        set(&mut layer, "stroke_type", ParamValue::Choice(st.outline_type.min(2)));
        set(&mut layer, "stroke_join", ParamValue::Choice(st.outline_join.min(2)));
        set(&mut layer, "stroke_miter_limit", ParamValue::Float(f64::from(st.miter_limit)));
    }
    if st.shadow {
        set(&mut layer, "shadow", ParamValue::Bool(true));
        set(&mut layer, "shadow_color", ParamValue::Color(col(st.shadow_color)));
        set(&mut layer, "shadow_opacity", ParamValue::Float(opacity(st.shadow_color)));
        set(&mut layer, "shadow_angle", ParamValue::Float(f64::from(st.shadow_angle)));
        set(&mut layer, "shadow_distance", ParamValue::Float(f64::from(st.shadow_distance.max(0.0)) * k));
        set(&mut layer, "shadow_size", ParamValue::Float(f64::from(st.shadow_size.max(0.0)) * k));
        set(&mut layer, "shadow_blur", ParamValue::Float(f64::from(st.shadow_blur.max(0.0)) * k));
    }
    if !runs.is_empty() {
        layer.layer = Some(Box::new(LayerExtra { runs, ..Default::default() }));
    }
    layer
}

/// Caption `c` in `st` drawn as graphic text on a `w`×`h` frame: a tight premultiplied linear image and its place.
pub fn caption_overlay(c: &Caption, st: &CaptionStyle, w: usize, h: usize) -> Option<filmcraft_captions::burn::Overlay> {
    if w == 0 || h == 0 || c.text.trim().is_empty() {
        return None;
    }
    let (cw, ch) = (u32::try_from(w).ok()?, u32::try_from(h).ok()?);
    let layer = caption_layer(&c.text, st, cw, ch);
    let specs = graphic_specs(std::slice::from_ref(&layer), Tick(0), (cw, ch));
    let rasters: Vec<_> = specs.iter().filter_map(|spec| raster_layer_cached(spec, &xform(&Affine::IDENTITY.then_apply(&layer_matrix(spec))), w, h)).collect();
    let x0 = rasters.iter().map(|r| r.x).min()?.max(0);
    let y0 = rasters.iter().map(|r| r.y).min()?.max(0);
    let x1 = rasters.iter().map(|r| r.x + r.img.w as i32).max()?.min(w as i32);
    let y1 = rasters.iter().map(|r| r.y + r.img.h as i32).max()?.min(h as i32);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let mut img = Image::new((x1 - x0) as usize, (y1 - y0) as usize);
    for r in &rasters {
        composite_raster(&mut img, r, -x0, -y0);
    }
    Some(filmcraft_captions::burn::Overlay { x: x0, y: y0, w: img.w, h: img.h, px: img.px })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cap(text: &str) -> Caption {
        Caption {
            id: filmcraft_project::ClipId(1),
            start: Tick(0),
            duration: Tick(100),
            text: text.into(),
            speaker: None,
            cue_id: None,
            settings: String::new(),
        }
    }

    fn ink(o: &filmcraft_captions::burn::Overlay) -> f32 {
        o.px.chunks(4).map(|p| p[3]).sum()
    }

    #[test]
    fn a_caption_draws_inside_the_frame_at_its_anchor() {
        let o = caption_overlay(&cap("Hello world"), &CaptionStyle::default(), 1920, 1080).unwrap();
        assert!(o.x >= 0 && o.y >= 0 && o.x as usize + o.w <= 1920 && o.y as usize + o.h <= 1080);
        assert!(o.y > 540, "bottom anchored");
        let top = caption_overlay(&cap("Hello world"), &CaptionStyle { anchor: CaptionAnchor::Top, ..CaptionStyle::default() }, 1920, 1080).unwrap();
        assert!(top.y < 540);
    }

    #[test]
    fn text_options_change_the_drawing() {
        let base = CaptionStyle { background: false, ..CaptionStyle::default() };
        let plain = caption_overlay(&cap("hello"), &base, 1920, 1080).unwrap();
        let caps = caption_overlay(&cap("hello"), &CaptionStyle { caps: 1, ..base.clone() }, 1920, 1080).unwrap();
        assert!(caps.h > plain.h || ink(&caps) > ink(&plain), "all caps draws capitals");
        let shadow = caption_overlay(&cap("hello"), &CaptionStyle { shadow: true, ..base.clone() }, 1920, 1080).unwrap();
        assert!(shadow.w * shadow.h > plain.w * plain.h, "a shadow widens the drawing");
        let outlined = caption_overlay(&cap("hello"), &CaptionStyle { outline: 6.0, ..base.clone() }, 1920, 1080).unwrap();
        assert!(ink(&outlined) > ink(&plain), "an outline adds ink");
        let wide = caption_overlay(&cap("hello"), &CaptionStyle { tracking: 300.0, ..base }, 1920, 1080).unwrap();
        assert!(wide.w > plain.w, "tracking spreads the letters");
    }

    #[test]
    fn long_captions_wrap_inside_the_frame() {
        let long = "parola ".repeat(40);
        let o = caption_overlay(&cap(&long), &CaptionStyle::default(), 1080, 1920).unwrap();
        assert!(o.w <= 1080 && o.x >= 0, "wrapped to the frame");
    }
}
