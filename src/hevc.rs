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
//! parameter sets ahead of every IDR picture, and its picture is the
//! desktop's own size: 4:4:4 is cropped by no pairs. A frame is one picture
//! in one slice, as the shape has it, which hevc-wasm takes one a unit, so a
//! frame of none or of more is refused. Its pictures are IDR and TRAIL
//! pictures alone, the only ones hevc-wasm decodes: a picture of any
//! other type, a CRA among them, is refused, so that no keyframe is passed
//! that a decoder of the shape could not start at.

use crate::h264::nal_units;
use crate::video::{Passed, check_picture};
use crate::vnc_apple_media::parse_sps;

/// The NAL unit types of the pictures hevc-wasm's shape has: TRAIL_N and
/// TRAIL_R, and the two IDR pictures, IDR_W_RADL and IDR_N_LP.
const TRAIL_N: u8 = 0;
const TRAIL_R: u8 = 1;
const IDR_W_RADL: u8 = 19;
const IDR_N_LP: u8 = 20;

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
    /// at an IDR picture with its parameter sets, and so does every new size,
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
        let mut pictures = 0;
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
                IDR_W_RADL | IDR_N_LP => {
                    anyhow::ensure!(
                        vps && decode.is_some() && pps,
                        "the server's HEVC frame holds an IDR picture without its three parameter sets ahead of it"
                    );
                    keyframe = true;
                    pictures += 1;
                }
                TRAIL_N | TRAIL_R => pictures += 1,
                picture @ 0..32 => anyhow::bail!(
                    "the server's HEVC frame holds a picture of NAL unit type {picture}, which wlshare's HEVC has none of"
                ),
                _ => {}
            }
        }
        anyhow::ensure!(
            pictures == 1,
            "the server's HEVC frame holds {pictures} slices, where it is one picture in one slice"
        );
        if let Some(decode) = decode {
            let stream = (decode, (w, h));
            // A decoder starts only at an IDR picture: parameter sets
            // anywhere else may repeat the stream's, never begin another.
            anyhow::ensure!(
                keyframe || self.stream.as_ref() == Some(&stream),
                "the server's HEVC frame changes its parameter sets without an IDR picture"
            );
            self.stream = Some(stream);
        }
        let Some((decode, size)) = &self.stream else {
            anyhow::bail!(
                "the server's HEVC stream does not start at an IDR picture with its parameter sets"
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

/// Twelve pictures of 321×181 at 4:4:4 as wlshare's VideoToolbox encoder
/// codes them, in hevc-wasm's shape, which hevc-wasm decodes every one of:
/// its access units one per picture, each in Annex B, the first and the
/// eighth the VPS, SPS, PPS and an IDR picture, the rest a TRAIL picture each.
/// For the tests here and the read loop's.
#[cfg(test)]
pub mod sample {
    /// The fixture's access units, cut where each picture's slice ends.
    pub fn units() -> Vec<Vec<u8>> {
        let stream: &[u8] = include_bytes!("../tests/fixtures/wlshare-hevc-444-321x181.h265");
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

    /// The fixture's picture.
    const W: u16 = 321;
    const H: u16 = 181;

    /// The first frame starts the stream, naming its decoder; every one after
    /// it is passed with it, a keyframe where it is an IDR picture, the eighth.
    #[test]
    fn a_stream_starts_at_its_parameter_sets_and_idr_picture() {
        let units = sample::units();
        assert_eq!(units.len(), 12);
        let mut whole = Whole::default();
        let first = whole.pass(W, H, &units[0]).unwrap();
        assert!(first.keyframe);
        assert!(
            first.decode.starts_with("hev1.4."),
            "Range Extensions, 4:4:4: {}",
            first.decode
        );
        for (at, unit) in units.iter().enumerate().skip(1) {
            let passed = whole.pass(W, H, unit).unwrap();
            assert_eq!(passed.keyframe, at == 7, "frame {at}");
            assert_eq!(passed.decode, first.decode);
        }
    }

    /// A frame with nothing ahead of it to decode it by, or of a picture other
    /// than the desktop's, is refused.
    #[test]
    fn a_frame_no_decoder_could_draw_is_refused() {
        let units = sample::units();
        let error = Whole::default().pass(W, H, &units[1]).unwrap_err();
        assert!(error.to_string().contains("does not start"), "{error}");

        let error = Whole::default().pass(W, H + 1, &units[0]).unwrap_err();
        assert!(error.to_string().contains("321x181 picture"), "{error}");

        let mut whole = Whole::default();
        whole.pass(W, H, &units[0]).unwrap();
        let error = whole.pass(W + 1, H, &units[1]).unwrap_err();
        assert!(error.to_string().contains("new size"), "{error}");

        let error = Whole::default().pass(W, H, b"no start code").unwrap_err();
        assert!(error.to_string().contains("Annex B"), "{error}");
    }

    /// The first frame with its IDR picture made another type: `picture`.
    fn first_as(picture: u8) -> Vec<u8> {
        let mut unit = sample::units().swap_remove(0);
        let at = (0..unit.len() - 4)
            .find(|&at| {
                unit[at..at + 3] == [0, 0, 1] && nal_type(unit[at + 3]) == IDR_W_RADL
                    || unit[at..at + 3] == [0, 0, 1] && nal_type(unit[at + 3]) == IDR_N_LP
            })
            .expect("an IDR picture")
            + 3;
        unit[at] = (unit[at] & 0x81) | (picture << 1);
        unit
    }

    /// An IDR picture without the parameter sets ahead of it is no keyframe a
    /// decoder could start at, and is refused.
    #[test]
    fn an_idr_picture_needs_its_parameter_sets() {
        let first = &sample::units()[0];
        let idr = crate::h264::nal_units(first)
            .into_iter()
            .find(|nal| matches!(nal_type(nal[0]), IDR_W_RADL | IDR_N_LP))
            .unwrap();
        let mut bare = vec![0, 0, 0, 1];
        bare.extend_from_slice(idr);
        let error = Whole::default().pass(W, H, &bare).unwrap_err();
        assert!(
            error.to_string().contains("three parameter sets"),
            "{error}"
        );
    }

    /// A picture of a type hevc-wasm does not decode is refused, with its
    /// parameter sets or without: a CRA, which a decoder of the shape cannot
    /// start at, is no keyframe, nor is a BLA or a leading picture.
    #[test]
    fn a_picture_other_than_idr_or_trail_is_refused() {
        for picture in [2, 8, 16, 21] {
            let error = Whole::default().pass(W, H, &first_as(picture)).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains(&format!("NAL unit type {picture}")),
                "{picture}: {error}"
            );
        }
        assert!(Whole::default().pass(W, H, &first_as(IDR_N_LP)).is_ok());
    }

    /// A frame is one picture in one slice: one of none, its parameter sets or
    /// an SEI alone, or of two, is refused.
    #[test]
    fn a_frame_is_one_picture_in_one_slice() {
        let units = sample::units();
        let mut whole = Whole::default();
        whole.pass(W, H, &units[0]).unwrap();
        let sei = [0, 0, 0, 1, 39 << 1, 1, 5, 0, 0x80];
        let error = whole.pass(W, H, &sei).unwrap_err();
        assert!(error.to_string().contains("0 slices"), "{error}");
        let mut two = units[1].clone();
        two.extend_from_slice(&units[2]);
        let error = whole.pass(W, H, &two).unwrap_err();
        assert!(error.to_string().contains("2 slices"), "{error}");
        let mut sets = units[0].clone();
        let idr = sets
            .windows(4)
            .rposition(|at| at == [0, 0, 0, 1])
            .expect("the IDR picture last");
        sets.truncate(idr);
        let error = Whole::default().pass(W, H, &sets).unwrap_err();
        assert!(error.to_string().contains("0 slices"), "{error}");
        assert!(whole.pass(W, H, &units[1]).is_ok(), "the stream goes on");
    }
}
