//! The live open platform's long connection: binary frames over WebSocket,
//! each a 16-byte big-endian header (packet length, header length, protocol
//! version, operation, sequence) and a body. The client authenticates with
//! the `auth_body` the start call answered (operation 7), beats every
//! [`super::open::BEAT_EVERY`] (operation 2), and the server pushes
//! messages (operation 5), each a JSON `{"cmd", "data"}`, raw (version 0)
//! or as more frames zlib-compressed (version 2).

use std::io::Read;

use anyhow::{Context, bail};
use serde::Deserialize;

/// The length of a frame's header.
pub const HEADER_LEN: usize = 16;

pub const OP_HEARTBEAT: u32 = 2;
pub const OP_HEARTBEAT_REPLY: u32 = 3;
pub const OP_MESSAGE: u32 = 5;
pub const OP_AUTH: u32 = 7;
pub const OP_AUTH_REPLY: u32 = 8;

/// A frame's body is JSON as is.
const VERSION_RAW: u16 = 0;
/// A frame's body is more frames, zlib-compressed.
const VERSION_ZLIB: u16 = 2;

/// The most bytes a frame, or the frames a compressed one holds, may take:
/// far past any message, short of what would let a server exhaust memory.
const FRAME_MAX: usize = 1 << 20;

/// The command of one viewer's danmaku.
pub const CMD_DANMAKU: &str = "LIVE_OPEN_PLATFORM_DM";

/// One frame as received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub op: u32,
    pub body: Vec<u8>,
}

/// A frame of operation `op` carrying `body`, as sent.
pub fn encode(op: u32, body: &[u8]) -> Vec<u8> {
    let len = u32::try_from(HEADER_LEN + body.len()).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(HEADER_LEN + body.len());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&(HEADER_LEN as u16).to_be_bytes());
    out.extend_from_slice(&VERSION_RAW.to_be_bytes());
    out.extend_from_slice(&op.to_be_bytes());
    out.extend_from_slice(&1u32.to_be_bytes());
    out.extend_from_slice(body);
    out
}

/// Every frame in one WebSocket message, compressed ones opened.
pub fn decode(bytes: &[u8]) -> anyhow::Result<Vec<Frame>> {
    let mut frames = Vec::new();
    decode_into(bytes, &mut frames, 0)?;
    Ok(frames)
}

fn decode_into(mut bytes: &[u8], out: &mut Vec<Frame>, depth: u8) -> anyhow::Result<()> {
    if depth > 1 {
        bail!("a compressed frame inside a compressed frame");
    }
    while !bytes.is_empty() {
        if bytes.len() < HEADER_LEN {
            bail!("a frame shorter than its header");
        }
        let len = u32::from_be_bytes(bytes[0..4].try_into()?) as usize;
        let header = usize::from(u16::from_be_bytes(bytes[4..6].try_into()?));
        let version = u16::from_be_bytes(bytes[6..8].try_into()?);
        let op = u32::from_be_bytes(bytes[8..12].try_into()?);
        if len < header || header < HEADER_LEN || len > bytes.len() || len > FRAME_MAX {
            bail!(
                "a frame whose lengths do not fit ({len} of {} bytes)",
                bytes.len()
            );
        }
        let body = &bytes[header..len];
        if version == VERSION_ZLIB {
            let mut opened = Vec::new();
            flate2::read::ZlibDecoder::new(body)
                .take(FRAME_MAX as u64 + 1)
                .read_to_end(&mut opened)
                .context("opening a compressed frame")?;
            if opened.len() > FRAME_MAX {
                bail!("a compressed frame opens past {FRAME_MAX} bytes");
            }
            decode_into(&opened, out, depth + 1)?;
        } else {
            out.push(Frame {
                op,
                body: body.to_vec(),
            });
        }
        bytes = &bytes[len..];
    }
    Ok(())
}

/// The answer to the authentication: 0 when it took.
#[derive(Debug, Deserialize)]
pub struct AuthReply {
    pub code: i64,
}

