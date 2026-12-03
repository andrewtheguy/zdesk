//! VP9 as this gateway meets it on a `wlshare` target: wlshare's video where the
//! session asked for it at 4:4:4 ([`crate::config::Passthrough::WlshareVp9`]),
//! the whole desktop as one stream by libvpx on the host's processor, or on
//! wlshare's encoding agent where the host delegates to one, passed to the
//! browser as wlshare coded it. The gateway encodes no VP9 and decodes none.
//!
//! What a passed frame needs here is what [`crate::h264`] reads of an H.264
//! one: whether a decoder can start at it, and the WebCodecs string its decoder
//! is configured with, `vp09.` and the profile, level, bit depth, chroma
//! subsampling and colour, as the VP9 binding for ISO media writes it. A
//! keyframe's uncompressed header names every one of them but the level, which
//! is the lowest the picture fits at sixty frames a second. Each frame is one
//! VP9 frame, shown, with none hidden behind it, which is what a `VideoDecoder`
//! takes a chunk at a time.

use crate::video::{Passed, check_picture};

/// The three bytes a keyframe's header carries after its first.
const SYNC: [u8; 3] = [0x49, 0x83, 0x42];

/// VP9's `color_space` for BT.601, which wlshare converts the framebuffer by.
const CS_BT_601: u32 = 1;

/// VP9's levels: the code a configuration string names each by, the most luma
/// samples a picture of it has, the most a second, and its longest side.
const LEVELS: [(u8, u64, u64, u32); 14] = [
    (10, 36_864, 829_440, 512),
    (11, 73_728, 2_764_800, 768),
    (20, 122_880, 4_608_000, 960),
    (21, 245_760, 9_216_000, 1_344),
    (30, 552_960, 20_736_000, 2_048),
    (31, 983_040, 36_864_000, 2_752),
    (40, 2_228_224, 83_558_400, 4_160),
    (41, 2_228_224, 160_432_128, 4_160),
    (50, 8_912_896, 311_951_360, 8_384),
    (51, 8_912_896, 588_251_136, 8_384),
    (52, 8_912_896, 1_176_502_272, 8_384),
    (60, 35_651_584, 1_176_502_272, 16_832),
    (61, 35_651_584, 2_353_004_544, 16_832),
    (62, 35_651_584, 4_706_009_088, 16_832),
];

/// The frames a second a level is figured at: more than wlshare sends, so the
/// level named is never under the stream's.
const LEVEL_FPS: u64 = 60;

/// The lowest level a `w`×`h` picture fits at [`LEVEL_FPS`], or the highest
/// where it fits none, which the picture ceiling keeps it from.
fn level(w: u16, h: u16) -> u8 {
    let samples = u64::from(w) * u64::from(h);
    let side = u32::from(w.max(h));
    LEVELS
        .iter()
        .find(|(_, picture, rate, longest)| {
            samples <= *picture && samples * LEVEL_FPS <= *rate && side <= *longest
        })
        .map_or(LEVELS[LEVELS.len() - 1].0, |(code, ..)| *code)
}

/// The bits of a frame's uncompressed header, most significant first.
struct Bits<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    /// The next `count` bits, or `None` past the frame's end.
    fn take(&mut self, count: usize) -> Option<u32> {
        let mut value = 0;
        for _ in 0..count {
            let byte = *self.bytes.get(self.at / 8)?;
            value = value << 1 | u32::from(byte >> (7 - self.at % 8) & 1);
            self.at += 1;
        }
        Some(value)
    }
}

/// What a frame's header says of it: whether a decoder can start there, and for
/// one it can, the picture's size.
#[derive(Debug, PartialEq, Eq)]
struct Header {
    keyframe: Option<(u16, u16)>,
}

