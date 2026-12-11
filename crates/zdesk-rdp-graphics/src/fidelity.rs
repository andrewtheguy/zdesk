//! Whether a host draws its pipeline losslessly.
//!
//! A host says nothing of how faithfully it draws: a Windows host's image quality
//! is its own policy (*Configure image quality for RemoteFX Adaptive Graphics*), and
//! no capability or PDU carries it. What the policy changes is the codecs the host
//! draws with, and those every command names. Measured against a Windows 11 host,
//! one set to Lossless drew with planar and uncompressed rectangles alone, and one
//! left at its default with RemoteFX Progressive and ClearCodec carrying NSCodec.
//!
//! So the codecs a pipeline has drawn with say whether its picture is lossless so far:
//!
//! - **Lossless:** uncompressed rectangles; planar, which this client takes without
//!   colour loss or subsampling ([`crate::proto::planar`] refuses both); the alpha
//!   codec; and ClearCodec whose subcodecs are raw or RLEX.
//! - **Not:** RemoteFX, RemoteFX Progressive, every H.264, and ClearCodec carrying
//!   NSCodec. NSCodec's chroma is halved into its YCoCg planes even at colour loss
//!   level 1 (MS-RDPEGDI 3.1.9.1.2), so it is not lossless at any level.
//!
//! A codec this list does not name is counted as not lossless: "lossless" is said only of
//! what is known to be.
//!
//! H.264 is 4:2:0 on its own. AVC444 and AVC444v2 make it 4:4:4 only with their
//! chroma views, and a Windows host sends those only when it encodes on its GPU: one
//! encoding in software sends AVC444v2's luma views alone, which are 4:2:0. So
//! which of the two a session's H.264 is is told by whether a chroma view has come
//! ([`Fidelity::h264_chroma`]), not by the codec's name.

use std::collections::BTreeSet;

use crate::proto::gfx;
use crate::proto::wire::Reader;

/// What one draw was made with, as far as whether it is lossless goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Drawn {
    Uncompressed,
    Planar,
    Alpha,
    /// ClearCodec with no NSCodec subcodec in it.
    ClearCodec,
    /// ClearCodec with at least one NSCodec subcodec.
    ClearCodecNsc,
    RemoteFx,
    Progressive,
    Avc420,
    Avc444,
    Avc444v2,
    Other(u16),
}

impl Drawn {
    /// What a draw in `codec`, with this payload, was made with.
    pub fn of(codec: u16, data: &[u8]) -> Self {
        match codec {
            gfx::CODEC_UNCOMPRESSED => Self::Uncompressed,
            gfx::CODEC_PLANAR => Self::Planar,
            gfx::CODEC_ALPHA => Self::Alpha,
            gfx::CODEC_CLEARCODEC if carries_nsc(data) => Self::ClearCodecNsc,
            gfx::CODEC_CLEARCODEC => Self::ClearCodec,
            gfx::CODEC_CAVIDEO => Self::RemoteFx,
            gfx::CODEC_CAPROGRESSIVE | gfx::CODEC_CAPROGRESSIVE_V2 => Self::Progressive,
            gfx::CODEC_AVC420 => Self::Avc420,
            gfx::CODEC_AVC444 => Self::Avc444,
            gfx::CODEC_AVC444_V2 => Self::Avc444v2,
            other => Self::Other(other),
        }
    }

    /// Whether what was drawn this way is lossless.
    pub fn lossless(self) -> bool {
        matches!(
            self,
            Self::Uncompressed | Self::Planar | Self::Alpha | Self::ClearCodec
        )
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Uncompressed => "Uncompressed",
            Self::Planar => "Planar",
            Self::Alpha => "Alpha",
            Self::ClearCodec => "ClearCodec",
            Self::ClearCodecNsc => "ClearCodec with NSCodec",
            Self::RemoteFx => "RemoteFX",
            Self::Progressive => "RemoteFX Progressive",
            Self::Avc420 => "AVC420",
            Self::Avc444 => "AVC444",
            Self::Avc444v2 => "AVC444v2",
            Self::Other(codec) => gfx::codec_name(codec),
        }
    }
}

/// Whether a ClearCodec payload carries an NSCodec subcodec, read off its headers
/// alone ([MS-RDPEGFX] 2.2.4.1 and 2.2.4.3). A payload too short or malformed to
/// say is taken not to: the decoder is what judges it, and refuses it there.
fn carries_nsc(data: &[u8]) -> bool {
    const FLAG_GLYPH_INDEX: u8 = 0x01;
    const NSCODEC: u8 = 1;
    let read = || -> Option<bool> {
        let mut r = Reader::new("a ClearCodec rectangle", data);
        let flags = r.u8().ok()?;
        r.u8().ok()?;
        if flags & FLAG_GLYPH_INDEX != 0 {
            r.u16_le().ok()?;
        }
        if r.rest().len() < 12 {
            return Some(false);
        }
        let residual = r.u32_le().ok()? as usize;
        let bands = r.u32_le().ok()? as usize;
        let subcodec = r.u32_le().ok()? as usize;
        r.skip(residual).ok()?;
        r.skip(bands).ok()?;
        let mut section = Reader::new("a ClearCodec subcodec layer", r.bytes(subcodec).ok()?);
        while !section.is_empty() {
            section.skip(8).ok()?;
            let count = section.u32_le().ok()? as usize;
            if section.u8().ok()? == NSCODEC {
                return Some(true);
            }
            section.skip(count).ok()?;
        }
        Some(false)
    };
    read().unwrap_or(false)
}