/// One pushed message.
#[derive(Debug, Deserialize)]
struct Pushed {
    cmd: String,
    #[serde(default)]
    data: serde_json::Value,
}

/// One viewer's danmaku, as the platform sends it: the fields the studio
/// keeps.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Danmaku {
    pub msg_id: String,
    #[serde(default)]
    pub open_id: String,
    pub uname: String,
    pub msg: String,
    /// Unix seconds.
    #[serde(default)]
    pub timestamp: i64,
    /// 0 for text; anything else is an emote, which studio does not show.
    #[serde(default)]
    pub dm_type: i64,
}

/// The danmaku in one message frame's body; none for any other command.
pub fn danmaku(body: &[u8]) -> anyhow::Result<Option<Danmaku>> {
    let pushed: Pushed = serde_json::from_slice(body).context("a pushed message")?;
    if pushed.cmd != CMD_DANMAKU {
        return Ok(None);
    }
    let danmaku: Danmaku = serde_json::from_value(pushed.data).context("a danmaku")?;
    Ok((danmaku.dm_type == 0).then_some(danmaku))
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn zlib(bytes: &[u8]) -> Vec<u8> {
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    fn with_version(mut frame: Vec<u8>, version: u16) -> Vec<u8> {
        frame[6..8].copy_from_slice(&version.to_be_bytes());
        frame
    }

    #[test]
    fn a_frame_is_a_big_endian_header_and_its_body() {
        let frame = encode(OP_AUTH, b"{}");
        assert_eq!(
            frame,
            [0, 0, 0, 18, 0, 16, 0, 0, 0, 0, 0, 7, 0, 0, 0, 1, b'{', b'}']
        );
        assert_eq!(
            decode(&frame).unwrap(),
            vec![Frame {
                op: OP_AUTH,
                body: b"{}".to_vec()
            }]
        );
    }

    #[test]
    fn one_message_may_hold_several_frames_and_compressed_ones() {
        let inner = [encode(OP_MESSAGE, b"a"), encode(OP_MESSAGE, b"b")].concat();
        let packed = with_version(encode(OP_MESSAGE, &zlib(&inner)), VERSION_ZLIB);
        let all = [encode(OP_HEARTBEAT_REPLY, b""), packed].concat();
        let ops: Vec<_> = decode(&all)
            .unwrap()
            .into_iter()
            .map(|f| (f.op, f.body))
            .collect();
        assert_eq!(
            ops,
            vec![
                (OP_HEARTBEAT_REPLY, vec![]),
                (OP_MESSAGE, b"a".to_vec()),
                (OP_MESSAGE, b"b".to_vec())
            ]
        );
    }

    #[test]
    fn a_frame_whose_lengths_do_not_fit_is_refused() {
        let mut frame = encode(OP_MESSAGE, b"abc");
        frame[3] = 99;
        assert!(decode(&frame).is_err());
        assert!(decode(&frame[..10]).is_err());
    }

    #[test]
    fn only_text_danmaku_are_kept() {
        let text = br#"{"cmd":"LIVE_OPEN_PLATFORM_DM","data":{"msg_id":"m1","open_id":"o1","uname":"Ada","msg":"AC!","timestamp":1700000000,"dm_type":0,"room_id":1}}"#;
        let emote = br#"{"cmd":"LIVE_OPEN_PLATFORM_DM","data":{"msg_id":"m2","uname":"Ada","msg":"[dog]","dm_type":1}}"#;
        let gift = br#"{"cmd":"LIVE_OPEN_PLATFORM_SEND_GIFT","data":{}}"#;
        let kept = danmaku(text).unwrap().unwrap();
        assert_eq!(
            (kept.msg_id.as_str(), kept.uname.as_str(), kept.msg.as_str()),
            ("m1", "Ada", "AC!")
        );
        assert_eq!(danmaku(emote).unwrap(), None);
        assert_eq!(danmaku(gift).unwrap(), None);
    }
}
