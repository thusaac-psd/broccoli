//! The pictures the host stores for a contest's broadcast and boards: team
//! logos and photos, and the broadcast's own artwork. Raster images only
//! (PNG, JPEG, WebP), none of them scriptable, with the size each declares
//! checked before anything decodes it, since every overlay decodes them all.

use crate::error::AppError;

/// The image type of `bytes` by their signature: PNG, JPEG or WebP, the
/// raster formats every browser and OBS draws, none of them scriptable.
pub fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("image/jpeg")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// The width and height `bytes` declare in their header, for the types
/// [`image_type`] accepts: PNG's `IHDR`, a JPEG's first start-of-frame, and
/// a WebP's `VP8X`, `VP8 ` or `VP8L` chunk. `None` when the header is cut
/// short or malformed.
pub fn image_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let be16 = |at: usize| -> Option<u32> {
        Some(u32::from(u16::from_be_bytes(
            bytes.get(at..at + 2)?.try_into().ok()?,
        )))
    };
    let le24 = |at: usize| -> Option<u32> {
        let b = bytes.get(at..at + 3)?;
        Some(u32::from(b[0]) | u32::from(b[1]) << 8 | u32::from(b[2]) << 16)
    };
    match image_type(bytes)? {
        "image/png" => {
            if bytes.get(12..16)? != b"IHDR" {
                return None;
            }
            let be32 = |at: usize| -> Option<u32> {
                Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
            };
            Some((be32(16)?, be32(20)?))
        }
        "image/jpeg" => {
            let mut at = 2;
            loop {
                while *bytes.get(at)? == 0xff && *bytes.get(at + 1)? == 0xff {
                    at += 1;
                }
                if *bytes.get(at)? != 0xff {
                    return None;
                }
                let marker = *bytes.get(at + 1)?;
                match marker {
                    // Markers that stand alone, with no length.
                    0x01 | 0xd0..=0xd7 => at += 2,
                    // Start of frame, other than the DHT, JPG and DAC markers.
                    0xc0..=0xcf if !matches!(marker, 0xc4 | 0xc8 | 0xcc) => {
                        return Some((be16(at + 7)?, be16(at + 5)?));
                    }
                    // The image data begins before any frame: malformed.
                    0xd9 | 0xda => return None,
                    _ => at += 2 + usize::try_from(be16(at + 2)?).ok()?,
                }
            }
        }
        "image/webp" => match bytes.get(12..16)? {
            b"VP8X" => Some((le24(24)? + 1, le24(27)? + 1)),
            b"VP8 " => {
                if bytes.get(23..26)? != [0x9d, 0x01, 0x2a] {
                    return None;
                }
                let le16 = |at: usize| -> Option<u32> {
                    Some(u32::from(u16::from_le_bytes(
                        bytes.get(at..at + 2)?.try_into().ok()?,
                    )))
                };
                Some((le16(26)? & 0x3fff, le16(28)? & 0x3fff))
            }
            b"VP8L" => {
                if *bytes.get(20)? != 0x2f {
                    return None;
                }
                let bits = u32::from_le_bytes(bytes.get(21..25)?.try_into().ok()?);
                Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
            }
            _ => None,
        },
        _ => None,
    }
}

/// What a checked picture is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Raster {
    pub content_type: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Checks `bytes` are a PNG, JPEG or WebP picture whose declared size is at
/// most `max_side` pixels a side. `what` names the picture in the refusal,
/// such as "A team picture".
pub fn check_raster(bytes: &[u8], max_side: u32, what: &str) -> Result<Raster, AppError> {
    let Some(content_type) = image_type(bytes) else {
        return Err(AppError::Validation(format!(
            "{what} must be a PNG, JPEG or WebP image"
        )));
    };
    match image_size(bytes) {
        Some((width, height)) if width.max(height) <= max_side => Ok(Raster {
            content_type,
            width,
            height,
        }),
        Some(_) => Err(AppError::Validation(format!(
            "{what} must be at most {max_side} pixels a side"
        ))),
        None => Err(AppError::Validation(format!(
            "{what}'s size cannot be read: the file is damaged"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_raster_images_are_accepted() {
        assert_eq!(image_type(b"\x89PNG\r\n\x1a\n...."), Some("image/png"));
        assert_eq!(image_type(&[0xff, 0xd8, 0xff, 0xe0]), Some("image/jpeg"));
        assert_eq!(image_type(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(
            image_type(b"<svg xmlns='http://www.w3.org/2000/svg'/>"),
            None
        );
        assert_eq!(image_type(b"GIF89a"), None);
        assert_eq!(image_type(b""), None);
    }

    #[test]
    fn a_pictures_size_is_read_from_its_header() {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend(640u32.to_be_bytes());
        png.extend(480u32.to_be_bytes());
        assert_eq!(image_size(&png), Some((640, 480)));
        assert_eq!(image_size(&png[..20]), None);

        // An APP0 segment, then a baseline frame of 30000 x 20000.
        let jpeg = [
            0xff, 0xd8, 0xff, 0xe0, 0x00, 0x04, 0x4a, 0x46, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x4e,
            0x20, 0x75, 0x30,
        ];
        assert_eq!(image_size(&jpeg), Some((30000, 20000)));
        assert_eq!(image_size(&[0xff, 0xd8, 0xff, 0xda, 0, 2]), None);

        let mut vp8x = b"RIFF\0\0\0\0WEBPVP8X\0\0\0\0\0\0\0\0".to_vec();
        vp8x.extend([0xff, 0x0f, 0x00, 0x7f, 0x02, 0x00]);
        assert_eq!(image_size(&vp8x), Some((4096, 640)));
        let mut vp8l = b"RIFF\0\0\0\0WEBPVP8L\0\0\0\0\x2f".to_vec();
        vp8l.extend(((99u32) | (49u32 << 14)).to_le_bytes());
        assert_eq!(image_size(&vp8l), Some((100, 50)));
        let mut vp8 = b"RIFF\0\0\0\0WEBPVP8 \0\0\0\0\0\0\0\x9d\x01\x2a".to_vec();
        vp8.extend(320u16.to_le_bytes());
        vp8.extend(200u16.to_le_bytes());
        assert_eq!(image_size(&vp8), Some((320, 200)));
    }
}
