//! The image shown, without its metadata (Exif, XMP, text chunks: places,
//! dates, devices). One small reader per format; a file that does not read as
//! the format its first bytes announce is refused, never copied as is.

/// The image without metadata, or why it is not one.
pub(crate) fn strip(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        jpeg(bytes)
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(bytes)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        gif(bytes)
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        webp(bytes)
    } else {
        Err("not an image that can be shown".into())
    }
}

fn bad(format: &str, why: &str) -> String {
    format!("malformed {format} ({why})")
}

/// Segments up to the scan, without APP1 (Exif, XMP); the rest as is.
fn jpeg(b: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = vec![0xFF, 0xD8];
    let mut i = 2;
    loop {
        if i + 2 > b.len() {
            return Err(bad("JPEG", "truncated before the scan"));
        }
        if b[i] != 0xFF {
            return Err(bad("JPEG", "marker expected"));
        }
        let marker = b[i + 1];
        match marker {
            // Fill byte before a marker.
            0xFF => {
                i += 1;
                continue;
            }
            // Standalone markers.
            0x01 | 0xD0..=0xD8 => {
                out.extend_from_slice(&b[i..i + 2]);
                i += 2;
                continue;
            }
            0xD9 => return Err(bad("JPEG", "no scan")),
            _ => {}
        }
        if i + 4 > b.len() {
            return Err(bad("JPEG", "truncated segment"));
        }
        let len = usize::from(b[i + 2]) << 8 | usize::from(b[i + 3]);
        if len < 2 || i + 2 + len > b.len() {
            return Err(bad("JPEG", "truncated segment"));
        }
        let end = i + 2 + len;
        if marker == 0xDA {
            // The scan and what follows. A cut file lacks the end marker.
            let tail = &b[end..];
            let trimmed = tail.len() - tail.iter().rev().take_while(|&&x| x == 0).count();
            if !tail[..trimmed].ends_with(&[0xFF, 0xD9]) {
                return Err(bad("JPEG", "truncated, no end marker"));
            }
            out.extend_from_slice(&b[i..]);
            return Ok(out);
        }
        if marker != 0xE1 {
            out.extend_from_slice(&b[i..end]);
        }
        i = end;
    }
}

/// Chunks without `eXIf`, `tEXt`, `zTXt`, `iTXt`; ends at `IEND`.
fn png(b: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = b[..8].to_vec();
    let mut i = 8;
    let mut first = true;
    loop {
        if i + 12 > b.len() {
            return Err(bad("PNG", "truncated"));
        }
        let len = u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize;
        let kind = &b[i + 4..i + 8];
        let end = i
            .checked_add(12)
            .and_then(|n| n.checked_add(len))
            .filter(|&n| n <= b.len())
            .ok_or_else(|| bad("PNG", "truncated chunk"))?;
        if first && kind != b"IHDR" {
            return Err(bad("PNG", "no header chunk"));
        }
        first = false;
        if !matches!(kind, b"eXIf" | b"tEXt" | b"zTXt" | b"iTXt") {
            out.extend_from_slice(&b[i..end]);
        }
        if kind == b"IEND" {
            return Ok(out);
        }
        i = end;
    }
}

/// A GIF carries no metadata of the kind; only checked to be whole.
fn gif(b: &[u8]) -> Result<Vec<u8>, String> {
    if b.len() < 14 || b.last() != Some(&0x3B) {
        return Err(bad("GIF", "truncated"));
    }
    Ok(b.to_vec())
}

/// Chunks without `EXIF` and `XMP `; VP8X flags and RIFF size set right.
fn webp(b: &[u8]) -> Result<Vec<u8>, String> {
    let riff = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize;
    if riff < 4 || riff + 8 > b.len() {
        return Err(bad("WebP", "truncated"));
    }
    let b = &b[..riff + 8];
    let mut body = Vec::new();
    let mut i = 12;
    let mut image = false;
    while i < b.len() {
        if i + 8 > b.len() {
            return Err(bad("WebP", "truncated chunk"));
        }
        let kind = &b[i..i + 4];
        let len = u32::from_le_bytes([b[i + 4], b[i + 5], b[i + 6], b[i + 7]]) as usize;
        let end = i + 8 + len;
        // The data is padded to an even size; the last pad may be missing.
        let padded = end + (len & 1);
        if end > b.len() {
            return Err(bad("WebP", "truncated chunk"));
        }
        match kind {
            b"EXIF" | b"XMP " => {}
            b"VP8X" => {
                if len < 10 {
                    return Err(bad("WebP", "short VP8X"));
                }
                let mut chunk = b[i..end].to_vec();
                // Bits: 0x08 Exif, 0x04 XMP.
                chunk[8] &= !0x0C;
                body.extend_from_slice(&chunk);
                if len & 1 == 1 {
                    body.push(0);
                }
            }
            _ => {
                image |= matches!(kind, b"VP8 " | b"VP8L" | b"ANMF");
                body.extend_from_slice(&b[i..end]);
                if len & 1 == 1 {
                    body.push(0);
                }
            }
        }
        i = padded;
    }
    if !image {
        return Err(bad("WebP", "no image data"));
    }
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&u32::try_from(body.len() + 4).unwrap_or(0).to_le_bytes());
    out.extend_from_slice(b"WEBP");
    out.extend_from_slice(&body);
    Ok(out)
}