/// The chroma of the H.264 a pipeline has drawn with ([`Fidelity::h264_chroma`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum H264Chroma {
    /// Full chroma: an AVC444 or AVC444v2 chroma view has come.
    Full,
    /// Half: H.264 with no chroma view yet, AVC420 or AVC444's luma views alone.
    Half,
}

impl H264Chroma {
    /// As the gateway's log and the browser's `hostPicture` name it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Full => "4:4:4",
            Self::Half => "4:2:0",
        }
    }
}

/// Whether an AVC444 or AVC444v2 payload carries a chroma view: its `LC` field, the
/// top two bits of its first word, is 0 (both views) or 2 (the chroma view alone),
/// not 1 (the luma view alone) ([MS-RDPEGFX] 2.2.4.5 and 2.2.4.6). A payload too
/// short to say is taken not to.
fn carries_chroma_view(data: &[u8]) -> bool {
    data.first_chunk::<4>()
        .is_some_and(|info| matches!(u32::from_le_bytes(*info) >> 30, 0 | 2))
}

/// What a pipeline has drawn with so far.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fidelity {
    seen: BTreeSet<Drawn>,
    /// Whether an AVC444 or AVC444v2 chroma view has come.
    chroma_view: bool,
}

impl Fidelity {
    /// Count one draw, and say whether it was made with something not seen before:
    /// a codec, or the first chroma view.
    pub fn saw(&mut self, codec: u16, data: &[u8]) -> bool {
        let drawn = Drawn::of(codec, data);
        let chroma_view = !self.chroma_view
            && matches!(drawn, Drawn::Avc444 | Drawn::Avc444v2)
            && carries_chroma_view(data);
        self.chroma_view |= chroma_view;
        self.seen.insert(drawn) || chroma_view
    }

