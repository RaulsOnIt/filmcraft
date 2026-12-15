//! Premiere Pro text styles (`.prtextstyle`): the font and size of a style, read so a style a user
//! made in Premiere can become a FilmCraft caption style preset.
//!
//! A `.prtextstyle` is a small Premiere project (XML). The style itself is base64 data in a
//! `<StartKeyframeValue>`: a 12-byte header (length, zero, magic `0x11223344`) and then a
//! FlatBuffer. Field 12 of the style table is the font size in pixels of Premiere's frame, and the
//! font's PostScript name (`Acto-UltraBlack`) is the one readable name in it. The layout was worked
//! out from styles our users exported; colours, strokes and shadows are not decoded yet, and
//! [`PremiereTextStyle::not_read`] says so.

/// What a `.prtextstyle` gives FilmCraft.
#[derive(Clone, Debug, PartialEq)]
pub struct PremiereTextStyle {
    /// The style's name in Premiere (the project item's name), or empty.
    pub name: String,
    /// Font family, from the PostScript name before the hyphen (`Acto`).
    pub font: String,
    /// Font style, from the PostScript name after the hyphen (`UltraBlack`), else `Regular`.
    pub font_style: String,
    /// The PostScript name as stored.
    pub postscript: String,
    /// Font size in pixels of Premiere's frame, when it could be read.
    pub size: Option<f32>,
}

impl PremiereTextStyle {
    /// The parts of a Premiere style FilmCraft does not read yet.
    pub fn not_read() -> &'static [&'static str] {
        &["fill", "stroke", "shadow", "background", "tracking", "leading"]
    }
}

/// The largest `.prtextstyle` read (the ones Premiere writes are tens of kilobytes).
pub const MAX_BYTES: usize = 4 * 1024 * 1024;

const MAGIC: [u8; 4] = [0x44, 0x33, 0x22, 0x11];

/// Read a `.prtextstyle`. Errors name what is missing; nothing here panics on hostile input.
pub fn parse(bytes: &[u8]) -> Result<PremiereTextStyle, String> {
    if bytes.len() > MAX_BYTES {
        return Err("the file is larger than a Premiere text style".into());
    }
    let text = String::from_utf8_lossy(bytes);
    let data = between(&text, "<StartKeyframeValue", "</StartKeyframeValue>")
        .and_then(|inner| inner.split_once('>').map(|(_, v)| v))
        .ok_or("not a Premiere text style (no style data found)")?;
    let blob = base64(data).ok_or("the style data is not valid base64")?;
    if blob.get(8..12) != Some(&MAGIC[..]) {
        return Err("the style data has an unknown header".into());
    }
    let fb = blob.get(12..).unwrap_or_default();
    let postscript = postscript_name(fb).ok_or("the style names no font")?;
    let (font, style) = match postscript.split_once('-') {
        Some((f, s)) if !s.is_empty() => (f.to_string(), s.to_string()),
        _ => (postscript.clone(), "Regular".to_string()),
    };
    Ok(PremiereTextStyle { name: style_name(&text).unwrap_or_default(), font, font_style: style, postscript, size: font_size(fb) })
}

fn between<'a>(s: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let a = s.find(open)?;
    let rest = &s[a + open.len()..];
    Some(&rest[..rest.find(close)?])
}