/// Read a frame's uncompressed header as far as this gateway needs it, and hold
/// it to the stream wlshare codes: profile 1, a frame that is shown and shows
/// none it held already, and at a keyframe eight bits at 4:4:4, BT.601 at studio
/// swing.
fn header(frame: &[u8]) -> anyhow::Result<Header> {
    let mut bits = Bits {
        bytes: frame,
        at: 0,
    };
    let short = || anyhow::anyhow!("the server's VP9 frame ends inside its header");
    anyhow::ensure!(
        bits.take(2).ok_or_else(short)? == 2,
        "the server's video frame is not a VP9 frame"
    );
    let profile = bits.take(1).ok_or_else(short)? | bits.take(1).ok_or_else(short)? << 1;
    anyhow::ensure!(
        profile == 1,
        "the server's VP9 frame is of profile {profile}, not profile 1, which is 4:4:4 at eight bits"
    );
    anyhow::ensure!(
        bits.take(1).ok_or_else(short)? == 0,
        "the server's VP9 frame shows one it sent before, which no stream of wlshare's does"
    );
    let key = bits.take(1).ok_or_else(short)? == 0;
    anyhow::ensure!(
        bits.take(1).ok_or_else(short)? == 1,
        "the server's VP9 frame is hidden, which no frame of wlshare's stream is"
    );
    // Error resilience, which changes nothing read here.
    bits.take(1).ok_or_else(short)?;
    if !key {
        return Ok(Header { keyframe: None });
    }
    let sync = [
        bits.take(8).ok_or_else(short)? as u8,
        bits.take(8).ok_or_else(short)? as u8,
        bits.take(8).ok_or_else(short)? as u8,
    ];
    anyhow::ensure!(
        sync == SYNC,
        "the server's VP9 keyframe does not carry the keyframe's sync code"
    );
    let space = bits.take(3).ok_or_else(short)?;
    anyhow::ensure!(
        space == CS_BT_601,
        "the server's VP9 keyframe names colour space {space}, not BT.601"
    );
    anyhow::ensure!(
        bits.take(1).ok_or_else(short)? == 0,
        "the server's VP9 keyframe is full range, not studio swing"
    );
    let subsampling = (
        bits.take(1).ok_or_else(short)?,
        bits.take(1).ok_or_else(short)?,
    );
    anyhow::ensure!(
        subsampling == (0, 0),
        "the server's VP9 keyframe is not 4:4:4"
    );
    // Reserved.
    bits.take(1).ok_or_else(short)?;
    let w = bits.take(16).ok_or_else(short)? + 1;
    let h = bits.take(16).ok_or_else(short)? + 1;
    let (Ok(w), Ok(h)) = (u16::try_from(w), u16::try_from(h)) else {
        anyhow::bail!("the server's VP9 keyframe is of a {w}x{h} picture, past any desktop's");
    };
    Ok(Header {
        keyframe: Some((w, h)),
    })
}

/// The configuration string of wlshare's VP9 of a `w`×`h` desktop: profile 1,
/// the level, eight bits, 4:4:4, and BT.601's primaries, transfer and matrix at
/// studio swing, as its H.264's parameter sets say of that stream.
fn decode(w: u16, h: u16) -> String {
    format!("vp09.01.{:02}.08.03.06.06.06.00", level(w, h))
}

/// wlshare's VP9 stream as this gateway has passed it: the decoder the last
/// keyframe named and the picture it was of, which every frame until the next
/// is decoded by and held to, as [`crate::h264::Whole`] holds an H.264 one.
#[derive(Debug, Default)]
pub struct Whole {
    stream: Option<(String, (u16, u16))>,
}

impl Whole {
    /// Check a `w`×`h` frame of wlshare's VP9 and name the decoder it needs: its
    /// own keyframe's, or the last one's. The stream starts at a keyframe, and so
    /// does every new size, each of a picture the desktop's own size, since 4:4:4
    /// has no side to round up; a frame with no keyframe before it, or of a size
    /// other than its keyframe's, is refused, since no decoder the browser could
    /// be told of would draw it.
    pub fn pass(&mut self, w: u16, h: u16, frame: &[u8]) -> anyhow::Result<Passed> {
        check_picture((w, h))?;
        let header = header(frame)?;
        if let Some(coded) = header.keyframe {
            anyhow::ensure!(
                coded == (w, h),
                "the server's VP9 keyframe is of a {}x{} picture, not the {w}x{h} desktop",
                coded.0,
                coded.1
            );
            self.stream = Some((decode(w, h), coded));
        }
        let Some((decode, size)) = &self.stream else {
            anyhow::bail!("the server's VP9 stream does not start at a keyframe");
        };
        anyhow::ensure!(
            *size == (w, h),
            "the server sent a {w}x{h} VP9 frame without the keyframe of a new size, where its stream is {}x{}",
            size.0,
            size.1
        );
        Ok(Passed {
            decode: decode.clone(),
            keyframe: header.keyframe.is_some(),
            strip: None,
        })
    }
}

/// The head of a 320×192 picture's keyframe as libvpx codes one for wlshare, and
/// of the frame after it, for the tests here, the sink's and the read loop's: a
/// header is all this gateway reads of a frame.
#[cfg(test)]
pub mod sample {
    /// Profile 1, a keyframe shown, the sync code, BT.601 at studio swing, 4:4:4,
    /// 320×192, and bytes a decoder would read on from.
    pub const KEYFRAME: &[u8] = &[
        0xa2, 0x49, 0x83, 0x42, 0x20, 0x02, 0x7e, 0x01, 0x7e, 0x00, 0x00, 0x00,
    ];
    /// Profile 1, a frame shown that is no keyframe.
    pub const FRAME: &[u8] = &[0xa6, 0x00, 0x00, 0x00];
}

