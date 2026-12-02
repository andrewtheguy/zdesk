//! wlshare's video as H.264 at 4:4:4 in three planes, as this gateway meets it on
//! a `wlshare` target where the session asked for it
//! ([`crate::config::Passthrough::WlsharePlanes`]): each of the picture's planes,
//! `Y`, `U` and `V`, an H.264 stream at 4:2:0 of its own, a grey picture whose
//! luma is the plane. A frame is the planes that changed behind their lengths,
//! which `wlshare_proto::video::split_planes` takes apart; each plane is held to
//! its own stream's parameter sets as wlshare's H.264 video is
//! ([`crate::h264::Whole`]), and passed to the browser untouched, a unit a
//! plane. The gateway encodes no plane and decodes none: the page decodes each
//! with a decoder of its own and puts the three back together.

use wlshare_proto::video::{PLANES, split_planes};

use crate::h264::Whole;
use crate::protocol::Plane;
use crate::video::Passed;

/// The three planes' streams as this gateway has passed them, `Y`, `U` and `V`.
#[derive(Debug, Default)]
pub struct Planes {
    streams: [Whole; PLANES],
}

/// One frame of the three planes apart, each plane's access unit with what the
/// browser is told of it: the frame's planes in order, `Y`'s first and always
/// there, the last marked as ending the frame.
#[derive(Debug, PartialEq, Eq)]
pub struct Frame {
    /// What the frame is: its decoder's configuration string, which is every
    /// plane's, and whether it is a keyframe, an IDR of all three.
    pub passed: Passed,
    pub units: Vec<(Vec<u8>, Plane)>,
}

impl Planes {
    /// Check a `w`×`h` frame of the three planes and take it apart. Each plane is
    /// checked as wlshare's H.264 video is, against its own stream; the three
    /// streams are one picture, so they are one configuration, and a keyframe
    /// is an IDR of every plane, never of some: a frame that is otherwise is
    /// refused, as no picture the page could put together.
    pub fn pass(&mut self, w: u16, h: u16, frame: &[u8]) -> anyhow::Result<Frame> {
        let planes = split_planes(frame)
            .map_err(|e| anyhow::anyhow!("the server's frame of three planes: {e}"))?;
        let mut units = Vec::with_capacity(PLANES);
        let mut first: Option<Passed> = None;
        for (index, (unit, stream)) in planes.iter().zip(&mut self.streams).enumerate() {
            let name = ["Y", "U", "V"][index];
            let Some(unit) = unit else {
                anyhow::ensure!(
                    !first.as_ref().is_some_and(|y| y.keyframe),
                    "the server's keyframe of three planes has no {name} plane"
                );
                continue;
            };
            let passed = stream
                .pass(w, h, unit)
                .map_err(|e| anyhow::anyhow!("the server's {name} plane: {e:#}"))?;
            if let Some(y) = &first {
                anyhow::ensure!(
                    passed.keyframe == y.keyframe,
                    "the server's {name} plane is {} where its Y plane is {}",
                    if passed.keyframe { "an IDR" } else { "no IDR" },
                    if y.keyframe { "one" } else { "not" }
                );
                anyhow::ensure!(
                    passed.decode == y.decode,
                    "the server's {name} plane is {} where its Y plane is {}",
                    passed.decode,
                    y.decode
                );
            } else {
                first = Some(passed);
            }
            units.push((
                unit.to_vec(),
                Plane {
                    index: index as u8,
                    ends: false,
                },
            ));
        }
        let Some(passed) = first else {
            unreachable!("split_planes gives every frame a Y plane");
        };
        if let Some((_, last)) = units.last_mut() {
            last.ends = true;
        }
        Ok(Frame { passed, units })
    }
}

/// Frames of three planes as wlshare writes them, for the tests here, the sink's
/// and the read loop's.
#[cfg(test)]
pub mod sample {
    use wlshare_proto::video::{PLANES, planes_header};

    /// A frame of the planes given, each an access unit or nothing.
    pub fn frame(planes: [&[u8]; PLANES]) -> Vec<u8> {
        let mut out = planes_header(planes.map(|unit| unit.len() as u32)).to_vec();
        for unit in planes {
            out.extend_from_slice(unit);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::sample::frame;
    use super::*;
    use crate::h264::sample::{FRAME, KEYFRAME};

    fn plane(index: u8, ends: bool) -> Plane {
        Plane { index, ends }
    }

    #[test]
    fn a_frame_is_its_planes_each_held_to_its_own_stream() {
        let mut planes = Planes::default();
        let key = planes
            .pass(320, 192, &frame([KEYFRAME, KEYFRAME, KEYFRAME]))
            .unwrap();
        assert_eq!(
            key,
            Frame {
                passed: Passed {
                    decode: "avc1.64000D".to_owned(),
                    keyframe: true,
                    strip: None,
                },
                units: vec![
                    (KEYFRAME.to_vec(), plane(0, false)),
                    (KEYFRAME.to_vec(), plane(1, false)),
                    (KEYFRAME.to_vec(), plane(2, true)),
                ],
            }
        );
        // A frame of Y alone ends at Y, and one of Y and V at V.
        let luma = planes.pass(320, 192, &frame([FRAME, &[], &[]])).unwrap();
        assert!(!luma.passed.keyframe);
        assert_eq!(luma.units, vec![(FRAME.to_vec(), plane(0, true))]);
        let red = planes.pass(320, 192, &frame([FRAME, &[], FRAME])).unwrap();
        assert_eq!(
            red.units,
            vec![
                (FRAME.to_vec(), plane(0, false)),
                (FRAME.to_vec(), plane(2, true))
            ]
        );
    }

    #[test]
    fn a_frame_that_is_no_picture_of_three_planes_is_refused() {
        let refused = |planes: &mut Planes, frame: &[u8]| {
            format!("{:#}", planes.pass(320, 192, frame).unwrap_err())
        };
        let mut planes = Planes::default();
        // A stream that does not start at a keyframe of all three, in any plane.
        assert!(refused(&mut planes, &frame([FRAME, &[], &[]])).contains("Y plane"));
        assert!(refused(&mut planes, &frame([KEYFRAME, KEYFRAME, &[]])).contains("has no V plane"));
        let mut planes = Planes::default();
        planes
            .pass(320, 192, &frame([KEYFRAME, KEYFRAME, KEYFRAME]))
            .unwrap();
        assert!(
            refused(&mut planes, &frame([KEYFRAME, FRAME, FRAME])).contains("U plane is no IDR")
        );
        assert!(refused(&mut planes, &frame([FRAME, KEYFRAME, &[]])).contains("U plane is an IDR"));
        // A frame with no Y, or not its lengths' bytes.
        assert!(refused(&mut planes, &frame([&[], FRAME, &[]])).contains("no Y plane"));
        assert!(refused(&mut planes, &[0; 4]).contains("three planes"));
    }
}