/// The project item's name: the first `<Name>` that is not the root bin's.
fn style_name(xml: &str) -> Option<String> {
    let mut rest = xml;
    while let Some(n) = between(rest, "<Name>", "</Name>") {
        let name = n.trim();
        if !name.is_empty() && name != "Root Bin" {
            return Some(unescape(name));
        }
        rest = &rest[rest.find("</Name>")? + 7..];
    }
    None
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

/// Standard base64, ignoring whitespace.
fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

/// The last run of name characters (letters first, at least 4 long) in the FlatBuffer: the font's
/// PostScript name. Premiere's own tag (`AnimationType`) is skipped.
fn postscript_name(fb: &[u8]) -> Option<String> {
    let name_char = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b' ';
    let mut found = None;
    let mut i = 0;
    while i < fb.len() {
        if fb[i].is_ascii_alphabetic() {
            let start = i;
            while i < fb.len() && name_char(fb[i]) {
                i += 1;
            }
            let word = String::from_utf8_lossy(&fb[start..i]).trim().to_string();
            if word.len() >= 4 && word != "AnimationType" {
                found = Some(word);
            }
        } else {
            i += 1;
        }
    }
    found
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}
fn i32_at(b: &[u8], o: usize) -> Option<i32> {
    Some(i32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

/// Byte offset of field `k` of the table at `t`, when present.
fn field(b: &[u8], t: usize, k: usize) -> Option<usize> {
    let vt = usize::try_from(i64::try_from(t).ok()? - i64::from(i32_at(b, t)?)).ok()?;
    let len = usize::from(u16_at(b, vt)?);
    let at = 4 + 2 * k;
    if at + 2 > len {
        return None;
    }
    let off = usize::from(u16_at(b, vt + at)?);
    (off != 0).then_some(t + off)
}

/// Field 12 of the style table (the root's field 0): the font size.
fn font_size(fb: &[u8]) -> Option<f32> {
    let root = usize::try_from(u32_at(fb, 0)?).ok()?;
    let f0 = field(fb, root, 0)?;
    let style = f0.checked_add(usize::try_from(u32_at(fb, f0)?).ok()?)?;
    let at = field(fb, style, 12)?;
    let size = f32::from_le_bytes(fb.get(at..at + 4)?.try_into().ok()?);
    (size.is_finite() && size > 1.0 && size < 1000.0).then_some(size)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn b64(data: &[u8]) -> String {
        const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for c in data.chunks(3) {
            let n = c.iter().enumerate().fold(0u32, |a, (i, &b)| a | u32::from(b) << (16 - 8 * i));
            for i in 0..=c.len() {
                s.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
            }
            s.extend(std::iter::repeat_n('=', 3 - c.len()));
        }
        s
    }

    /// A minimal style: root table → style table whose field 12 is `size`, then the font name.
    pub(crate) fn style_file(name: &str, font: &str, size: f32) -> String {
        let mut fb = vec![0u8; 0];
        // root offset → 4; root table at 4 with vtable at 16 (soffset -12)
        fb.extend(4u32.to_le_bytes()); // 0: root
        fb.extend((-12i32).to_le_bytes()); // 4: root table, vtable at 16
        fb.extend(20u32.to_le_bytes()); // 8: field 0 → 8 + 20 = 28 (style table)
        fb.extend([0u8; 4]); // 12
        fb.extend([6, 0, 12, 0, 4, 0]); // 16: vtable (len 6, table 12, field0 at +4)
        fb.extend([0u8; 6]); // 22..28
        // style table at 28: vtable at 36 (soffset -8), field 12 at +4
        fb.extend((-8i32).to_le_bytes()); // 28
        fb.extend(size.to_le_bytes()); // 32
        let mut vt = vec![30u8, 0, 8, 0];
        vt.extend([0u8; 24]);
        vt.extend([4u8, 0]);
        fb.extend(vt); // 36..66
        fb.extend(font.as_bytes());
        let mut blob = vec![0u8; 8];
        blob.extend(MAGIC);
        blob.extend(fb);
        format!(
            "<PremiereData><RootProjectItem><ProjectItem><Name>Root Bin</Name></ProjectItem></RootProjectItem><ProjectItem><Name>{name}</Name></ProjectItem><StartKeyframeValue Encoding=\"base64\">{}</StartKeyframeValue></PremiereData>",
            b64(&blob)
        )
    }

    #[test]
    fn reads_font_style_and_size() {
        let s = parse(style_file("Big &amp; Bold", "Acto-UltraBlack", 80.0).as_bytes()).unwrap();
        assert_eq!((s.name.as_str(), s.font.as_str(), s.font_style.as_str(), s.size), ("Big & Bold", "Acto", "UltraBlack", Some(80.0)));
    }

    #[test]
    fn a_name_without_a_style_is_regular() {
        let s = parse(style_file("x", "Impact", 40.0).as_bytes()).unwrap();
        assert_eq!((s.font.as_str(), s.font_style.as_str()), ("Impact", "Regular"));
    }

    #[test]
    fn hostile_input_is_refused_without_panicking() {
        let good = style_file("x", "Acto-Bold", 50.0);
        let mut inputs: Vec<Vec<u8>> = vec![b"".to_vec(), b"<StartKeyframeValue>!!</StartKeyframeValue>".to_vec(), good.as_bytes()[..good.len() / 2].to_vec()];
        for cut in (0..good.len()).step_by(7) {
            let mut v = good.as_bytes().to_vec();
            v[cut] ^= 0x5a;
            inputs.push(v);
        }
        for i in inputs {
            let _ = parse(&i);
        }
        assert!(parse(b"<xml/>").is_err());
    }
}