#[cfg(test)]
mod tests {
    use super::sample::{FRAME, KEYFRAME};
    use super::*;

    /// A keyframe's header, written from the specification's layout bit by bit:
    /// the fields this gateway reads, each as the caller gives it.
    fn keyframe(
        profile: u32,
        space: u32,
        full: bool,
        sub: (u32, u32),
        size: (u32, u32),
    ) -> Vec<u8> {
        let mut bits: Vec<u8> = vec![1, 0, (profile & 1) as u8, (profile >> 1) as u8];
        // Shows no frame held, a keyframe, shown, not error resilient.
        bits.extend([0, 0, 1, 0]);
        for byte in SYNC {
            bits.extend((0..8).rev().map(|bit| byte >> bit & 1));
        }
        bits.extend((0..3).rev().map(|bit| (space >> bit & 1) as u8));
        bits.extend([u8::from(full), sub.0 as u8, sub.1 as u8, 0]);
        for side in [size.0 - 1, size.1 - 1] {
            bits.extend((0..16).rev().map(|bit| (side >> bit & 1) as u8));
        }
        bits.chunks(8)
            .map(|byte| {
                byte.iter()
                    .enumerate()
                    .fold(0u8, |sum, (at, bit)| sum | bit << (7 - at))
            })
            .collect()
    }

    #[test]
    fn the_sample_is_the_header_the_layout_gives() {
        assert_eq!(
            keyframe(1, CS_BT_601, false, (0, 0), (320, 192)),
            KEYFRAME[..9]
        );
        assert_eq!(
            header(KEYFRAME).unwrap(),
            Header {
                keyframe: Some((320, 192))
            }
        );
        assert_eq!(header(FRAME).unwrap(), Header { keyframe: None });
    }

    #[test]
    fn a_stream_is_named_by_its_keyframe_and_held_to_it() {
        let mut whole = Whole::default();
        assert!(
            whole.pass(320, 192, FRAME).is_err(),
            "a stream that does not start at a keyframe"
        );
        assert_eq!(
            whole.pass(320, 192, KEYFRAME).unwrap(),
            Passed {
                decode: "vp09.01.20.08.03.06.06.06.00".to_owned(),
                keyframe: true,
                strip: None,
            }
        );
        assert_eq!(
            whole.pass(320, 192, FRAME).unwrap(),
            Passed {
                decode: "vp09.01.20.08.03.06.06.06.00".to_owned(),
                keyframe: false,
                strip: None,
            }
        );
        assert!(
            whole.pass(640, 480, FRAME).is_err(),
            "a new size with no keyframe of it"
        );
        assert!(
            whole.pass(640, 480, KEYFRAME).is_err(),
            "a keyframe of another picture than the desktop's"
        );
        let resized = keyframe(1, CS_BT_601, false, (0, 0), (640, 480));
        assert_eq!(
            whole.pass(640, 480, &resized).unwrap().decode,
            "vp09.01.30.08.03.06.06.06.00"
        );
    }

    #[test]
    fn a_frame_that_is_not_wlshare_s_stream_is_refused() {
        let refused = |frame: &[u8]| header(frame).unwrap_err().to_string();
        assert!(refused(&[0x47, 0, 0]).contains("not a VP9 frame"));
        assert!(refused(&[]).contains("ends inside its header"));
        assert!(refused(&KEYFRAME[..6]).contains("ends inside its header"));
        // Profile 0, which is 4:2:0.
        assert!(refused(&[0x82, 0x49, 0x83, 0x42, 0x40]).contains("profile 0"));
        assert!(refused(&[0xa8, 0, 0]).contains("shows one it sent before"));
        assert!(refused(&[0xa4, 0, 0]).contains("hidden"));
        let mut unsynced = KEYFRAME.to_vec();
        unsynced[2] = 0;
        assert!(refused(&unsynced).contains("sync code"));
        let size = (320, 192);
        assert!(refused(&keyframe(1, 2, false, (0, 0), size)).contains("not BT.601"));
        assert!(refused(&keyframe(1, CS_BT_601, true, (0, 0), size)).contains("full range"));
        assert!(refused(&keyframe(1, CS_BT_601, false, (1, 0), size)).contains("not 4:4:4"));
    }

    #[test]
    fn the_level_is_the_lowest_the_picture_fits_at_sixty_frames() {
        assert_eq!(level(320, 192), 20);
        assert_eq!(level(1280, 720), 40);
        assert_eq!(level(1920, 1080), 41);
        assert_eq!(level(1080, 1920), 41, "a portrait desktop's is the same");
        assert_eq!(level(2560, 1440), 50);
        assert_eq!(level(2880, 1800), 50);
        assert_eq!(level(3840, 2160), 51);
        // The ceiling's own picture is past level 5's.
        assert_eq!(level(3840, 2400), 60);
    }
}
