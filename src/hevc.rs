//! HEVC as this gateway meets it on a `wlshare` target: the whole desktop's
//! video at 4:4:4, coded by the hardware of a Mac that wlshare's encoding
//! agent runs on, in the shape hevc-wasm decodes, where the browser takes it
//! ([`crate::config::RenderPlan::wlshare_hevc`]). It is never a region's: the
//! tiles' moving regions are H.264 ([`crate::h264`]). The gateway encodes no
//! HEVC and decodes none.
//!
//! As with wlshare's H.264, what a passed frame needs here is whether a
//! decoder can start at it and the configuration string its decoder is built
//! with, which the stream's own sequence parameter set names (`hev1.`, ISO/IEC
//! 14496-15 Annex E). Each frame is one Annex B access unit, the three
//! parameter sets ahead of every IRAP picture, and its picture is the
//! desktop's own size: 4:4:4 is cropped by no pairs.

use crate::h264::nal_units;
use crate::video::{Passed, check_picture};
use crate::vnc_apple_media::parse_sps;

/// The NAL unit types of the three parameter sets.
const VPS: u8 = 32;
const SPS: u8 = 33;
const PPS: u8 = 34;

/// The NAL unit type of a two-byte HEVC NAL header's first byte.
fn nal_type(first: u8) -> u8 {
    (first >> 1) & 0x3f
}

/// wlshare's HEVC stream as this gateway has passed it: the decoder the last
/// sequence parameter set named, and the picture it was of, which every frame
/// until the next is decoded by and held to.
#[derive(Debug, Default)]
pub struct Whole {
    stream: Option<(String, (u16, u16))>,
}

impl Whole {
    /// Check a `w`×`h` frame of wlshare's HEVC and name the decoder it needs:
    /// its own sequence parameter set's, or the last one's. The stream starts
    /// at an IRAP picture with its parameter sets, and so does every new size,
    /// so a frame with none ahead of it, a sequence parameter set of a picture
    /// other than the frame's, or a frame of a size other than the stream's is
    /// refused: no decoder the browser could be told of would draw it.
    pub fn pass(&mut self, w: u16, h: u16, unit: &[u8]) -> anyhow::Result<Passed> {
        let nals = nal_units(unit);
        anyhow::ensure!(
            nals.iter().any(|nal| nal.len() >= 2),
            "the server's HEVC frame is not an Annex B access unit"
        );
        check_picture((w, h))?;
        let (mut vps, mut pps, mut keyframe) = (false, false, false);
        let mut decode = None;
        for nal in nals.iter().filter(|nal| nal.len() >= 2) {
            match nal_type(nal[0]) {
                VPS => vps = true,
                SPS => {
                    let params = parse_sps(nal).ok_or_else(|| {
                        anyhow::anyhow!(
                            "the server's HEVC frame carries a sequence parameter set this gateway cannot read"
                        )
                    })?;
                    let (sw, sh) = params.size;
                    anyhow::ensure!(
                        (sw, sh) == (w, h),
                        "the server's HEVC frame is of a {sw}x{sh} picture, not the {w}x{h} desktop's"
                    );
                    decode = Some(params.decode);
                }
                PPS => pps = true,
                16..=23 => {
                    anyhow::ensure!(
                        vps && decode.is_some() && pps,
                        "the server's HEVC frame holds an IRAP picture without its three parameter sets ahead of it"
                    );
                    keyframe = true;
                }
                _ => {}
            }
        }
        if let Some(decode) = decode {
            let stream = (decode, (w, h));
            // A decoder starts only at an IRAP picture: parameter sets
            // anywhere else may repeat the stream's, never begin another.
            anyhow::ensure!(
                keyframe || self.stream.as_ref() == Some(&stream),
                "the server's HEVC frame changes its parameter sets without an IRAP picture"
            );
            self.stream = Some(stream);
        }
        let Some((decode, size)) = &self.stream else {
            anyhow::bail!(
                "the server's HEVC stream does not start at an IRAP picture with its parameter sets"
            );
        };
        anyhow::ensure!(
            *size == (w, h),
            "the server sent a {w}x{h} HEVC frame without the parameter sets of a new size, where its stream is {}x{}",
            size.0,
            size.1
        );
        Ok(Passed {
            decode: decode.clone(),
            keyframe,
            strip: None,
        })
    }
}

/// A 64×48 picture at 4:4:4 as a Mac's VideoToolbox codes it, its access
/// units one per picture, each in Annex B: the first VPS, SPS, PPS and an IDR
/// picture, the rest a picture each. For the tests here, the sink's and the
/// read loop's.
#[cfg(test)]
pub mod sample {
    /// The fixture's access units, cut where each picture's slice ends.
    pub fn units() -> Vec<Vec<u8>> {
        let stream: &[u8] = include_bytes!("../tests/fixtures/hevc-444-64x48.h265");
        let mut units = vec![Vec::new()];
        for nal in crate::h264::nal_units(stream) {
            let unit = units.last_mut().unwrap();
            unit.extend_from_slice(&[0, 0, 0, 1]);
            unit.extend_from_slice(nal);
            if super::nal_type(nal[0]) < 32 {
                units.push(Vec::new());
            }
        }
        units.retain(|unit| !unit.is_empty());
        units
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first frame starts the stream, naming its decoder; the next is
    /// passed with it, and is no keyframe.
    #[test]
    fn a_stream_starts_at_its_parameter_sets_and_irap_picture() {
        let units = sample::units();
        let mut whole = Whole::default();
        let first = whole.pass(64, 48, &units[0]).unwrap();
        assert!(first.keyframe);
        assert!(
            first.decode.starts_with("hev1.4."),
            "Range Extensions, 4:4:4: {}",
            first.decode
        );
        let next = whole.pass(64, 48, &units[1]).unwrap();
        assert!(!next.keyframe);
        assert_eq!(next.decode, first.decode);
    }

    /// A frame with nothing ahead of it to decode it by, or of a picture other
    /// than the desktop's, is refused.
    #[test]
    fn a_frame_no_decoder_could_draw_is_refused() {
        let units = sample::units();
        let error = Whole::default().pass(64, 48, &units[1]).unwrap_err();
        assert!(error.to_string().contains("does not start"), "{error}");

        let error = Whole::default().pass(64, 50, &units[0]).unwrap_err();
        assert!(error.to_string().contains("64x48 picture"), "{error}");

        let mut whole = Whole::default();
        whole.pass(64, 48, &units[0]).unwrap();
        let error = whole.pass(66, 48, &units[1]).unwrap_err();
        assert!(error.to_string().contains("new size"), "{error}");

        let error = Whole::default().pass(64, 48, b"no start code").unwrap_err();
        assert!(error.to_string().contains("Annex B"), "{error}");
    }

    /// An IRAP picture without the parameter sets ahead of it is no keyframe a
    /// decoder could start at, and is refused.
    #[test]
    fn an_irap_picture_needs_its_parameter_sets() {
        let first = &sample::units()[0];
        let irap = crate::h264::nal_units(first)
            .into_iter()
            .find(|nal| (16..=23).contains(&nal_type(nal[0])))
            .unwrap();
        let mut bare = vec![0, 0, 0, 1];
        bare.extend_from_slice(irap);
        let error = Whole::default().pass(64, 48, &bare).unwrap_err();
        assert!(
            error.to_string().contains("three parameter sets"),
            "{error}"
        );
    }
}