    /// Whether everything drawn so far is lossless. True of a pipeline that has
    /// drawn nothing, which [`Self::is_empty`] tells apart.
    pub fn lossless(&self) -> bool {
        self.seen.iter().all(|drawn| drawn.lossless())
    }

    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }

    /// Whether anything so far was drawn with H.264, in any of its shapes.
    pub fn h264(&self) -> bool {
        self.seen
            .iter()
            .any(|drawn| matches!(drawn, Drawn::Avc420 | Drawn::Avc444 | Drawn::Avc444v2))
    }

    /// The chroma of the H.264 drawn so far, none where there was no H.264.
    pub fn h264_chroma(&self) -> Option<H264Chroma> {
        match (self.h264(), self.chroma_view) {
            (false, _) => None,
            (true, true) => Some(H264Chroma::Full),
            (true, false) => Some(H264Chroma::Half),
        }
    }

    /// Whether what was drawn is what a host set to Lossless draws with: something,
    /// and nothing but uncompressed, planar and alpha rectangles. A host left at
    /// its default opens with ClearCodec and RemoteFX Progressive, or with H.264
    /// where it was asked for the whole desktop in it.
    pub fn as_lossless_host(&self) -> bool {
        !self.is_empty()
            && self
                .seen
                .iter()
                .all(|drawn| matches!(drawn, Drawn::Uncompressed | Drawn::Planar | Drawn::Alpha))
    }

    /// The codecs drawn with, by name, in a fixed order.
    pub fn names(&self) -> Vec<&'static str> {
        self.seen.iter().map(|drawn| drawn.name()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proto::wire::Writer;

    /// A ClearCodec payload with only a subcodec layer, one subcodec of each id
    /// given, each over a 1×1 rectangle.
    fn clear(glyph: bool, subcodecs: &[u8]) -> Vec<u8> {
        let mut layer = Writer::new();
        for &id in subcodecs {
            layer.zeros(4);
            layer.u16_le(1);
            layer.u16_le(1);
            layer.u32_le(3);
            layer.u8(id);
            layer.zeros(3);
        }
        let layer = layer.finish();
        let mut w = Writer::new();
        w.u8(if glyph { 0x01 } else { 0 });
        w.u8(0);
        if glyph {
            w.u16_le(7);
        }
        w.u32_le(2);
        w.u32_le(0);
        w.u32_le(layer.len() as u32);
        w.zeros(2);
        w.bytes(&layer);
        w.finish()
    }

    #[test]
    fn what_a_host_set_to_lossless_draws_with_is_lossless() {
        let mut fidelity = Fidelity::default();
        assert!(fidelity.saw(gfx::CODEC_PLANAR, &[]));
        assert!(fidelity.saw(gfx::CODEC_UNCOMPRESSED, &[]));
        assert!(!fidelity.saw(gfx::CODEC_PLANAR, &[0x10]));
        assert!(fidelity.lossless());
        assert_eq!(fidelity.names(), ["Uncompressed", "Planar"]);
    }

    #[test]
    fn what_a_default_host_draws_with_is_not() {
        let mut fidelity = Fidelity::default();
        fidelity.saw(gfx::CODEC_CLEARCODEC, &clear(false, &[2, 1]));
        assert!(!fidelity.lossless());
        fidelity.saw(gfx::CODEC_CAPROGRESSIVE, &[]);
        assert_eq!(
            fidelity.names(),
            ["ClearCodec with NSCodec", "RemoteFX Progressive"]
        );
    }

    /// An AVC444v2 payload's first word, `LC` over an empty first stream.
    fn avc444(lc: u32) -> [u8; 4] {
        (lc << 30).to_le_bytes()
    }

    #[test]
    fn avc444v2_is_full_chroma_only_once_a_chroma_view_comes() {
        let mut fidelity = Fidelity::default();
        assert_eq!(fidelity.h264_chroma(), None);
        assert!(fidelity.saw(gfx::CODEC_AVC444_V2, &avc444(1)));
        assert!(!fidelity.saw(gfx::CODEC_AVC444_V2, &avc444(1)));
        assert_eq!(fidelity.h264_chroma(), Some(H264Chroma::Half));
        // The first chroma view is news; the next, alone or beside a luma view, is not.
        assert!(fidelity.saw(gfx::CODEC_AVC444_V2, &avc444(2)));
        assert!(!fidelity.saw(gfx::CODEC_AVC444_V2, &avc444(0)));
        assert_eq!(fidelity.h264_chroma(), Some(H264Chroma::Full));
        assert_eq!(fidelity.names(), ["AVC444v2"]);
    }

    #[test]
    fn both_views_at_once_are_full_chroma_and_avc420_is_half() {
        let mut both = Fidelity::default();
        both.saw(gfx::CODEC_AVC444, &avc444(0));
        assert_eq!(both.h264_chroma(), Some(H264Chroma::Full));
        let mut avc420 = Fidelity::default();
        avc420.saw(gfx::CODEC_AVC420, &avc444(0));
        assert_eq!(avc420.h264_chroma(), Some(H264Chroma::Half));
        let mut short = Fidelity::default();
        short.saw(gfx::CODEC_AVC444_V2, &[0]);
        assert_eq!(short.h264_chroma(), Some(H264Chroma::Half));
    }

    #[test]
    fn clearcodec_is_lossless_only_without_nscodec() {
        assert_eq!(
            Drawn::of(gfx::CODEC_CLEARCODEC, &clear(false, &[0, 2])),
            Drawn::ClearCodec
        );
        assert_eq!(
            Drawn::of(gfx::CODEC_CLEARCODEC, &clear(true, &[2])),
            Drawn::ClearCodec
        );
        assert_eq!(
            Drawn::of(gfx::CODEC_CLEARCODEC, &clear(true, &[0, 1])),
            Drawn::ClearCodecNsc
        );
        // A glyph hit, with no composition header behind it.
        assert_eq!(
            Drawn::of(gfx::CODEC_CLEARCODEC, &[0x03, 0, 7, 0]),
            Drawn::ClearCodec
        );
        assert!(Drawn::ClearCodec.lossless());
        assert!(!Drawn::ClearCodecNsc.lossless());
    }

    #[test]
    fn every_lossy_codec_and_an_unknown_one_is_not_lossless() {
        for codec in [
            gfx::CODEC_CAVIDEO,
            gfx::CODEC_CAPROGRESSIVE,
            gfx::CODEC_CAPROGRESSIVE_V2,
            gfx::CODEC_AVC420,
            gfx::CODEC_AVC444,
            gfx::CODEC_AVC444_V2,
            0x0042,
        ] {
            assert!(
                !Drawn::of(codec, &[]).lossless(),
                "{}",
                gfx::codec_name(codec)
            );
        }
    }

    /// What a Lossless host opened with, against a host at its default asked for
    /// H.264 full screen and by region (2026-11-01).
    #[test]
    fn a_lossless_hosts_opening_is_told_from_a_default_hosts() {
        let opened = |codecs: &[u16]| {
            let mut fidelity = Fidelity::default();
            for &codec in codecs {
                fidelity.saw(codec, &[]);
            }
            fidelity
        };
        let lossless = opened(&[gfx::CODEC_PLANAR, gfx::CODEC_UNCOMPRESSED]);
        assert!(lossless.as_lossless_host() && !lossless.h264());
        let whole = opened(&[gfx::CODEC_AVC444_V2]);
        assert!(!whole.as_lossless_host() && whole.h264());
        // ClearCodec without NSCodec is lossless, but no Lossless host draws with it.
        let region = opened(&[gfx::CODEC_CLEARCODEC]);
        assert!(region.lossless() && !region.as_lossless_host() && !region.h264());
        assert!(
            !Fidelity::default().as_lossless_host(),
            "nothing drawn says nothing"
        );
    }
}
