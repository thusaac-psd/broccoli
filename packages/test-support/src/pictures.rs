//! The smallest pictures the host takes as team pictures: a signature and a
//! header that declares a size, then a tag so each has its own hash.

/// A PNG whose `IHDR` declares `width` x `height`, then `tag`.
pub fn png(width: u32, height: u32, tag: &str) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend(tag.as_bytes());
    bytes
}

/// A JPEG whose first frame is `width` x `height`, then `tag`.
pub fn jpeg(width: u16, height: u16, tag: &str) -> Vec<u8> {
    let mut bytes = vec![0xff, 0xd8, 0xff, 0xc0, 0x00, 0x11, 0x08];
    bytes.extend(height.to_be_bytes());
    bytes.extend(width.to_be_bytes());
    bytes.extend(tag.as_bytes());
    bytes
}
