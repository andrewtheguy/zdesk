//! Global TOML configuration: one `[server]` block and `[[targets]]` profiles.
//! Only the selected config file is read; target credentials remain server-side.
//!
//! One schema, read by two kinds of gateway — see [`Audience`]. The `[[targets]]`
//! half is identical for both, because a target is a target; `[server]` belongs to
//! the one a browser reaches.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use anyhow::Context as _;
use base64::Engine as _;
use bytes::Bytes;
use serde::{Deserialize, Serialize};

use crate::audio::PcmFormat;
#[cfg(feature = "tui")]
use crate::auth::WorkerToken;
use crate::auth::{GatewayAuth, HeaderSecret, SiteLogin};
use crate::language::Language;
use crate::protocol::HostDisplay;
use crate::throughput::MeterConfig;
use crate::vault::{Key, MasterPassword, MasterSection};

/// Remote-desktop protocol of a target. Each has a server-side engine feeding
/// the same browser protocol (docs/architecture.md): `rdp` via the built-in RDP
/// client (src/rdp.rs over src/rdp_client), `vnc` via the built-in RFB client (src/vnc.rs). A Mac is reached
/// with an Apple [`Subtype`], over Apple's own RFB 003.889.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Rdp,
    Vnc,
}

/// A variant of a target's [`Protocol`]: same engine, different dialect at the
/// far end, and different rules about what a target may say.
///
/// Generic by design — a protocol with more than one flavour of server names
/// which one it is talking to here, rather than each protocol growing a key of
/// its own. Which subtypes a protocol accepts is [`ConfigFile::parse`]'s
/// business; every current subtype is `vnc`'s: two describe the same Mac, and one
/// is wlshare.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Subtype {
    /// macOS Screen Sharing in Standard mode, on the wire Apple's viewer uses for
    /// every Mac: RFB 003.889, its AES-128-CBC record layer (see
    /// [`crate::vnc_record`]) and Apple's control messages (see
    /// [`crate::vnc_apple`]), authenticated the way Apple Remote Desktop does: the
    /// credentials are a *macOS account's* and the connection is named to the Mac,
    /// which is what makes it share the screen rather than a login window of its
    /// own (see [`crate::vnc`]). A third-party VNC server that happens to run on a
    /// Mac is not this — it is a plain `vnc` target.
    ///
    /// The Mac's metadata extension lists every attached display, permits selecting
    /// one or their combined desktop, and supplies each display's pixel density.
    /// Apple's native pasteboard is available, and the rectangles are ZRLE.
    ///
    /// With the unofficial [`TargetConfig::virtual_display`], the same session
    /// opens on one of the Mac's virtual displays instead — High Performance's
    /// display and resizing under Standard's picture, a combination Apple's viewer
    /// never offers and zdesk tested against macOS 26 alone.
    Ard,
    /// The same Mac in High Performance Screen Sharing, as Apple's viewer has it:
    /// the same wire as [`Subtype::Ard`] on a virtual display, with the picture as
    /// HEVC and the sound as AAC-ELD over the media
    /// stream Screen Sharing negotiates on the RFB connection and sends over UDP
    /// with SRTP ([`crate::vnc_apple_media`]). ZRLE rectangles are stepped over
    /// unread and never shown; the browser says the screen is not available
    /// until the media stream sends the display's first picture. A stream that
    /// fails ends the session, as it ends Apple's viewer's.
    ///
    /// None of this is documented by Apple: the revision, its record layer and its
    /// control messages, which it shares with [`Subtype::Ard`], its virtual display
    /// handling and its media stream were all reverse engineered, and are only as
    /// correct as the Macs they have been measured against — docs/apple-vnc-889.md
    /// records which, and what is still inferred. A macOS update is free to change
    /// any of it.
    ///
    /// High Performance Screen Sharing uses a virtual display rather than the
    /// Mac's physical displays. This gateway creates each virtual display at
    /// Apple's viewer's canonical 1920×1080-point 2x mode and then asks for the
    /// session's opening size ([`TargetConfig::opening_size`]). Apple's native
    /// pasteboard payloads are carried inside the encrypted record transport.
    /// In a session that follows the window, viewport reports replace the first
    /// of the display's five advertised modes and the Mac answers with its new
    /// layout.
    ///
    /// The picture and the sound go together — the Mac refuses one without the
    /// other, and mutes its own output while the sound leg runs — so a session
    /// always carries sound and the picker offers no choice of it. The sound goes
    /// to the browser as the Mac's own AAC-ELD, never decoded here, and so is the
    /// picture: as the Mac's HEVC ([`Passthrough::AppleMedia`]) to a browser that
    /// decodes it, or as its H.264 ([`Passthrough::AppleH264`]), whichever the
    /// session was started with.
    ArdHighPerformance,
    /// [wlshare](https://github.com/andrewtheguy/wlshare), our own wlroots VNC
    /// server, spoken to as what it is: RFB 3.8 with wlshare's private extensions
    /// listed. Its picture is its own, an H.264 stream of the whole desktop or its
    /// tiles, passed to the browser untouched
    /// ([`crate::vnc`]), the output's pixel density and the compositor's output
    /// list come over extensions of their own, and a session started with sound,
    /// the camera ([`Choices::camera`]) or the microphone ([`Choices::microphone`])
    /// asks for the extensions that carry them.
    ///
    /// The subtype is what lists any of it. A plain `vnc` target pointed at the
    /// same server lists none, and wlshare serves it as it serves any VNC client:
    /// ZRLE, encoded here, at 1x, on the one output it opened with and without
    /// sound. Credentials are a plain target's.
    Wlshare,
}

impl Subtype {
    /// The name as written in the config file.
    pub fn name(self) -> &'static str {
        match self {
            Subtype::Ard => "ard",
            Subtype::ArdHighPerformance => "ard-high-performance",
            Subtype::Wlshare => "wlshare",
        }
    }

    /// Whether the picture and sound come over the media stream.
    pub fn media_stream(self) -> bool {
        match self {
            Subtype::Ard | Subtype::Wlshare => false,
            Subtype::ArdHighPerformance => true,
        }
    }

    /// Whether this subtype is a Mac's: Apple's RFB 003.889, logged in to by one
    /// of the Mac's own logins (SRP in RFB security type 33's envelope, or type 30's
    /// Diffie-Hellman), which is what makes the credentials a macOS account's. Neither a plain `vnc` target nor a
    /// `wlshare` one is.
    pub fn apple(self) -> bool {
        match self {
            Subtype::Ard | Subtype::ArdHighPerformance => true,
            Subtype::Wlshare => false,
        }
    }
}

impl Protocol {
    /// The protocol's standard port, used when a target omits `port`.
    pub fn default_port(self) -> u16 {
        match self {
            Protocol::Rdp => 3389,
            Protocol::Vnc => 5900,
        }
    }

    /// The lowercase name, as written in the config file.
    pub fn name(self) -> &'static str {
        match self {
            Protocol::Rdp => "rdp",
            Protocol::Vnc => "vnc",
        }
    }
}

/// What an Opus encoder is built from. In bits per second because that is
/// libopus's unit.
///
/// Every Opus stream walks its bitrate on the audio socket's lag, how late a
/// ping written ahead of a batch comes back; there is no key to hold it. A
/// link that lags walks the bitrate down toward the floor; a clear stretch
/// walks it back up to [`Self::bitrate_bps`]. The walk is sound-opus's
/// (`sound_opus::walk`), shared with wlshare, and so is its floor, fixed there
/// where a lower rate stops being the same sound. While behind, wave buffers
/// that are pure silence are shed instead of queued — silence is the one
/// content whose loss is free, and dropping it is how the client catches up
/// without a trimmed or resampled note anywhere — and a lag too long to drain
/// that way is skipped, whatever the sound, until it has drained (see
/// [`crate::audio`]). On a `wlshare` target the walk is the same and the
/// encoder is wlshare's, told each rate the walk arrives at; its packets are
/// passed, so no silence is shed, and skipped units leave a gap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioPlan {
    /// The Opus target bitrate — the average the encoder holds to, and the
    /// ceiling of the walk. Always [`AUDIO_BITRATE_KBPS`] in a session; a test
    /// may build a plan at another.
    pub bitrate_bps: i32,
}

impl Default for AudioPlan {
    /// Opus at [`AUDIO_BITRATE_KBPS`], walking down to the floor when the link
    /// is behind.
    fn default() -> Self {
        Self {
            bitrate_bps: AUDIO_BITRATE_KBPS as i32 * 1000,
        }
    }
}

/// Which of wlshare's tiles a session passes, chosen at the picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WlshareTiles {
    /// Its tiles with motion ([`Passthrough::WlshareTilesMotion`]): lossless WebP
    /// where the desktop is still and a video stream of its own, 4:2:0, for each
    /// region that moves, H.264 by the host's hardware encoder where it has one
    /// and libx264 otherwise, every still lossless.
    Motion,
    /// Its lossless tiles ([`Passthrough::WlshareTilesLossless`]): every tile
    /// that changed exact, still or moving, and no stream, a planar bitmap of
    /// its pixels where it is still and a median predictor's residuals of them
    /// where it moves, the browser's lag slowing the updates and nothing else.
    Lossless,
}

/// The codec of wlshare's video, where the picture is its video rather than its
/// tiles, chosen at the picker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WlshareCodec {
    /// H.264 at 4:2:0 ([`Passthrough::WlshareVideo`]), the video of a session
    /// that names no other.
    #[default]
    H264,
    /// The picture at 4:4:4 ([`Passthrough::Wlshare444`]), listed with `WLS4`
    /// beside the video, which names no codec: wlshare codes it as HEVC at
    /// 4:4:4 where the browser decodes that ([`RenderPlan::wlshare_hevc`]) and
    /// its encoding agent codes it, and as H.264 in three planes otherwise, each
    /// frame saying which.
    Yuv444,
}

impl WlshareCodec {
    /// The passthrough that passes the video in this codec.
    pub fn passthrough(self) -> Passthrough {
        match self {
            Self::H264 => Passthrough::WlshareVideo,
            Self::Yuv444 => Passthrough::Wlshare444,
        }
    }

    /// The codec `passthrough` passes the video in, where it passes the video.
    pub fn of(passthrough: Passthrough) -> Option<Self> {
        match passthrough {
            Passthrough::WlshareVideo => Some(Self::H264),
            Passthrough::Wlshare444 => Some(Self::Yuv444),
            _ => None,
        }
    }
}

impl WlshareTiles {
    /// The passthrough that passes these tiles.
    pub fn passthrough(self) -> Passthrough {
        match self {
            Self::Motion => Passthrough::WlshareTilesMotion,
            Self::Lossless => Passthrough::WlshareTilesLossless,
        }
    }

    /// The tiles `passthrough` passes, where it passes any.
    pub fn of(passthrough: Passthrough) -> Option<Self> {
        match passthrough {
            Passthrough::WlshareTilesMotion => Some(Self::Motion),
            Passthrough::WlshareTilesLossless => Some(Self::Lossless),
            _ => None,
        }
    }
}

/// The render choices an engine sees: the target's resolved picture and the
/// passthrough the session was started with, from [`TargetConfig::render_plan`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenderPlan {
    /// The picture is wlshare's own, its video in the codec
    /// [`Self::wlshare_codec`] names or its
    /// tiles ([`Self::wlshare_tiles`]), asked of a `wlshare`
    /// target's server and passed as it comes; otherwise, where no passthrough below
    /// says the picture is the remote's, it is the tiles coded here. A wlshare server
    /// that ignores the listing is coded here too.
    pub wlshare: bool,
    /// wlshare's picture is its tiles rather than its video, which of the three
    /// chosen at the picker, asked of the server and passed as it comes. Set only
    /// with [`Self::wlshare`].
    pub wlshare_tiles: Option<WlshareTiles>,
    /// The codec wlshare's video is asked for in, chosen at the picker, and
    /// passed as it comes: H.264 at 4:2:0, or the picture at 4:4:4.
    /// Of no weight but with [`Self::wlshare`], and H.264 wherever
    /// [`Self::wlshare_tiles`] is set.
    pub wlshare_codec: WlshareCodec,
    /// The picture at 4:4:4 is asked for as HEVC too (`WLH4`), which wlshare
    /// codes it as where its encoding agent, on a Mac, codes HEVC, and as H.264
    /// in three planes otherwise: the browser decodes HEVC at 4:4:4, in its own
    /// decoder with its colour whole or in the page's WebAssembly one this
    /// gateway serves ([`Decoders::wlshare_hevc`]). Set only with [`Self::wlshare_codec`] at
    /// [`WlshareCodec::Yuv444`], never for the tiles, whose moving regions are
    /// H.264.
    pub wlshare_hevc: bool,
    /// The Mac's picture passes as it came, its HEVC:
    /// [`Passthrough::AppleMedia`], chosen at the picker. None of the fields
    /// above reach such a picture.
    pub apple_media: bool,
    /// The Mac is asked for H.264 instead, which passes as it came:
    /// [`Passthrough::AppleH264`], chosen at the picker. Never set with
    /// [`Self::apple_media`], and none of the fields above reach it either.
    pub apple_h264: bool,
    /// The browser takes the Mac's HEVC as well ([`Decoders::takes`]), which a
    /// session passing the H.264 suggests where the Mac sends no picture of a
    /// display ([`crate::protocol::ServerMsg::PictureWithheld`]). Never set
    /// without [`Self::apple_h264`].
    pub hevc_instead: bool,
    /// A Standard Mac's picture, in the quality the Mac is asked for, on every
    /// session of an `ard` target and no other: Adaptive, the Mac's own picture
    /// passed as it came for the browser to decode ([`Passthrough::AppleAdaptive`],
    /// chosen at the picker), which none of the fields above reach; or Full, the
    /// Mac's lossless zlib inflated here and coded as the tiles, lossless PNGs, as
    /// any picture coded here is. Either one, on one screen at a time or on
    /// Combined Display.
    pub apple_standard: Option<StandardQuality>,
    /// A Standard Mac's Combined Display, every screen at once
    /// ([`StandardView::Combined`]), in either of the Mac's qualities
    /// ([`Self::apple_standard`]), as Apple's viewer shows it in either. Over
    /// screens of different densities the Mac sends each screen's own pixels,
    /// drawn at the screen's points by the page's mosaic; the Full quality,
    /// decoded here, is composed here instead for a browser no denser than any
    /// screen, so a denser screen costs the link only what the browser shows
    /// ([`crate::combined`]). The Adaptive picture, which nothing here decodes,
    /// is always the page's to compose.
    pub apple_combined: bool,
    /// An RDP host's graphics pipeline passes as it came, for the browser to
    /// compose: [`Passthrough::RdpGraphics`], in every session of a target with the
    /// pipeline on, which is never composed here. None of the fields above reach
    /// it: such a session encodes nothing, and a host that draws no pipeline ends
    /// it ([`crate::rdp_client::Connect::egfx`]).
    pub rdp_graphics: bool,
    /// The host may draw with H.264 on that passed pipeline, for the browser to
    /// decode: [`Pipeline::h264`], in a session that passes the pipeline
    /// to a browser that decodes it ([`Decoders::draws`]). Never set without
    /// [`Self::rdp_graphics`].
    pub rdp_h264: bool,
    /// That H.264 is the whole desktop ([`Pipeline::AdaptiveDesktop`]), which is
    /// passed as a video stream, one surface's units at a time, and not as the
    /// pipeline: the host draws nothing else, so the page composes nothing and
    /// decodes the stream as it does wlshare's, starting again at a keyframe the
    /// host is asked for. Never set without [`Self::rdp_h264`].
    pub rdp_video: bool,
    /// The host is told the page keeps the small bitmap cache, 16 MiB rather than
    /// 100 ([`Decoders::tight_memory`]): a page with less memory than a desktop's
    /// holds what it caches in its own. Never set without [`Self::rdp_graphics`].
    pub rdp_small_cache: bool,
}

/// A remote's own stream, passed to the browser as it came instead of decoded
/// here and coded as the tiles. Which a target has to pass is its type's to say
/// ([`TargetConfig::offers`]); which a session passes is chosen at the picker
/// ([`Choices::passthrough`]) where [`Self::chosen`] says it is, and otherwise
/// it passes in every session not started with another
/// ([`TargetConfig::passthrough`]).
///
/// The stream is the remote's own, coded and paced by the remote: nothing of this
/// gateway's configuration reaches it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Passthrough {
    /// An RDP host's graphics pipeline, its commands out of their bulk compression,
    /// for the page to compose. Passed in every session of an `rdp` target with its
    /// pipeline on: the gateway composes no pipeline, so a browser that cannot is
    /// turned away ([`TargetConfig::beyond`]).
    ///
    /// The pipeline is drawn against what the client already holds — its surfaces,
    /// its cache slots, each codec's own caches — so a browser that comes back has
    /// nothing a running session can be resumed onto: a reattach reconnects the
    /// host instead.
    ///
    /// The compositor the page runs is the gateway's own and is
    /// unit tested as it is there, and what is passed is checked against a real
    /// host, by the probe, by a headless browser and by hand. That is a physical
    /// Windows 11 computer, from a desktop browser and from a mobile browser on iOS, with sound
    /// and the clipboard beside it;
    /// the camera and the microphone ([`Choices::camera`], [`Choices::microphone`])
    /// beside it have not been tried.
    RdpGraphics,
    /// A High Performance Mac's picture as its HEVC, Range Extensions 4:4:4.
    /// Offered by `ard-high-performance` beside its H.264. The Mac's sound is not
    /// part of the choice: its AAC-ELD is passed in every session.
    AppleMedia,
    /// A High Performance Mac's picture as H.264, which it sends where its offer
    /// names no HEVC ([`crate::vnc_apple_media::Codec::H264`]): High profile,
    /// 4:2:0. Offered by `ard-high-performance` beside the HEVC, and passed to
    /// any browser: none is asked whether it decodes it, so one that does not
    /// finds out from its decoder.
    AppleH264,
    /// A Standard Mac's picture as Apple's viewer's Adaptive quality has it:
    /// the Mac's 8×8 tiles (`0x3f3`), which it codes coarsely first and refines
    /// as the connection lets it, for the page to decode
    /// (`frontend/wasm/apple-adaptive`). Offered by `ard`, and the one picture of a Standard
    /// Mac's that is passed: it is Apple's own format, which nothing here decodes.
    /// A session that does not choose it is sent the Mac's Full quality, plain
    /// RFB zlib, inflated here and coded as the tiles
    /// ([`StandardQuality::Full`]).
    ///
    /// Every rectangle is drawn against what the ones before it left, the page's
    /// tile cache among it, so a browser that comes back has nothing a running
    /// session can be resumed onto: a reattach reconnects the Mac instead.
    AppleAdaptive,
    /// wlshare's H.264 of the whole desktop, 4:2:0, its quality and then its frame
    /// rate walked on the browser's link and refined once the desktop stops, which
    /// fits any link and is never lossless. Offered by a `wlshare` target
    /// beside its three tiles, and passed in every session not started with them: the
    /// subtype's picture where none is named. Passed to any browser, as a Mac's
    /// H.264 is: none is asked whether it decodes it, and the picker greys it where
    /// the page's own decoder refuses it.
    WlshareVideo,
    /// wlshare's video at 4:4:4 (alpha), a colour sample for every pixel, so
    /// text keeps the colour the video's 4:2:0 halves. The choice names no
    /// codec, and wlshare codes it as H.264 in three planes: each of the
    /// picture's planes, `Y`, `U` and `V`, an H.264 stream at 4:2:0 of its own,
    /// by the host's hardware H.264 encoder where it has one and libx264
    /// otherwise, or on wlshare's encoding agent where the host delegates to
    /// one, walked and refined as that video is. A frame with no colour change
    /// in it is `Y`'s alone. Or, for a browser that decodes HEVC at 4:4:4
    /// ([`RenderPlan::wlshare_hevc`]), as HEVC, where that agent is on a Mac,
    /// whose hardware codes it. Offered by a `wlshare` target beside its video
    /// and its tiles, and chosen at the picker. Passed to any browser: the page
    /// decodes each plane with a `VideoDecoder` of its own and puts the three
    /// together in WebGL, and the picker greys it where it cannot; HEVC it
    /// decodes as it does a Mac's.
    #[serde(rename = "wlshare-444")]
    Wlshare444,
    /// wlshare's tiles with motion: the desktop as lossless WebP where it is still and an
    /// H.264 stream of its own, 4:2:0, for each region that moves, passed as they come
    /// for the page to decode and sent lossless again once it stops. Offered by a
    /// `wlshare` target beside its video and its lossless tiles, and chosen at the
    /// picker: wlshare's picture for a link with room to spare, one that ends lossless,
    /// for several times the video's bytes. Its regions are held at wlshare's dial.
    WlshareTilesMotion,
    /// wlshare's lossless tiles (experimental): every tile that changed exact,
    /// still or moving, and no stream, the browser's lag slowing the updates and
    /// never what a tile shows. What is still is RDP's planar codec of its pixels,
    /// as a Windows host draws its pipeline under its Lossless policy, in one zstd
    /// stream across the session; what moves is the residuals of JPEG-LS's median
    /// predictor over green, red less green and blue less green. Decoded by this
    /// page's own module, the one that composes an RDP host's pipeline. Offered
    /// and chosen as its tiles with motion are: for a LAN, many times the video's
    /// bytes where the desktop moves.
    WlshareTilesLossless,
}

/// A Standard Mac's picture, in the quality Apple's viewer's menu names, which is
/// the framebuffer encoding the Mac is asked for ahead of the rest
/// ([`crate::vnc_apple::encodings`]), and which the Mac then sends alone. Every
/// session of an `ard` target has one ([`RenderPlan::apple_standard`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum StandardQuality {
    /// The Mac's 8×8 tiles (`0x3f3`), passed as they came for the page to decode:
    /// [`Passthrough::AppleAdaptive`], chosen at the picker.
    Adaptive,
    /// RFB's zlib (encoding 6), the Mac's pixels deflated lossless as one stream
    /// across the session, inflated here ([`crate::vnc_encodings::Payload::Zlib`])
    /// and coded as the tiles, PNGs of the same lossless pixels: the quality of
    /// every session that does not choose Adaptive, on one screen at a time and on
    /// Combined Display alike.
    Full,
}

impl Passthrough {
    /// The name as the browser reads it, on `/api/targets` and in a session's
    /// status.
    pub fn name(self) -> &'static str {
        match self {
            Self::RdpGraphics => "rdp-graphics",
            Self::AppleMedia => "apple-media",
            Self::AppleH264 => "apple-h264",
            Self::AppleAdaptive => "apple-adaptive",
            Self::WlshareVideo => "wlshare-video",
            Self::Wlshare444 => "wlshare-444",
            Self::WlshareTilesMotion => "wlshare-tiles-motion",
            Self::WlshareTilesLossless => "wlshare-tiles-lossless",
        }
    }

    /// Whether a session passes it only where it was chosen at the picker. A High
    /// Performance Mac's HEVC and its H.264 are a choice of one from two, either
    /// passed in every session, a Standard Mac's Adaptive picture is a choice
    /// against the tiles coded here, and wlshare's video at 4:4:4 and its two tiles against its video; an RDP
    /// host's pipeline is the only one, as the gateway composes none, and wlshare's
    /// video is the picture of every session that chose no other.
    pub fn chosen(self) -> bool {
        match self {
            Self::RdpGraphics | Self::WlshareVideo => false,
            Self::AppleMedia
            | Self::AppleH264
            | Self::AppleAdaptive
            | Self::Wlshare444
            | Self::WlshareTilesMotion
            | Self::WlshareTilesLossless => true,
        }
    }

    /// Whether a session that passes it can be resumed by a browser that comes
    /// back. A stream drawn against what the browser already holds cannot: the
    /// browser that comes back holds none of it, so it is given a session that
    /// starts ([`crate::session::SessionManager::attach`]).
    pub fn resumes(self) -> bool {
        match self {
            Self::RdpGraphics | Self::AppleAdaptive => false,
            // wlshare starts over at a keyframe, or sends the whole desktop again.
            Self::AppleMedia
            | Self::AppleH264
            | Self::WlshareVideo
            | Self::Wlshare444
            | Self::WlshareTilesMotion
            | Self::WlshareTilesLossless => true,
        }
    }

    /// What is passed, for a card and for a refusal.
    pub fn stream(self) -> &'static str {
        match self {
            Self::RdpGraphics => "the host's graphics pipeline",
            Self::AppleMedia => "the Mac's HEVC",
            Self::AppleH264 => "the Mac's H.264",
            Self::AppleAdaptive => "the Mac's Adaptive picture",
            Self::WlshareVideo => "wlshare's H.264 video",
            Self::Wlshare444 => "wlshare's video at 4:4:4",
            Self::WlshareTilesMotion => "wlshare's tiles with motion",
            Self::WlshareTilesLossless => "wlshare's lossless tiles",
        }
    }
}

/// Which choices the picker shows under a target: what its type has to offer, from
/// [`TargetConfig::offers`]. One that is not offered has no row there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offers {
    /// Whether the window can drive the desktop's size ([`Sizing::Window`]).
    pub resize: bool,
    /// Whether the remote's sound is a choice. False both where there is none to
    /// take and where it is always carried, as on `ard-high-performance`.
    pub audio: bool,
    /// The streams this target can pass untouched, in the picker's order: none,
    /// the one, or two, a High Performance Mac's HEVC and H.264, or four,
    /// wlshare's video and three tiles.
    pub passthrough: &'static [Passthrough],
    /// Whether where the second virtual display sits is a choice
    /// ([`Placement`]): on a target that asks for two of a host that is told
    /// where each is.
    pub placement: bool,
    /// Whether how the host draws the graphics pipeline is a choice
    /// ([`Pipeline`]): on an RDP target with the pipeline on.
    pub pipeline: bool,
    /// Whether the session's view of a Standard Mac's screens is a choice
    /// ([`StandardView`]): on `ard` sharing its physical displays.
    pub standard_view: bool,
    /// Whether offering the remote this browser's camera is a choice
    /// ([`Choices::camera`]): on `rdp`, over MS-RDPECAM, and on `wlshare`, over
    /// its camera extension. Neither Apple's Screen Sharing nor a VNC server read
    /// as a plain one has anywhere to put one.
    pub camera: bool,
    /// Whether offering the remote this browser's microphone is a choice
    /// ([`Choices::microphone`]): on `rdp`, over MS-RDPEAI, and on `wlshare`, over
    /// its microphone extension, and nowhere else, as the camera.
    pub microphone: bool,
}

/// What whoever started a session chose under its target at the picker, carried by
/// [`crate::protocol::ClientMsg::Connect`]. They hold for the life of the session:
/// the slot keeps them beside the target, and no other browser is given them.
///
/// Each is refused on a target that does not offer it
/// ([`TargetConfig::accepts`]). The size is always named, since which one a
/// session has is the browser's to say and never this end's to assume; sound and
/// passthrough are taken only where they are named.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Choices {
    /// How the desktop is sized.
    pub size: Sizing,
    /// Whether the remote's sound is taken, and what it is sent to the browser
    /// as. RDP negotiates it at connect (MS-RDPEA); a `wlshare` target lists
    /// wlshare's audio extension, Opus or FLAC on the RFB connection
    /// ([`crate::vnc_audio`]). At [`Sound::Off`] neither is asked, so the host keeps
    /// playing where it did. Packets are sent only while the attached browser
    /// subscribes, which is what its Mute and Unmute change.
    #[serde(default)]
    pub audio: Sound,
    /// The [`Passthrough`] of the target's to pass, by its name, where which is a
    /// choice ([`Passthrough::chosen`]), as on `ard-high-performance`, which
    /// refuses a session that names none, and on `wlshare`, whose video is the
    /// picture of a session that names none; one that passes in every session is
    /// passed whatever this says ([`TargetConfig::passthrough`]).
    #[serde(default)]
    pub passthrough: Option<Passthrough>,
    /// Where the second virtual display sits.
    #[serde(default)]
    pub placement: Placement,
    /// How the host draws the graphics pipeline. Adaptive H.264 is started only
    /// by a browser that said it decodes it ([`Decoders::draws`]), and a
    /// session whose host turns out to draw none ends with an error rather than
    /// going on without it ([`crate::rdp_client`]).
    #[serde(default)]
    pub pipeline: Pipeline,
    /// How a Standard Mac's screens are shown: one at a time, or all at once as
    /// Combined Display, either in the Mac's Adaptive picture passed or its Full
    /// quality's tiles. Screen Sharing Standard's alone: no other target has a
    /// combined view.
    #[serde(default, rename = "standardView")]
    pub standard_view: StandardView,
    /// Offer the remote a redirected camera whose frames are this browser's:
    /// MS-RDPECAM on RDP, and on a `wlshare` target the wlshare camera extension
    /// ([`crate::vnc_camera`]), listed the way its audio extension is. Refused on a
    /// plain `vnc` target and on both Apple subtypes ([`Offers::camera`]).
    ///
    /// **Experimental.** The socket's session rules and message encodings are
    /// unit tested, both wires are checked, and the wlshare path has container
    /// coverage. The RDP redirection itself is exercised only against a real
    /// Windows host, because only a host that creates the
    /// `RDCamera_Device_Enumerator` channel — a workstation, or a Windows Server
    /// carrying the Remote Desktop Session Host role — has anywhere to redirect
    /// a camera to.
    ///
    /// The device itself appears when the session's browser opens `/ws/camera`,
    /// which it does as a session started with this connects; a session with no
    /// such browser gives the remote nothing. The browser encodes H.264 and the gateway passes it
    /// through, so there is no codec choice beside this one.
    #[serde(default)]
    pub camera: bool,
    /// Offer the remote this browser's microphone: MS-RDPEAI on RDP, and on a
    /// `wlshare` target the wlshare microphone extension ([`crate::vnc_mic`]),
    /// listed the way [`Self::camera`]'s is, and refused where it is
    /// ([`Offers::microphone`]). Experimental, like the camera.
    ///
    /// The recording device is fed by the session's browser over `/ws/mic`, which it
    /// opens as a session started with this connects, as [`Self::camera`]'s. The
    /// browser sends speech-grade Opus and the gateway decodes it to
    /// the PCM the host records in, so there is no codec or quality choice beside
    /// this one.
    #[serde(default)]
    pub microphone: bool,
    /// Ask a High Performance Mac whose picture is passed for one tile, each
    /// picture the whole display, and not the four strips a session passing the
    /// HEVC is offered ([`crate::vnc_apple_media::Receive`]); the H.264 is
    /// offered whole anyway. No picker names it: it is a probe's, for a capture
    /// or a comparison of the two on one gateway. Refused where no Mac's picture
    /// is passed.
    #[serde(default)]
    pub whole: bool,
}

impl Choices {
    /// Whether the client's window drives the desktop's size.
    pub fn resize(self) -> bool {
        self.size == Sizing::Window
    }
}

/// Where the second of two virtual displays sits against the first:
/// [`Choices::placement`], on a target that offers it ([`Offers::placement`]).
///
/// An RDP host is told each monitor's position, in the connect-time monitor data
/// and in every layout after, so it arranges the two as asked: a window dragged
/// over that edge of the first display arrives on the second. Beside the first
/// the two are top-aligned, and above or below it left-aligned. A High
/// Performance Mac places its second display itself, on the right, and offers
/// no choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Placement {
    #[default]
    Right,
    Left,
    Top,
    Bottom,
}

impl Placement {
    /// Where the second monitor's corner is against the first's, the first being
    /// `first` in size and the second `second`: what a monitor's position is
    /// stated relative to ([MS-RDPBCGR] 2.2.1.3.6.1, [MS-RDPEDISP] 2.2.2.2.1).
    pub fn second_corner(self, first: (u32, u32), second: (u32, u32)) -> (i32, i32) {
        let signed = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
        match self {
            Self::Right => (signed(first.0), 0),
            Self::Left => (-signed(second.0), 0),
            Self::Top => (0, -signed(second.1)),
            Self::Bottom => (0, signed(first.1)),
        }
    }

    /// The desktop two monitors of these sizes make: their union.
    pub fn union(self, first: (u32, u32), second: (u32, u32)) -> (u32, u32) {
        match self {
            Self::Right | Self::Left => (first.0.saturating_add(second.0), first.1.max(second.1)),
            Self::Top | Self::Bottom => (first.0.max(second.0), first.1.saturating_add(second.1)),
        }
    }
}

/// How a Standard Mac's screens are shown: [`Choices::standard_view`], on `ard`
/// sharing its physical displays ([`Offers::standard_view`]), and on no other
/// target: Combined Display is Screen Sharing Standard's alone. Chosen at the
/// picker and held for the session, never switched between mid-session: each is a
/// picture of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum StandardView {
    /// One screen at a time, the main one first, the others in the display menu:
    /// the Mac's Adaptive picture passed where it was chosen beside it, and
    /// otherwise its Full quality inflated here and sent as the tiles
    /// ([`StandardQuality`]).
    #[default]
    One,
    /// Every screen at once, as Apple's viewer's Combined Display has them, its
    /// screens drawn at their points ([`RenderPlan::apple_combined`]), in the
    /// picture chosen beside it, as one screen at a time is ([`StandardQuality`]).
    /// The display menu offers no single screen.
    Combined,
}

/// How the host draws a session's graphics pipeline (MS-RDPEGFX): [`Choices::pipeline`],
/// on an RDP target with the pipeline on ([`Offers::pipeline`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pipeline {
    /// With the pipeline's codecs other than H.264.
    #[default]
    HighQuality,
    /// BETA. The whole desktop in H.264 (`AVC_THINCLIENT`, MS-RDPEGFX
    /// 2.2.3.6), which a Windows host answers in AVC444v2, rate-controlled by the
    /// host to the page's link.
    ///
    /// The session takes part in the host's network detection, says it takes no
    /// UDP, which is what has the host act on it, and answers the detection at the
    /// page's pace. For such a client the host rate-controls its H.264 to the
    /// page's link: behind a 1 Mbit/s page it drew 17.5 frames a second at 6.4 KB,
    /// where without the detection it held 13 at 9.6 KB, and over a LAN it draws at
    /// its finest quality.
    AdaptiveDesktop,
    /// ALPHA. As [`Self::AdaptiveDesktop`], with H.264 only for the parts of
    /// the desktop that move like video, a player or a scrolling page, and the
    /// rest as [`Self::HighQuality`] draws it, in the same frames. Text stays sharp, but most of what the
    /// host draws is then RemoteFX Progressive, which it does not rate-control:
    /// behind a 1 Mbit/s page it drew 4.4 frames a second at 25.7 KB, 0.56 s
    /// behind, where the whole desktop drew 17.5 at 6.4 KB.
    AdaptiveRegion,
}

impl Pipeline {
    /// Whether the host may draw with H.264.
    pub fn h264(self) -> bool {
        matches!(self, Self::AdaptiveDesktop | Self::AdaptiveRegion)
    }
}

/// Whether a session takes the remote's sound, and what that sound is sent to the
/// browser as: [`Choices::audio`], on a target that offers it ([`Offers::audio`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Sound {
    /// The remote is asked for none.
    #[default]
    Off,
    /// At the rate the audio keys hold: an RDP host's PCM encoded here, or
    /// wlshare's own Opus packets, coded there at that rate, passed as they came.
    Opus,
    /// Lossless: wlshare's own FLAC frames passed as they came, or an RDP
    /// host's PCM coded as FLAC here by `sound_flac`'s own encoder, decoded by
    /// the browser's own decoder either way, which Safari's does not. The
    /// uncompressed rate less a third or so, about a megabit a second of music,
    /// with no walk under it: for a link with room.
    Flac,
}

/// How a session's desktop is sized: at a size it keeps, or by the client's
/// window. The picker shows the size a session will have before Start.
///
/// Which are offered depends on the target and on the client. A target the
/// window cannot drive ([`Offers::resize`]) has [`Self::Target`] alone. One it
/// can drive offers a client with a window to follow, a desktop browser or a
/// tablet, [`Self::Window`], and beside it [`Self::Target`] where the operator
/// configured a size; it offers a phone, whose window is no desktop's shape,
/// [`Self::Target`] and, where a size is configured, [`Self::BuiltIn`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Sizing {
    /// The target's size, kept for the session: its configured
    /// [`TargetConfig::size`], or [`DEFAULT_SIZE`] where it has none.
    #[default]
    Target,
    /// [`DEFAULT_SIZE`], kept for the session, on a target that configures
    /// another.
    #[serde(rename = "default")]
    BuiltIn,
    /// The client's window drives the size, and the configured one is not used. A
    /// desktop client reports every window change; a tablet asks once for its
    /// screen. There is no client-side mode or manual resize command beside it.
    ///
    /// Density is not this choice's: every session opens at the client's density
    /// and follows it across screens, at a kept size too, wherever the wire can
    /// restate it live. An RDP resize is the graphics pipeline's, so a target
    /// with `egfx = false` does not offer it, and keeps the density it connected at.
    ///
    /// On a virtual display — `ard-high-performance`, or `ard` with
    /// [`TargetConfig::virtual_display`] — the setup descriptor always enables the
    /// Mac's dynamic geometry; this decides only whether the window keeps driving
    /// it after the open. Standard `ard` without one does not offer it, because it
    /// exposes physical displays. Neither does a plain `vnc` target, which is
    /// shown at its server's own size ([`TargetConfig::sized`]).
    Window,
}

/// A choice made for a target whose type does not offer it.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("target {target:?} does not offer {choice}")]
pub struct NotOffered {
    pub target: String,
    pub choice: &'static str,
}

/// What the attached browser said it can take, from its session socket
/// ([`crate::ws`]): the questions the page asks once at load and states on every
/// session socket it opens. The first two say which passthrough this browser can
/// be served (H.264, a Mac's or wlshare's, is served to any: the page greys it where
/// its own decoder refuses it, and the gateway is not told), which is what the picker
/// greys a choice by, what keeps it from starting a target that passes in every
/// session, and what ends a session whose owner comes back unable to take its own
/// ([`TargetConfig::beyond`]). The rest turn no session away: they decide only how
/// a stream the browser is sent is coded, and what the remote is told of this
/// browser's memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Decoders {
    /// Whether it decodes a High Performance Mac's picture, the HEVC, Range
    /// Extensions 4:4:4 ([`Passthrough::AppleMedia`]): in the browser's own
    /// decoder, or, where that refuses it, in the page's WebAssembly one this
    /// gateway serves ([`Self::stated`]).
    pub apple_media: bool,
    /// Whether it is asked for wlshare's picture at 4:4:4 as HEVC
    /// ([`RenderPlan::wlshare_hevc`]): it decodes that HEVC where it
    /// decodes a Mac's ([`Self::apple_media`]), and keeps its colour there. A
    /// browser's own decoder may take HEVC at 4:4:4 and hand each picture back
    /// at 4:2:0, as WebKit's does before its 327385@main, where three planes of
    /// H.264 keep the colour; the page's decoder keeps it.
    pub wlshare_hevc: bool,
    /// Whether it composes an RDP host's graphics pipeline
    /// ([`Passthrough::RdpGraphics`]): the page's compositor needs shared memory,
    /// so a cross-origin isolated page, and a WebGL 2 canvas to present on.
    pub rdp_graphics: bool,
    /// Whether it decodes the H.264 an RDP host draws regions of that pipeline
    /// with ([`Pipeline::AdaptiveRegion`]): a `VideoDecoder` that takes it and
    /// hands its pictures into the compositor's memory. A browser that says no is
    /// not started a session that chose it
    /// ([`crate::session::ConnectError::NoH264`]).
    pub rdp_h264: bool,
    /// Whether it decodes an RDP host's H.264 of the whole desktop
    /// ([`Pipeline::AdaptiveDesktop`]), which is passed as a video stream and
    /// composed by nothing ([`RenderPlan::rdp_video`]): a `VideoDecoder` that
    /// takes it, and none of what composing needs. Refused as
    /// [`Self::rdp_h264`] is.
    pub rdp_video: bool,
    /// Whether its page has less memory than a desktop's: an iPhone or an iPad,
    /// or a browser that reports 4 GB or less (`tightMemory` in
    /// `frontend/src/memoryBudget.ts`). Turns no session away; an RDP host is
    /// told the small bitmap cache ([`RenderPlan::rdp_small_cache`]).
    pub tight_memory: bool,
}

impl Decoders {
    /// What a browser stated on its session socket, as this gateway reads it.
    /// `native_hevc` is whether its own decoder takes a Mac's HEVC, and
    /// `page_hevc` whether its page runs the software HEVC decoder, which counts
    /// where this gateway serves that decoder (`serves_hevc`): a page whose own
    /// decoder refuses the HEVC then decodes it there, and the gateway is not told
    /// which. `hevc_444` is whether the browser's own decoder hands HEVC at 4:4:4
    /// back with its colour whole, which wlshare's is asked for by
    /// ([`Self::wlshare_hevc`]) where that decoder is the one that takes it.
    #[allow(clippy::too_many_arguments)]
    pub fn stated(
        native_hevc: bool,
        page_hevc: bool,
        serves_hevc: bool,
        hevc_444: bool,
        rdp_graphics: bool,
        rdp_h264: bool,
        rdp_video: bool,
        tight_memory: bool,
    ) -> Self {
        let apple_media = native_hevc || (page_hevc && serves_hevc);
        Self {
            apple_media,
            wlshare_hevc: apple_media && (hevc_444 || !native_hevc),
            rdp_graphics,
            rdp_h264,
            rdp_video,
            tight_memory,
        }
    }

    /// Whether it decodes the H.264, if any, an RDP host draws `pipeline` with.
    pub fn draws(self, pipeline: Pipeline) -> bool {
        match pipeline {
            Pipeline::HighQuality => true,
            Pipeline::AdaptiveDesktop => self.rdp_video,
            Pipeline::AdaptiveRegion => self.rdp_h264,
        }
    }

    /// Whether it takes `passthrough` drawn as `pipeline` says: as
    /// [`Self::takes`], but for an RDP host's pipeline drawn whole in H.264,
    /// which is passed as video and composed by nothing
    /// ([`RenderPlan::rdp_video`]), and is taken by a browser that decodes it.
    pub fn takes_drawn(self, passthrough: Passthrough, pipeline: Pipeline) -> bool {
        match (passthrough, pipeline) {
            (Passthrough::RdpGraphics, Pipeline::AdaptiveDesktop) => {
                self.rdp_graphics || self.rdp_video
            }
            _ => self.takes(passthrough),
        }
    }

    /// Whether this browser can be served `passthrough`.
    pub fn takes(self, passthrough: Passthrough) -> bool {
        match passthrough {
            Passthrough::AppleMedia => self.apple_media,
            // H.264, a Mac's or wlshare's, the whole desktop, its planes or its
            // moving regions: the gateway is not told, and the page greys each
            // where its decoder refuses it.
            Passthrough::AppleH264
            | Passthrough::WlshareVideo
            | Passthrough::Wlshare444
            | Passthrough::WlshareTilesMotion => true,
            // The page decodes it in WebAssembly, which every page that starts has.
            Passthrough::AppleAdaptive => true,
            // Decoded by the module that composes the pipeline, on its threads.
            Passthrough::RdpGraphics | Passthrough::WlshareTilesLossless => self.rdp_graphics,
        }
    }
}

#[cfg(test)]
impl Decoders {
    /// A browser that takes every passthrough, for tests about everything else.
    pub const ALL: Self = Self {
        apple_media: true,
        wlshare_hevc: true,
        rdp_graphics: true,
        rdp_h264: true,
        rdp_video: true,
        tight_memory: false,
    };
}

impl RenderPlan {
    /// Whether a browser that comes back can be given this plan's running session
    /// ([`Passthrough::resumes`]).
    pub fn resumes(&self) -> bool {
        // The whole desktop in H.264 is a stream that starts again at a keyframe.
        self.rdp_video || self.passthrough().is_none_or(Passthrough::resumes)
    }

    /// The stream this plan passes untouched, if any.
    pub fn passthrough(&self) -> Option<Passthrough> {
        if self.apple_media {
            Some(Passthrough::AppleMedia)
        } else if self.apple_h264 {
            Some(Passthrough::AppleH264)
        } else if self.apple_standard == Some(StandardQuality::Adaptive) {
            Some(Passthrough::AppleAdaptive)
        } else if self.rdp_graphics {
            Some(Passthrough::RdpGraphics)
        } else if let Some(tiles) = self.wlshare_tiles {
            Some(tiles.passthrough())
        } else if self.wlshare {
            Some(self.wlshare_codec.passthrough())
        } else {
            None
        }
    }

    /// This plan in one line, for the client's session card.
    ///
    /// The resolved plan rather than the config keys: what a target *does* is the
    /// plan its keys collapse to, defaults included, and a description built from
    /// the keys would restate the file while the picture did something the reader
    /// has to derive. Each picture has one way to be coded, so the card names the
    /// picture and nothing more.
    pub fn describe(&self) -> String {
        if let Some(tiles) = self.wlshare_tiles {
            return match tiles {
                WlshareTiles::Motion => "tiles with motion",
                WlshareTiles::Lossless => "lossless tiles",
            }
            .to_owned();
        }
        if self.wlshare {
            return match self.wlshare_codec {
                WlshareCodec::H264 => "H.264 video",
                WlshareCodec::Yuv444 => "video at 4:4:4",
            }
            .to_owned();
        }
        if self.rdp_video {
            return "the host's H.264 of the whole desktop, passed through".to_owned();
        }
        if let Some(passthrough) = self.passthrough() {
            let combined = if self.apple_combined {
                "Combined Display, "
            } else {
                ""
            };
            let h264 = if self.rdp_h264 { " with H.264" } else { "" };
            return format!("{combined}{}{h264}, passed through", passthrough.stream());
        }
        if self.apple_combined {
            return "Combined Display, tiles".to_owned();
        }
        if self.apple_standard.is_some() {
            return "the Mac's Full quality, tiles".to_owned();
        }
        "tiles".to_owned()
    }
}

/// One `[[targets]]` profile: a remote machine plus its credentials.
///
/// Credentials live here (server-side) and are used during the target protocol's
/// authentication handshake.
/// They are never sent to the browser — see docs/architecture.md.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TargetConfig {
    /// Unique profile name; shown in the post-login target picker and selected
    /// there by the browser. What it may hold is [`check_target_name`]'s.
    pub name: String,
    /// Remote-desktop protocol: `"rdp"` or `"vnc"`. Required — each target must
    /// say what it speaks.
    pub protocol: Protocol,
    /// Which flavour of [`Self::protocol`] the far end is, when the protocol has
    /// more than one: `subtype = "ard"` on a `vnc` target is Apple Screen
    /// Sharing Standard mode. Unset means the protocol's ordinary form.
    ///
    /// Declared rather than sniffed from the credentials, because the two
    /// dialects want different ones and guessing which was meant is how a
    /// perfectly good password ends up authenticating nobody — see
    /// [`Subtype`]. Validated against the protocol in
    /// [`ConfigFile::parse`].
    #[serde(default)]
    pub subtype: Option<Subtype>,
    /// Target host.
    pub host: String,
    /// Target port. Omitted (or 0) means the protocol's standard port
    /// (3389 for RDP, 5900 for VNC) — normalized in [`ConfigFile::parse`].
    #[serde(default)]
    pub port: u16,
    /// QA. A [`zdesk_relay`] to reach the Mac through, as `host:port`, for a Mac
    /// this gateway cannot reach itself, such as a virtual Mac behind its host's
    /// NAT: [`Self::host`] and [`Self::port`] are then the Mac as the relay
    /// reaches it. The gateway only connects out to the relay's one port, the
    /// session on one connection and the media stream's UDP framed on another,
    /// so nothing has to be opened towards the gateway. The relay authenticates
    /// nobody, so it is for QA. `ard-high-performance` only, whose media stream
    /// is what a NAT stops.
    #[serde(default)]
    pub relay: Option<String>,
    /// Username. Required by RDP, and by a `vnc` target of either Apple subtype,
    /// where it is a *macOS account* and [`Self::password`] is that account's —
    /// not the Screen Sharing password. On a plain `vnc` target it is the
    /// account a server checks through RealVNC's RSA-AES security types
    /// (the account wlshare runs as, wayvnc's `enable_auth` username, a RealVNC
    /// system account — see [`crate::vnc_rsa_aes`]); RFB `VncAuth` cannot carry
    /// a name, so a plain target that sets it must set [`Self::password`] with
    /// it.
    #[serde(default)]
    pub username: String,
    /// Password for [`Self::username`] (never leaves the server). On a plain
    /// `vnc` target it may stand alone, for an RSA-AES server that asks for a
    /// password and no name.
    ///
    /// Never written in the file: it is `[passwords].<`[`Self::password_ref`]`>`,
    /// decrypted by [`ConfigFile::unlock`], and empty until then.
    #[serde(skip)]
    pub password: TargetPassword,
    /// The name [`Self::password`] is kept under in `[passwords]` — see
    /// [`crate::vault`].
    #[serde(default)]
    pub password_ref: Option<String>,
    /// A VNC server's own password — RFB `VncAuth`, which proves knowledge of a
    /// secret belonging to the *machine* and says nothing about who is
    /// connecting. Named apart from [`Self::password`] because on a Mac the two
    /// are different credentials that get you different screens: this is the
    /// Screen Sharing password, and it is answered with a login window of the
    /// connection's own (see [`crate::vnc`]).
    ///
    /// A plain `vnc` target's credential for a server offering `VncAuth`; it
    /// may sit beside [`Self::password`], and the server's offer decides which
    /// is answered. Rejected on other protocols and on either Apple
    /// [`Subtype`] — see [`ConfigFile::parse`].
    ///
    /// Kept in `[passwords]` like [`Self::password`], under
    /// [`Self::vnc_password_ref`].
    #[serde(skip)]
    pub vnc_password: TargetPassword,
    /// The name [`Self::vnc_password`] is kept under in `[passwords]`.
    #[serde(default)]
    pub vnc_password_ref: Option<String>,
    /// Optional domain of an RDP account. Refused on any other protocol, which has
    /// nowhere to send it.
    #[serde(default)]
    pub domain: Option<String>,
    /// The size the desktop is kept at, in points, written as width by height:
    /// `size = "1920x1080"`. Optional: a target without one keeps
    /// [`DEFAULT_SIZE`] instead. A session that follows the client's window
    /// ([`Sizing::Window`]) does not use it — see [`Self::opening_size`].
    ///
    /// How a kept size is stated depends on the engine: RDP connects at it, a
    /// Mac's virtual display is sized to it once created, and a wlshare server is asked for
    /// it with one `SetDesktopSize`, as soon as it declares support
    /// (`Flags::kept` in src/vnc.rs) — on a physical output it refuses, and keeps
    /// its own. The key is refused where no session states a size
    /// ([`Self::sized`], [`ConfigFile::parse`]): a plain `vnc` target, shown at
    /// its server's own size, and Standard `ard`, which shares the Mac's physical
    /// displays; with [`Self::virtual_display`] it sizes `ard`'s virtual display,
    /// as on High Performance.
    ///
    /// Points rather than pixels, because the density can move underneath it:
    /// a High Performance Mac opens at the client's density whatever the size,
    /// and a size has to keep meaning the same desktop rather than half of one.
    /// See `Density` in src/rdp.rs.
    #[serde(default, deserialize_with = "size")]
    pub size: Option<(u16, u16)>,
    /// UNOFFICIAL. Open Standard mode (`subtype = "ard"`) on one virtual display
    /// instead of the Mac's physical displays: the `SetDisplayConfiguration` High
    /// Performance sends, with Standard's own picture and no media stream. The
    /// display and its resizing are High Performance's, everything else — the
    /// picture, the absence of sound, the pasteboard — is `ard`'s. It is a
    /// combination Apple's viewer never offers, so no Apple client exercises the
    /// Mac's side of it; it was tested against macOS 26 only, and a macOS update
    /// is free to break it. Refused on `ard-high-performance`, which always has
    /// the display, and on every target that is not a Mac.
    ///
    /// What it is for: a resizable Mac session, at the window's size and density,
    /// on a Mac whose media stream cannot reach the gateway.
    #[serde(default)]
    pub virtual_display: bool,
    /// Whether to offer RDP's graphics pipeline (MS-RDPEGFX); on unless set to
    /// `false`.
    ///
    /// On, the host draws the desktop through the pipeline's surfaces and marks
    /// every frame, and a resize is a graphics reset. The pipeline is passed to the
    /// browser in every session, for the page to compose
    /// ([`Passthrough::RdpGraphics`]): the gateway composes none, and a browser
    /// that cannot is turned away. How the host draws it, high quality or adaptive
    /// H.264, is chosen at the picker ([`Choices::pipeline`]). Nothing of the
    /// picture is decoded or encoded here, and a host that draws without the
    /// pipeline ends the session.
    ///
    /// `false` is the bitmap path: the host draws with bitmap updates, decoded here
    /// and sent as tiles, and the desktop keeps its opening size, so the picker
    /// offers no resize. That is the target for a browser that cannot compose the
    /// pipeline, the escape hatch for a host whose pipeline the page's decoders
    /// cannot yet paint, and the target for a server without the pipeline.
    ///
    /// `Option` rather than a bare default so that setting it on a VNC target,
    /// which has no graphics pipeline, is refused at parse time instead of
    /// accepted and left inert ([`TargetConfig::egfx`]).
    #[serde(default)]
    pub egfx: Option<bool>,
    /// BETA. How many virtual displays the remote is asked to lay out for the
    /// session, side by side at the session's size: `virtual_displays = 2`.
    /// One, the default, is the single desktop every target has always opened;
    /// at most [`MAX_VIRTUAL_DISPLAYS`].
    ///
    /// The browser shows one of them at a time, chosen from the display picker
    /// in the floating menu, and the host renders the other for the windows left
    /// on it. Nothing of two displays is encoded here: each is passed as the
    /// remote sent it, so an `rdp` target takes two only with its pipeline on,
    /// and `egfx = false` beside it is refused. The key is a count the remote is
    /// *asked* for; the list the picker shows is what the remote laid out, so a
    /// server that opens one desktop shows no picker.
    ///
    /// Shared by every target type that can create virtual displays: `rdp`,
    /// `ard-high-performance` and `wlshare`. A Windows host lays the displays out from the
    /// connect-time monitor data ([MS-RDPBCGR] 2.2.1.3.6) and from each monitor
    /// layout a resizing session sends ([MS-RDPEDISP] 2.2.2.2), as one desktop
    /// spanning both. Passed through, that desktop is composed once in the
    /// browser, which shows one display of it and paints the second display's
    /// tab from the same picture ([`crate::protocol::ServerMsg::GraphicsView`]).
    /// A Mac in High Performance mode creates each
    /// from its `SetDisplayConfiguration` descriptor and sends each as a media
    /// stream of its own, which is Apple's viewer's "2 Virtual Displays", passed
    /// through or not. A `wlshare` target asks wlshare for the count with the
    /// outputs extension's `VirtualDisplays` on every connect, once its first
    /// list says wlshare makes as many, and wlshare on sway makes and unplugs
    /// headless outputs until there are that many, each a list of its own, so a
    /// desk started with one output becomes two and starts on *All Displays*;
    /// wlshare on another compositor says in every list that it makes none, is
    /// asked nothing, and the outputs are the compositor's. Refused on every
    /// other target, where it would be silently inert.
    ///
    /// Beta: checked against one Windows 11 host and one Mac, a virtual one; the
    /// second display's density follows the first's, and nothing of it has been
    /// measured against Microsoft's or Apple's own client.
    #[serde(default = "one_display")]
    pub virtual_displays: u8,
}

/// The Opus bitrate (kbit/s) of every session whose sound is Opus — the ceiling
/// of the adaptive walk, not a promise, and not a key. Past it a stereo stream
/// stops getting better: measured over sound-opus's recordings (its
/// `docs/benchmarks.md`, rate against quality), each channel is within 0.13 dB
/// of 320 kbit/s's log-spectral distance and the stereo side within 0.52 dB,
/// at six tenths of the link. And the walk, which starts here, does better
/// from it: on sound-opus's simulated links (its `docs/walk.md`) 16% less
/// sound lost and 19% less stalled than from 320, a link swinging between 250
/// and 450 kbit/s never walked at all. Opus is variable-rate: a packet of
/// silence costs a few bytes and a packet of music about this.
pub const AUDIO_BITRATE_KBPS: u32 = 192;

/// Read [`TargetConfig::size`]: a width by a height, as in `"1920x1080"`.
fn size<'de, D>(deserializer: D) -> Result<Option<(u16, u16)>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let written = String::deserialize(deserializer)?;
    parse_size(&written)
        .map(Some)
        .map_err(serde::de::Error::custom)
}

/// A size as [`TargetConfig::size`] writes it, `"1920x1080"`, read the one way
/// the file and the TUI's form both read it.
pub fn parse_size(written: &str) -> anyhow::Result<(u16, u16)> {
    written
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .with_context(|| {
            format!("size {written:?} is not a width by a height, as in \"1920x1080\"")
        })
}

/// A configured size as the config file writes it, for a refusal.
fn size_text(size: Option<(u16, u16)>) -> String {
    size.map_or_else(String::new, |(w, h)| format!("{w}x{h}"))
}

impl TargetConfig {
    /// The size a session started with `sizing` opens at, in points. One rule
    /// for every engine that can ask for an opening size, so none of them
    /// branches on its own. A kept size is also the size the session stays at.
    ///
    /// A session that follows the window opens at the size the client asks for
    /// (named in [`crate::protocol::ClientMsg::Connect`]): its window, or a
    /// tablet's screen in landscape. The client reports the same size again once
    /// the session is up, which then changes nothing. Opened at any other size,
    /// the desktop would be resized straight after, and the remote moves and
    /// shrinks its windows to fit the size it passes through. A client that named
    /// no size opens at the default.
    /// A Mac's virtual display opens at no less than a Mac is asked for
    /// ([`crate::vnc_apple::raised_to_minimum`]).
    pub fn opening_size(&self, sizing: Sizing, display: Option<HostDisplay>) -> (u16, u16) {
        let size = match sizing {
            Sizing::Target => self.kept_size(),
            Sizing::BuiltIn => DEFAULT_SIZE,
            Sizing::Window => display.map_or(DEFAULT_SIZE, |d| (d.w, d.h)),
        };
        if self.has_virtual_display() {
            crate::vnc_apple::raised_to_minimum(size)
        } else {
            size
        }
    }

    /// The size this target's desktop is kept at where the window does not
    /// drive it: the configured [`Self::size`], or [`DEFAULT_SIZE`].
    pub fn kept_size(&self) -> (u16, u16) {
        self.size.unwrap_or(DEFAULT_SIZE)
    }

    /// Whether a session states this target's size at all: RDP, wlshare and a
    /// Mac's virtual display. A plain `vnc` target does not, since a size and a
    /// density go together and generic RFB carries no density: it is shown at
    /// whatever size its server has. Nor does Standard `ard` on the Mac's
    /// physical displays, which it shows as they are.
    pub fn sized(&self) -> bool {
        self.protocol == Protocol::Rdp || self.wlshare() || self.has_virtual_display()
    }

    /// Whether RDP's graphics pipeline is on: unless the operator turned it off.
    pub fn egfx(&self) -> bool {
        self.egfx.unwrap_or(true)
    }

    /// The stream keys resolved to the one [`RenderPlan`] the engines see, so
    /// `rdp::run` / `vnc::run` need not know the config enums.
    ///
    /// `decoders` is what the attached browser said it can take, carried on the
    /// session socket and held with its attachment
    /// ([`crate::session::SessionManager::attach`]): here, whether it decodes the
    /// H.264 the pipeline may carry. `choices` is what the session was started
    /// with, whose passthrough is this target's own ([`Self::passthrough`]).
    pub fn render_plan(&self, choices: Choices, decoders: Decoders) -> RenderPlan {
        let passthrough = self.passthrough(choices);
        // wlshare's picture is the one the session was started with, its video where
        // none was named.
        let wlshare_tiles = passthrough.and_then(WlshareTiles::of);
        let video = passthrough.and_then(WlshareCodec::of);
        let wlshare = wlshare_tiles.is_some() || video.is_some();
        let wlshare_codec = video.unwrap_or_default();
        let wlshare_hevc = wlshare_codec == WlshareCodec::Yuv444 && decoders.wlshare_hevc;
        let apple_media = passthrough == Some(Passthrough::AppleMedia);
        let apple_h264 = passthrough == Some(Passthrough::AppleH264);
        let hevc_instead = apple_h264 && decoders.takes(Passthrough::AppleMedia);
        // Every Standard session has one of the Mac's qualities: Adaptive where
        // it was chosen, and the Mac's Full quality, inflated here, otherwise.
        let apple_standard = self.standard_mode().then(|| {
            if passthrough == Some(Passthrough::AppleAdaptive) {
                StandardQuality::Adaptive
            } else {
                StandardQuality::Full
            }
        });
        let rdp_graphics = passthrough == Some(Passthrough::RdpGraphics);
        let apple_combined =
            self.offers().standard_view && choices.standard_view == StandardView::Combined;
        let rdp_h264 = rdp_graphics && choices.pipeline.h264() && decoders.draws(choices.pipeline);
        let rdp_video = rdp_h264 && choices.pipeline == Pipeline::AdaptiveDesktop;
        let rdp_small_cache = rdp_graphics && decoders.tight_memory;
        RenderPlan {
            wlshare,
            wlshare_tiles,
            wlshare_codec,
            wlshare_hevc,
            apple_media,
            apple_h264,
            hevc_instead,
            apple_standard,
            apple_combined,
            rdp_graphics,
            rdp_h264,
            rdp_video,
            rdp_small_cache,
        }
    }

    /// Whether a page whose own decoder refuses this target's passed HEVC
    /// can decode it in the software decoder the gateway serves, where it serves
    /// one (`page_hevc`): on a target with a Mac's picture to pass.
    pub fn software(&self, page_hevc: bool) -> bool {
        page_hevc && self.offers().passthrough.contains(&Passthrough::AppleMedia)
    }

    /// The choices the picker shows under this target.
    pub fn offers(&self) -> Offers {
        match (self.protocol, self.subtype) {
            // Under the pipeline a resize is a graphics reset; without it,
            // MS-RDPEDISP's other answer, a Deactivation-Reactivation Sequence,
            // which this client leaves out on purpose, so the bitmap path keeps
            // its opening size: see "Bitmap updates" in docs/rdp-client.md.
            // The passthrough is the pipeline's, however many displays the host
            // lays out: the browser composes the span the host draws and shows
            // one display of it, and paints the second display's tab from the same
            // picture (`ServerMsg::GraphicsView`).
            (Protocol::Rdp, _) => Offers {
                resize: self.egfx(),
                audio: true,
                passthrough: if self.egfx() {
                    &[Passthrough::RdpGraphics]
                } else {
                    &[]
                },
                placement: self.virtual_displays > 1,
                pipeline: self.egfx(),
                standard_view: false,
                camera: true,
                microphone: true,
            },
            // Read as any VNC server, which carries no sound and is shown at its
            // own size, and has nowhere to put a camera or a microphone.
            (Protocol::Vnc, None) => Offers {
                resize: false,
                audio: false,
                passthrough: &[],
                placement: false,
                pipeline: false,
                standard_view: false,
                camera: false,
                microphone: false,
            },
            // Its picture is wlshare's own, passed: its H.264 video, the picture of a
            // session that names none, or that video at 4:4:4, its tiles with
            // motion or its lossless tiles, chosen
            // at the picker, in that order. Its camera and microphone extensions take
            // the browser's.
            (Protocol::Vnc, Some(Subtype::Wlshare)) => Offers {
                resize: true,
                audio: true,
                passthrough: &[
                    Passthrough::WlshareVideo,
                    Passthrough::Wlshare444,
                    Passthrough::WlshareTilesMotion,
                    Passthrough::WlshareTilesLossless,
                ],
                placement: false,
                pipeline: false,
                standard_view: false,
                camera: true,
                microphone: true,
            },
            // Standard mode shares the Mac's physical displays, whose resolution
            // this gateway does not change, and never touches its sound. Its
            // picture is the Mac's own Adaptive picture passed, where it was
            // chosen, or the tiles coded here from the Mac's Full quality, one
            // screen at a time or every screen at once as Combined Display. A
            // virtual display is one screen, and has no Combined Display to choose.
            (Protocol::Vnc, Some(Subtype::Ard)) => Offers {
                resize: self.virtual_display,
                audio: false,
                passthrough: &[Passthrough::AppleAdaptive],
                placement: false,
                pipeline: false,
                standard_view: !self.virtual_display,
                camera: false,
                microphone: false,
            },
            // The sound comes with the picture, so it is not a choice, and the
            // Mac places a second virtual display itself. Its picture passes in
            // either codec the Mac sends.
            (Protocol::Vnc, Some(Subtype::ArdHighPerformance)) => Offers {
                resize: true,
                audio: false,
                passthrough: &[Passthrough::AppleMedia, Passthrough::AppleH264],
                placement: false,
                pipeline: false,
                standard_view: false,
                camera: false,
                microphone: false,
            },
        }
    }

    /// Whether every one of `choices` is this target's to offer.
    pub fn accepts(&self, choices: Choices) -> Result<(), NotOffered> {
        let offers = self.offers();
        let refused = [
            ("resize", choices.resize() && !offers.resize),
            // The default beside a configured size is a phone's alternative to
            // following a window, so it goes with a size and a window to follow.
            (
                "the default size",
                choices.size == Sizing::BuiltIn && !(offers.resize && self.size.is_some()),
            ),
            ("sound", choices.audio != Sound::Off && !offers.audio),
            (
                "a passthrough",
                choices
                    .passthrough
                    .is_some_and(|named| !offers.passthrough.contains(&named)),
            ),
            (
                "Combined Display",
                choices.standard_view == StandardView::Combined && !offers.standard_view,
            ),
            // A High Performance Mac's picture is its media stream, in one codec
            // or the other, so a session that names neither is refused: nothing of
            // it is coded here. A Standard Mac that names none is sent the tiles.
            (
                "a picture encoded here",
                self.passthrough(choices).is_none() && self.media_stream(),
            ),
            (
                "a picture in one tile",
                choices.whole
                    && !matches!(
                        self.passthrough(choices),
                        Some(Passthrough::AppleMedia | Passthrough::AppleH264)
                    ),
            ),
            (
                "a place for the second display",
                choices.placement != Placement::default() && !offers.placement,
            ),
            (
                "adaptive H.264",
                choices.pipeline != Pipeline::HighQuality && !offers.pipeline,
            ),
            ("a camera", choices.camera && !offers.camera),
            ("a microphone", choices.microphone && !offers.microphone),
        ];
        match refused.into_iter().find(|(_, refused)| *refused) {
            Some((choice, _)) => Err(NotOffered {
                target: self.name.clone(),
                choice,
            }),
            None => Ok(()),
        }
    }

    /// The stream a session started with `choices` passes, if any: the one it
    /// named, where this target offers it, and otherwise the one this target
    /// passes in every session not started with another ([`Passthrough::chosen`]),
    /// where it has one.
    pub fn passthrough(&self, choices: Choices) -> Option<Passthrough> {
        let offered = self.offers().passthrough;
        choices
            .passthrough
            .filter(|named| offered.contains(named))
            .or_else(|| {
                offered
                    .iter()
                    .copied()
                    .find(|passthrough| !passthrough.chosen())
            })
    }

    /// The passthrough a session started with `choices` runs on that `decoders`'
    /// browser cannot take ([`Decoders::takes_drawn`]). Such a browser is not
    /// started one, and its own ends.
    pub fn beyond(&self, choices: Choices, decoders: Decoders) -> Option<Passthrough> {
        self.passthrough(choices)
            .filter(|&passthrough| !decoders.takes_drawn(passthrough, choices.pipeline))
    }

    /// Whether a session started with `choices` carries the remote's sound: where
    /// it was chosen, and always on `ard-high-performance`, whose media stream
    /// brings it ([`crate::vnc_apple_media`]).
    pub fn sound(&self, choices: Choices) -> bool {
        self.media_stream() || (self.offers().audio && choices.audio != Sound::Off)
    }

    /// The render plan for a reader with no browser in front of it — the TUI's
    /// target card, which describes a config file rather than a session.
    ///
    /// Which passthrough is passed, where that is a choice, is a session's and not
    /// the file's, so such a target's card names each it may pass. An RDP target with its
    /// pipeline on passes it in every session, so its card says so; whether with
    /// H.264 is a session's choice, so the card is the lossless one. A Standard
    /// Mac's card names the tiles of its Full quality beside its passed Adaptive
    /// picture, and a `wlshare` target's its tiles beside its video.
    pub fn render_summary(&self) -> String {
        let offered = self.offers().passthrough;
        let decoders = Decoders {
            apple_media: false,
            wlshare_hevc: false,
            rdp_graphics: true,
            rdp_h264: false,
            rdp_video: false,
            tight_memory: false,
        };
        let plan = self.render_plan(Choices::default(), decoders).describe();
        if self.wlshare() {
            let other = |passthrough| {
                self.render_plan(
                    Choices {
                        passthrough: Some(passthrough),
                        ..Choices::default()
                    },
                    decoders,
                )
                .describe()
            };
            return format!(
                "{plan}, or {}, or {}, or {}",
                other(Passthrough::Wlshare444),
                other(Passthrough::WlshareTilesMotion),
                other(Passthrough::WlshareTilesLossless)
            );
        }
        if offered.is_empty() || self.passthrough(Choices::default()).is_some() {
            return plan;
        }
        let streams: Vec<&str> = offered
            .iter()
            .map(|passthrough| passthrough.stream())
            .collect();
        let passed = format!("{}, passed through", streams.join(" or "));
        if self.media_stream() {
            return passed;
        }
        // A Standard Mac's: the tiles of its Full quality unless Adaptive is chosen.
        format!("{passed}, or {plan}")
    }

    /// Whether a session started with `choices` is sent this target's sound
    /// lossless, as FLAC ([`Sound::Flac`]).
    pub fn lossless(&self, choices: Choices) -> bool {
        self.offers().audio && choices.audio == Sound::Flac
    }

    /// The one PCM format this target's sound can be in, known before the
    /// remote has said anything: what the RDP engine asks a server to redirect
    /// ([`crate::audio::PCM_CD_QUALITY`]), or what a `wlshare` target
    /// is asked to code its sound from over wlshare's audio extension
    /// ([`crate::vnc_audio::SOURCE_FORMAT`]) — the last of which this client
    /// chooses outright, since the extension leaves the format to the client. The
    /// session builds an RDP target's encoder from this when the audio socket opens
    /// before the remote's channel is up, so it has to be the source's — an encoder
    /// built for the wrong rate plays every note at the wrong pitch. Callers gate on
    /// [`Self::sound`].
    pub fn audio_source_format(&self) -> PcmFormat {
        match self.protocol {
            Protocol::Rdp => crate::audio::PCM_CD_QUALITY,
            Protocol::Vnc => crate::vnc_audio::SOURCE_FORMAT,
        }
    }

    /// Whether this target's picture and sound come over the Mac's media stream:
    /// `ard-high-performance` ([`crate::vnc_apple_media`]).
    pub fn media_stream(&self) -> bool {
        self.protocol == Protocol::Vnc && self.subtype.is_some_and(Subtype::media_stream)
    }

    /// Whether this target is a Mac, on either Apple subtype.
    pub fn apple(&self) -> bool {
        self.protocol == Protocol::Vnc && self.subtype.is_some_and(Subtype::apple)
    }

    /// Whether this target is a Mac in Screen Sharing Standard mode, `subtype =
    /// "ard"`, on its physical displays or the unofficial virtual one: the one
    /// target with a Standard quality to ask the Mac for
    /// ([`RenderPlan::apple_standard`]).
    pub fn standard_mode(&self) -> bool {
        self.protocol == Protocol::Vnc && self.subtype == Some(Subtype::Ard)
    }

    /// Whether this target is a wlshare server spoken to as one: `subtype =
    /// "wlshare"`, the one target whose VNC connection lists wlshare's extensions.
    pub fn wlshare(&self) -> bool {
        self.protocol == Protocol::Vnc && self.subtype == Some(Subtype::Wlshare)
    }

    /// Whether this target's session opens one virtual display on the Mac rather
    /// than sharing its physical ones: `ard-high-performance` always, and `ard`
    /// with the unofficial [`Self::virtual_display`] key. What the VNC engine's
    /// display geometry and resizing branch on; the picture's source is
    /// [`Self::media_stream`]'s question.
    pub fn has_virtual_display(&self) -> bool {
        match (self.protocol, self.subtype) {
            (Protocol::Vnc, Some(Subtype::ArdHighPerformance)) => true,
            (Protocol::Vnc, Some(Subtype::Ard)) => self.virtual_display,
            (Protocol::Vnc, None | Some(Subtype::Wlshare)) | (Protocol::Rdp, _) => false,
        }
    }
}

/// What a session opens at when neither the config nor the connecting client
/// named a size: no screen to measure, no operator to ask, one desk-shaped
/// answer.
///
/// Points, not backing pixels, and chosen for what it costs at 2x rather than
/// for the shape it makes at 1x: a HiDPI client renders this desktop at twice
/// the points, and 1920×1080 at 2x is 3840×2160 — 4K to capture, scale and
/// encode every frame, which is more than a gateway should take on for a
/// session nobody asked to be that large. 1440×900 is 2880×1800 at 2x,
/// five-eighths of the pixels, and the shape a working surface prefers besides.
///
/// It is also what a phone gets: its own screen is portrait and far too small
/// to be a desktop, so the picker offers it no window to follow
/// (`sizeFollows` in `frontend/src/useRemoteDesktop.ts`). An operator who
/// wants the larger desk configures a `size` and pays for it deliberately, up
/// to the ceiling a video stream encodes within
/// ([`crate::video::MAX_LONG_SIDE`]) where the session's picture is one.
pub const DEFAULT_SIZE: (u16, u16) = (1440, 900);

/// The most virtual displays a target may ask for ([`TargetConfig::virtual_displays`]).
///
/// Two, while the feature is beta: two is what the picker, the input offset and
/// the span the host builds have been checked with, and each display is a desktop
/// the host renders whether or not anybody is looking at it.
pub const MAX_VIRTUAL_DISPLAYS: u8 = 2;

/// Serde's default for [`TargetConfig::virtual_displays`]: the one desktop every
/// target opens unless asked otherwise.
fn one_display() -> u8 {
    1
}

/// The port this project answers on when nothing says otherwise, in either
/// shape: [`DEFAULT_LISTEN`] below, and the TUI control plane's `--port`.
///
/// One number for both because they are two ways to serve, never two servers:
/// `zdesk serve` is the deployed gateway and `zdesk tui` is the local
/// control plane, and running them at once is the collision each refuses to
/// start into rather than a configuration to support.
pub const DEFAULT_PORT: u16 = 52380;

/// Where a served gateway listens when nothing says otherwise.
pub const DEFAULT_LISTEN: &str = "127.0.0.1:52380";

/// The prefix that picks a Unix socket instead of a TCP address.
pub const UNIX_LISTEN_PREFIX: &str = "unix:";

/// What a gateway listens on: a TCP address, or a Unix socket.
///
/// A socket is for a gateway that only ever answers a reverse proxy on the same
/// machine — nginx, Caddy, a systemd unit — where a loopback port is a port every
/// other local process can reach and a socket is a file the filesystem can guard.
/// It is not an option for the browser, which cannot address one: the client
/// reaches its gateway over HTTP and up to four WebSockets, and all need a host
/// and a port. Whatever terminates that proxy is what a browser talks to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListenAddr {
    /// `host:port`, with any IPv6 literal bracketed — resolvable by
    /// [`std::net::ToSocketAddrs`] as it stands.
    Tcp(String),
    /// The path of a Unix socket to create.
    Unix(PathBuf),
    /// A managed worker's named pipe on Windows, where there are no Unix sockets.
    /// Never read from a config: `src/worker/transport.rs` names it at launch.
    #[cfg(all(feature = "tui", windows))]
    Pipe(String),
}

impl std::fmt::Display for ListenAddr {
    /// The way it is written in the config, so a log line can be pasted back into
    /// one.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Tcp(addr) => f.write_str(addr),
            Self::Unix(path) => write!(f, "{UNIX_LISTEN_PREFIX}{}", path.display()),
            #[cfg(all(feature = "tui", windows))]
            Self::Pipe(name) => write!(f, "pipe:{name}"),
        }
    }
}

/// The optional `[server]` block: web-server bind and login.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ServerSection {
    /// Address the web server binds to: `host:port`, or `unix:<path>` for a
    /// socket a reverse proxy connects to (default [`DEFAULT_LISTEN`]).
    ///
    /// One key rather than two because it is one decision:
    /// a host without a port and a port without a host are each half an answer,
    /// and `--listen`/`ZDESK_LISTEN` can only override the whole of it —
    /// overriding one half from the command line and taking the other from the
    /// file is how a gateway ends up on an address nobody wrote down.
    pub listen: Option<String>,
    /// The path a reverse proxy serves the gateway under, such as `/zdesk` for a
    /// proxy that sends `https://example.com/zdesk/…` here: every route, the page
    /// and its sockets are answered under it and nowhere else. The proxy passes the
    /// path through as it is, prefix and all. Absent, the gateway is the root of its
    /// origin. See [`parse_base_path`].
    pub base_path: Option<String>,
    /// The web login's username. Required with [`Self::site_passwd_hash`] — without a
    /// login everything but the SPA shell and `/api/auth/*` refuses requests, so
    /// an empty value would lock the server to nobody.
    pub site_username: Option<String>,
    /// The web login's password as a bcrypt hash, encrypted under the config's
    /// `[master]` key: what `zdesk password hash` prints, opened with the same
    /// `[master]` and [`Self::master_password_file`] that open `[passwords]`.
    /// Required with [`Self::site_username`].
    pub site_passwd_hash: Option<String>,
    /// The bcrypt hash [`Self::site_passwd_hash`] opens to, given by
    /// [`ConfigFile::unlock`], and `None` until then. Never written in the file.
    #[serde(skip)]
    pub site_passwd_bcrypt: Option<OpenedHash>,
    /// The SHA-256 of the secret the proxy in front sends in the
    /// `Zdesk-Auth-Secret` header, sealed under `[master]` as
    /// [`Self::site_passwd_hash`] is: what `zdesk password auth-secret` prints.
    /// Set, the login is that proxy's ([`GatewayAuth::Header`]), and
    /// [`Self::site_username`] and [`Self::site_passwd_hash`] must not be.
    pub auth_secret_hash: Option<String>,
    /// The digest [`Self::auth_secret_hash`] opens to, given by
    /// [`ConfigFile::unlock`], and `None` until then. Never written in the file.
    #[serde(skip)]
    pub auth_secret_digest: Option<OpenedDigest>,
    /// Where the page goes when its user logs out, after the gateway has ended the
    /// session: the proxy's own sign-out, such as oauth2-proxy's
    /// `/oauth2/sign_out`. A path on the page's origin or an `https://` address.
    /// Only with [`Self::auth_secret_hash`]; absent, log out ends the session and
    /// the page is back at the picker, logged in again by the proxy.
    pub sign_out_url: Option<String>,
    /// A file holding the master password that opens `[passwords]`: a container's
    /// secret (`/run/secrets/…`), a systemd credential, a file only the service's
    /// account reads. A relative path is taken from the config file's directory.
    /// A served gateway has no other source: a config that names passwords and
    /// not this file refuses to start.
    ///
    /// A `[server]` key because only a served gateway reads it: a local instance has
    /// no `[server]` block, and its control plane takes the keychain's instead.
    pub master_password_file: Option<PathBuf>,
    /// The language of the browser page: `en` (the default), `zh-CN` or `zh-TW`.
    /// A `[server]` key because a local instance takes its control plane's, as it
    /// takes the keychain's master password: its config has no `[server]`.
    pub language: Option<Language>,
    // No `branding` here: it is the top-level `[branding]` table now (see
    // `ConfigFile::branding`), because a worker's config has no `[server]`
    // block to hold it and one value with two spellings is one of them going
    // stale. `deny_unknown_fields` refuses a file that still has it here.
}

/// Where the web login's password hash is, for its errors.
const SITE_PASSWD_HASH: &str = "[server].site_passwd_hash";

/// Where the proxy's secret's digest is, for its errors.
const AUTH_SECRET_HASH: &str = "[server].auth_secret_hash";

/// A target's password as [`ConfigFile::unlock`] decrypts it: a `str` to whatever
/// logs in with it, and left out of `Debug`, so a config dump never prints it.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct TargetPassword(String);

impl TargetPassword {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<String> for TargetPassword {
    fn from(password: String) -> Self {
        Self(password)
    }
}

impl std::ops::Deref for TargetPassword {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl PartialEq<&str> for TargetPassword {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

// Manual Debug, for the reason [`OpenedHash`]'s is.
impl std::fmt::Debug for TargetPassword {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TargetPassword(..)")
    }
}

/// The bcrypt hash [`ServerSection::site_passwd_hash`] opens to.
#[derive(Clone)]
pub struct OpenedHash(String);

/// The digest [`ServerSection::auth_secret_hash`] opens to.
#[derive(Clone)]
pub struct OpenedDigest([u8; 32]);

// Manual Debug, for the reason [`OpenedHash`]'s is.
impl std::fmt::Debug for OpenedDigest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OpenedDigest(..)")
    }
}

// Manual Debug, so a config dump leaves the hash out as a `SiteLogin`'s does.
impl std::fmt::Debug for OpenedHash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OpenedHash(..)")
    }
}

/// The default display name when `[branding].text` is unset.
pub const DEFAULT_BRANDING: &str = "zDesk";

/// The most characters a target's name has, so that the picker and the TUI's
/// lists have room for it.
pub const TARGET_NAME_MAX: usize = 32;

/// Why a target cannot have a name.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum TargetNameError {
    #[error("the name is longer than {TARGET_NAME_MAX} characters")]
    TooLong,
    #[error(
        "the name cannot hold {0:?}: a name is English letters, digits, spaces and \
         punctuation, or Chinese, Japanese or Korean"
    )]
    Character(char),
}

/// Whether `name`, which is not empty, can be a target's name
/// ([`TargetConfig::name`]).
///
/// A name is shown: in the browser's picker, and in a terminal, where a line of
/// it is edited by the column. So it holds only characters that are each drawn
/// in a width of their own whatever stands next to them, and those are listed
/// here rather than found by a property: printable ASCII, and Chinese, Japanese
/// and Korean with their punctuation.
///
/// A property such as "a letter" takes in what is not drawn that way: a
/// combining mark, an invisible filler that makes two names look like one, and
/// the letters of a script that joins its neighbours, as Arabic does. So the
/// letters of every other script are refused with them, an accented Latin one
/// included, along with every emoji and control character.
pub fn check_target_name(name: &str) -> Result<(), TargetNameError> {
    let named = |c: char| {
        matches!(
            c,
            ' '..='~'
                // CJK punctuation, short of its combining tone marks.
                | '\u{3000}'..='\u{3029}'
                // Hiragana, then katakana from the spacing sound marks on: the
                // two combining ones lie between.
                | '\u{3041}'..='\u{3096}'
                | '\u{309B}'..='\u{30FF}'
                // Han.
                | '\u{3400}'..='\u{4DBF}'
                | '\u{4E00}'..='\u{9FFF}'
                | '\u{20000}'..='\u{2FFFD}'
                // Hangul, as whole syllables.
                | '\u{AC00}'..='\u{D7A3}'
                // Fullwidth ASCII.
                | '\u{FF01}'..='\u{FF60}'
        )
    };
    if let Some(refused) = name.chars().find(|c| !named(*c)) {
        return Err(TargetNameError::Character(refused));
    }
    if name.chars().count() > TARGET_NAME_MAX {
        return Err(TargetNameError::TooLong);
    }
    Ok(())
}

/// The `[branding]` table as written: what the deployment calls itself, and the
/// image it puts in the browser tab.
///
/// Top-level rather than in `[server]`, and it is the **only** place to set it.
/// A worker's config has no `[server]` block at all ([`Audience::Worker`]),
/// so a table that lived there could not name the instance — and accepting both
/// spellings would be two places to write one value, with the loser losing
/// silently. `deny_unknown_fields` refuses a file that still has anything of it
/// under `[server]`.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrandingSection {
    /// Display name of this gateway: the browser's login screen, interstitials,
    /// tab title, and target picker.
    ///
    /// Defaults to [`DEFAULT_BRANDING`]; whitespace-only is treated as absent.
    pub text: Option<String>,
    /// The page's icon (`GET /api/logo`, the favicon of every client tab), as
    /// either a path to an image file or the image itself in a `data:` URL.
    ///
    /// One key for both because it is one thing — the icon — and which form it is
    /// written in is decided by the value: anything starting `data:` is the image,
    /// everything else is a path. A second key would let a config set both and
    /// leave the loser losing silently. See [`resolve_logo`]; unset means the page
    /// keeps no icon.
    pub logo: Option<String>,
}

/// The resolved branding: always a name, and an icon when one was configured.
#[derive(Clone, Debug)]
pub struct Branding {
    /// Display name for the login screen, interstitials, and browser tab title.
    pub text: String,
    /// The icon file, with its content type already decided.
    pub logo: Option<Logo>,
}

/// A configured logo, paired with the content type it is served under.
///
/// The pair exists so the one place that knows how to name an image
/// ([`logo_mime`], [`logo_media_type`]) runs at config resolution — a gateway
/// never serves an icon it could not name, and `check-config` refuses the value
/// before it is saved.
#[derive(Clone, Debug)]
pub struct Logo {
    pub source: LogoSource,
    pub mime: &'static str,
}

/// Where the icon's bytes come from.
#[derive(Clone, Debug)]
pub enum LogoSource {
    /// A file, read per request. As written in the config; a relative path
    /// resolves against the process's working directory.
    File(PathBuf),
    /// The image itself, decoded once from the config's `data:` URL.
    ///
    /// [`Bytes`] rather than a `Vec`, because the whole [`AppConfig`] is cloned
    /// per request by the router's state and an icon that copied itself each time
    /// would be the one config value with a cost per hit.
    Inline(Bytes),
}

/// The content type `[branding].logo` is served under, from a file's extension.
///
/// A closed list rather than a guess: what belongs here is what browsers take as
/// a favicon, and an extension outside it is far more likely a typo than a format
/// this list forgot.
fn logo_mime(path: &Path) -> anyhow::Result<&'static str> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match extension.as_deref() {
        Some("png") => Ok("image/png"),
        Some("ico") => Ok("image/x-icon"),
        Some("svg") => Ok("image/svg+xml"),
        Some("jpg" | "jpeg") => Ok("image/jpeg"),
        Some("gif") => Ok("image/gif"),
        Some("webp") => Ok("image/webp"),
        _ => anyhow::bail!(
            "[branding].logo {} is not an image a browser tab can show — \
             use .png, .ico, .svg, .jpg, .gif or .webp",
            path.display()
        ),
    }
}

/// The same closed list, reached from a `data:` URL's declared media type
/// instead of an extension. Lowercase in, canonical spelling out — a media type
/// is case-insensitive, and `image/vnd.microsoft.icon` is the registered name of
/// the type everything actually writes as `image/x-icon`.
fn logo_media_type(declared: &str) -> anyhow::Result<&'static str> {
    match declared {
        "image/png" => Ok("image/png"),
        "image/x-icon" | "image/vnd.microsoft.icon" => Ok("image/x-icon"),
        "image/svg+xml" => Ok("image/svg+xml"),
        "image/jpeg" => Ok("image/jpeg"),
        "image/gif" => Ok("image/gif"),
        "image/webp" => Ok("image/webp"),
        _ => anyhow::bail!(
            "[branding].logo declares {declared:?}, which is not an image a browser \
             tab can show — use image/png, image/x-icon, image/svg+xml, image/jpeg, \
             image/gif or image/webp"
        ),
    }
}

/// Read `[branding].logo`: a path to an image file, or the image itself.
///
/// The inline form is an ordinary `data:` URL —
/// `data:image/png;base64,iVBORw0…` — which is what makes one key enough. It is
/// self-describing, so the media type comes from the value rather than from an
/// extension the value does not have; it is what every tool that turns an image
/// into text already emits; and no path begins with it, so the two forms cannot
/// be confused for one another.
///
/// It exists for the configs that have nowhere to put a file: an instance
/// directory synced between machines, a container with one mounted config, a
/// `zdesk.toml` pasted into a gist. The path form stays the better one whenever
/// there *is* somewhere — it survives an image being swapped without a restart,
/// and it keeps the config readable.
///
/// Whitespace inside the payload is dropped before decoding, so a blob wrapped at
/// 76 columns can be pasted straight into a TOML multi-line string the way
/// `base64` prints it.
/// Whether `value` is a `[branding].logo` the gateway would serve, checked as
/// it resolves one, for the TUI's form to say so before the file is written.
pub fn check_logo(value: &str) -> anyhow::Result<()> {
    resolve_logo(value).map(|_| ())
}

fn resolve_logo(value: &str) -> anyhow::Result<Logo> {
    let value = value.trim();
    // A URI scheme is case-insensitive (RFC 3986 §3.1), and reading one spelling
    // only would send every other one to the path branch — where it fails, but
    // about an extension, which is not what is wrong with it.
    let scheme = value
        .get(.."data:".len())
        .filter(|prefix| prefix.eq_ignore_ascii_case("data:"));
    let Some(scheme) = scheme else {
        let path = PathBuf::from(value);
        return Ok(Logo {
            mime: logo_mime(&path)?,
            source: LogoSource::File(path),
        });
    };
    let uri = &value[scheme.len()..];

    let (declared, payload) = uri.split_once(',').context(
        "[branding].logo is a data: URL with no comma, so it has no image after \
         its media type",
    )?;
    let declared = declared.trim().to_ascii_lowercase();
    let declared = declared.strip_suffix(";base64").with_context(|| {
        format!(
            "[branding].logo is a data: URL that is not base64 ({declared:?}) — \
             write it as data:image/png;base64,<the encoded image>"
        )
    })?;
    let mime = logo_media_type(declared)?;

    // A wrapped blob is the normal shape of base64 in a file, and TOML keeps the
    // newlines of a multi-line string verbatim.
    let payload: String = payload
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&payload)
        .context("[branding].logo is a data: URL whose base64 does not decode")?;
    anyhow::ensure!(
        !bytes.is_empty(),
        "[branding].logo decodes to no image at all"
    );
    Ok(Logo {
        mime,
        source: LogoSource::Inline(Bytes::from(bytes)),
    })
}

/// Who a config file is for, and therefore which rules it is held to.
///
/// The difference is not cosmetic — each audience makes a demand the other one
/// cannot meet — which is why this is a parameter of parsing rather than something
/// checked later by whoever happens to remember to:
///
/// - a [`Self::Served`] gateway is useless without a target to offer and a
///   credential to guard it, and it is told where to listen;
/// - a [`Self::Worker`] one is started by a manager with the private endpoint
///   and secret decided outside the config, so a `[server]` block could only
///   contradict them — and it may come up with **no targets at all**, because that
///   is a valid new instance and the picker's job is to say so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Audience {
    /// `zdesk serve`: a browser's gateway.
    Served,
    /// `zdesk serve-worker`: a managed local instance.
    #[cfg(feature = "tui")]
    Worker,
}

/// The parsed TOML file, before a target is selected.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigFile {
    /// `None` when the file has no `[server]` block at all, which is what a
    /// worker's config must look like — distinguishing "absent" from
    /// "present and empty" is the whole reason this is an `Option`.
    #[serde(default)]
    pub server: Option<ServerSection>,
    /// The `[branding]` table: display name and tab icon. See [`BrandingSection`]
    /// for why it is top-level and nowhere else.
    #[serde(default)]
    pub branding: Option<BrandingSection>,
    /// The `[meter]` table: where the browser sockets' throughput is recorded. Absent,
    /// or present with `enabled = false`, records nothing; present it must say which.
    /// Top-level for [`Self::branding`]'s reason — a worker's config may set it too.
    #[serde(default)]
    pub meter: Option<MeterSection>,
    /// The `[hevc_wasm]` table: where the page's software HEVC
    /// decoder is, for a gateway that keeps it outside its data directory. Absent,
    /// the decoder is served if its archive is there. Top-level for
    /// [`Self::branding`]'s reason.
    #[serde(default)]
    pub hevc_wasm: Option<HevcWasmSection>,
    /// The `[master]` table: what opens [`Self::passwords`]. See [`crate::vault`].
    /// Top-level for [`Self::branding`]'s reason.
    #[serde(default)]
    pub master: Option<MasterSection>,
    /// The `[passwords]` table: each target password, encrypted, by the name a
    /// target's `password_ref` or `vnc_password_ref` gives it. The web login's
    /// password is not here: it is `[server].site_passwd_hash`, a bcrypt hash sealed under the same key. Written by
    /// what `zdesk password encrypt` prints, or by the TUI's `p`. An empty value
    /// is a placeholder: the empty password, kept until a real one replaces it,
    /// and nothing to decrypt.
    #[serde(default)]
    pub passwords: BTreeMap<String, String>,
    #[serde(default)]
    pub targets: Vec<TargetConfig>,
}

/// The `[hevc_wasm]` table as written. See [`crate::hevc_wasm`].
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HevcWasmSection {
    /// The release archive, as downloaded. A relative path is taken from the
    /// gateway's data directory ([`data_dir`]). A gateway told where the archive is
    /// refuses to start without it.
    pub archive: PathBuf,
}

/// The `[meter]` table as written. See [`crate::throughput`].
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeterSection {
    /// Whether the throughput is recorded at all. Required, so a `[meter]` table says
    /// in as many words which it is: the other keys are the settings, checked either
    /// way, and this one alone decides whether anything is recorded. A table that
    /// leaves it out is refused rather than read as off — the settings under it are
    /// there to be used, and guessing which way an operator meant them is the one
    /// thing a config file should never do.
    pub enabled: bool,
    /// The SQLite database the records are kept in. Absent is `meter.sqlite3` in the
    /// gateway's state directory, and a relative path is taken from that directory too.
    pub database: Option<PathBuf>,
    /// Records kept per target and socket; the oldest go first. One record is one
    /// timeframe, whose length is the gateway's to decide, not this file's.
    #[serde(default = "default_meter_max_records")]
    pub max_records: usize,
}

impl MeterSection {
    /// The database's path with the gateway's state directory at `state_dir`.
    pub fn database_in(&self, state_dir: &Path) -> PathBuf {
        // `join` keeps an absolute path as written.
        state_dir.join(
            self.database
                .as_deref()
                .unwrap_or(Path::new(METER_DATABASE)),
        )
    }
}

/// A week of one-minute timeframes, for a socket busy all week.
fn default_meter_max_records() -> usize {
    10_080
}

/// Resolved runtime configuration: the web server plus every target profile it
/// serves (the browser picks one after login).
#[derive(Clone, Debug)]
pub struct AppConfig {
    /// Where the web server binds, already validated by `parse_listen`.
    ///
    /// A served gateway uses the configured TCP or Unix address. A managed local
    /// worker uses its private endpoint: a Unix socket in its instance directory, or
    /// a named pipe on Windows.
    pub listen: ListenAddr,
    /// Every target profile this process serves; the post-login picker selects
    /// one. Non-empty for [`Audience::Served`]; possibly empty for a
    /// worker, whose client shows "no targets are configured" instead.
    pub targets: Vec<TargetConfig>,
    /// What gets a request past the door: a login, or the token of the TUI that started a worker.
    pub auth: GatewayAuth,
    /// The deployment's name and, when configured, the icon file behind
    /// `GET /api/logo`.
    pub branding: Branding,
    /// `[meter]`, resolved. `None` records nothing.
    pub meter: Option<MeterConfig>,
    /// The decoder's release archive, which the gateway reads at start-up: the one
    /// `[hevc_wasm]` names, or the one found in the data directory. `None` serves
    /// no decoder.
    pub hevc_wasm: Option<PathBuf>,
    /// `[server].base_path` as [`parse_base_path`] reads it: `/zdesk`, or empty for a
    /// gateway at the root of its origin, which a managed instance always is.
    pub base_path: String,
    /// The browser page's language: `[server].language` for a served gateway, the
    /// TUI's for a managed worker.
    pub language: Language,
}

impl ConfigFile {
    /// Parse a browser gateway's config. See [`Self::parse_with`] for the other
    /// audience.
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        Self::parse_with(text, Audience::Served)
    }

    /// Parse a config file for `audience`.
    ///
    /// Everything about the targets is checked identically for both — the two
    /// audiences differ only in what they may say about the *server*, and in
    /// whether having nothing to offer yet is an error or a first launch.
    pub fn parse_with(text: &str, audience: Audience) -> anyhow::Result<Self> {
        let mut config: ConfigFile = toml::from_str(text).context("invalid TOML config")?;
        // An omitted port deserializes as 0 (never a valid target port), which
        // resolves here to the protocol's standard port.
        for target in &mut config.targets {
            if target.port == 0 {
                target.port = target.protocol.default_port();
            }
            // The virtual display is Standard mode's one unofficial extra. High
            // Performance always has one, so the key would say nothing there, and
            // nothing but a Mac has one to open.
            match (target.protocol, target.subtype) {
                _ if !target.virtual_display => {}
                (Protocol::Vnc, Some(Subtype::Ard)) => {}
                (Protocol::Vnc, Some(Subtype::ArdHighPerformance)) => anyhow::bail!(
                    "target {:?} sets virtual_display on an ard-high-performance target, which \
                     always opens a virtual display: the key is subtype \"ard\"'s. Remove it.",
                    target.name
                ),
                (Protocol::Vnc, None | Some(Subtype::Wlshare)) | (Protocol::Rdp, _) => {
                    anyhow::bail!(
                        "target {:?} sets virtual_display, which only subtype \"ard\" takes: it \
                     opens Standard Screen Sharing on one of the Mac's virtual displays, \
                     and nothing else here has one to open. Remove the key.",
                        target.name
                    )
                }
            }
            if let Some(relay) = &target.relay {
                anyhow::ensure!(
                    target.subtype == Some(Subtype::ArdHighPerformance),
                    "target {:?} sets relay, which only an ard-high-performance target takes. \
                     Remove the key.",
                    target.name
                );
                let port = relay.rsplit_once(':').and_then(|(host, port)| {
                    // Brackets are an IPv6 literal's and nothing else's.
                    let host_ok = match host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
                        Some(literal) => literal.parse::<std::net::Ipv6Addr>().is_ok(),
                        None => !host.is_empty() && !host.contains([':', '[', ']']),
                    };
                    host_ok.then(|| port.parse::<u16>().ok()).flatten()
                });
                anyhow::ensure!(
                    port.is_some_and(|port| port != 0),
                    "target {:?} sets relay = {relay:?}, which is not host:port — the port is \
                     required, and an IPv6 address is bracketed, as in \"[fdb8::2]:15900\"",
                    target.name
                );
            }
        }
        #[cfg(feature = "tui")]
        if audience == Audience::Worker {
            // Refused rather than ignored, and named as a whole block rather than
            // key by key: every one of them is a decision the launcher has already
            // made for this gateway — a private endpoint the control plane proxies
            // to and a token instead of a login. A key that is quietly overridden is
            // worse than one that is refused: it reads as configuration and behaves
            // as decoration.
            anyhow::ensure!(
                config.server.is_none(),
                "an instance config may not have a [server] block: \
                 the launcher decides where its gateway listens and how it \
                 authenticates. [branding], [meter], [hevc_wasm], [[targets]], [passwords] \
                 and [master] belong here"
            );
        } else {
            anyhow::ensure!(
                !config.targets.is_empty(),
                "config has no [[targets]] — at least one target profile is required"
            );
        }
        #[cfg(not(feature = "tui"))]
        {
            let _ = audience;
            anyhow::ensure!(
                !config.targets.is_empty(),
                "config has no [[targets]] — at least one target profile is required"
            );
        }
        if let Some(meter) = &config.meter {
            anyhow::ensure!(
                meter
                    .database
                    .as_ref()
                    .is_none_or(|database| !database.as_os_str().is_empty()),
                "[meter].database is empty — name the SQLite file, or leave the key out for \
                 meter.sqlite3 in the gateway's state directory"
            );
            if let Some(database) = &meter.database {
                let text = database.to_string_lossy();
                anyhow::ensure!(
                    database.file_name().is_some() && !text.ends_with(std::path::is_separator),
                    "[meter].database {text:?} names a directory — name the SQLite file in it"
                );
            }
            anyhow::ensure!(
                meter.max_records >= 1,
                "[meter].max_records must be at least 1"
            );
        }
        if let Some(hevc_wasm) = &config.hevc_wasm {
            anyhow::ensure!(
                !hevc_wasm.archive.as_os_str().is_empty(),
                "[hevc_wasm].archive is empty — name the release archive, or leave the table \
                 out for {} in the gateway's data directory",
                crate::hevc_wasm::archive_name()
            );
        }
        for target in &config.targets {
            anyhow::ensure!(
                !target.name.is_empty(),
                "a [[targets]] entry has an empty name"
            );
            check_target_name(&target.name).with_context(|| format!("target {:?}", target.name))?;
            anyhow::ensure!(
                !target.host.is_empty(),
                "target {:?} has an empty host",
                target.name
            );
        }
        for (i, target) in config.targets.iter().enumerate() {
            anyhow::ensure!(
                !config.targets[..i].iter().any(|t| t.name == target.name),
                "duplicate target name {:?}",
                target.name
            );
        }
        for target in &config.targets {
            // A size of nothing is not a size: a zero axis would ask every engine
            // for a desktop that cannot exist.
            anyhow::ensure!(
                target.size.is_none_or(|(w, h)| w > 0 && h > 0),
                "target {:?} sets a {} size, but its width and height must both be \
                 greater than zero",
                target.name,
                size_text(target.size)
            );
            // A Mac's virtual display is asked for no less than its own client's
            // smallest window: below it the Mac sends no picture of some sizes.
            anyhow::ensure!(
                !target.has_virtual_display()
                    || target
                        .size
                        .is_none_or(|size| !crate::vnc_apple::under_minimum(size)),
                "target {:?} sets a {} size, but a Mac's virtual display is asked for at least \
                 {}x{} points, the smallest Apple's own Screen Sharing window: set a larger \
                 size, or leave the key out",
                target.name,
                size_text(target.size),
                crate::vnc_apple::MIN_DISPLAY_POINTS.0,
                crate::vnc_apple::MIN_DISPLAY_POINTS.1
            );
            // A configured size is asked for as pixels at 1x, so the one oversize
            // the video stream refuses that check-config *can* see is a size
            // already past the picture ceiling: at runtime the engines hold a
            // screen under it, but holding a configured size would open at one
            // the operator did not choose. (A size under the ceiling at 1x may
            // still land over it on a 2x screen; that one is held, like a screen.)
            // The ceiling is a passed stream's, so an RDP target on the bitmap
            // path, whose tiles are coded here at any size, takes any size the
            // host does: a side over the 8192 a Windows host allows (MS-RDPBCGR
            // 3.3.5.3.3, MS-RDPEDISP's monitor layout) is one it would open
            // smaller than configured, so it is refused here by the same rule.
            let bitmap_path = target.protocol == Protocol::Rdp && !target.egfx();
            anyhow::ensure!(
                bitmap_path
                    || target.size.is_none_or(|(w, h)| {
                        crate::video::within_ceiling((u32::from(w), u32::from(h)))
                    }),
                "target {:?} sets a {} size, but the video stream encodes at most a \
                 long side of {} and a short side of {} — set a smaller size, set \
                 egfx = false on an rdp target, or leave the key out",
                target.name,
                size_text(target.size),
                crate::video::MAX_LONG_SIDE,
                crate::video::MAX_SHORT_SIDE
            );
            let most = crate::rdp_client::proto::display::MAX_DIMENSION;
            anyhow::ensure!(
                !bitmap_path
                    || target
                        .size
                        .is_none_or(|(w, h)| u32::from(w) <= most && u32::from(h) <= most),
                "target {:?} sets a {} size, but a Windows host opens a desktop of at most \
                 {most} pixels a side — set a smaller size, or leave the key out",
                target.name,
                size_text(target.size)
            );
            // A size no session would ever state: a plain target is shown at its
            // server's own size, and Standard mode shows the Mac's physical
            // displays as they are.
            if target.size.is_some() && !target.sized() {
                if target.apple() {
                    anyhow::bail!(
                        "target {:?} sets size on subtype \"ard\", which shares the Mac's physical \
                         displays and never sizes them. Remove the key, or set virtual_display = true.",
                        target.name
                    );
                }
                anyhow::bail!(
                    "target {:?} sets size on a plain vnc target, which is shown at its server's \
                     own size and never sizes it. Remove the key, or set subtype = \"wlshare\" \
                     for a wlshare server.",
                    target.name
                );
            }
            // A virtual display opens at the client's density under a ceiling of
            // pixels, so a size past the ceiling's points at 2x would be shrunk for
            // a Retina client after the picker had stated it.
            let (most_w, most_h) = crate::vnc_apple::POINTS_AT_ANY_DENSITY;
            anyhow::ensure!(
                !target.has_virtual_display()
                    || target.size.is_none_or(|(w, h)| w <= most_w && h <= most_h),
                "target {:?} sets a {} size, but a Mac's virtual display holds at most \
                 {most_w}x{most_h} on a Retina client, which opens it at 2x — set a size \
                 within that, or leave the key out",
                target.name,
                size_text(target.size)
            );
            // The graphics pipeline is RDP's alone: EGFX is an RDP channel, so on a
            // VNC target the key could only be a belief about the wrong protocol,
            // and either value would be silently inert.
            anyhow::ensure!(
                target.egfx.is_none() || target.protocol == Protocol::Rdp,
                "target {:?} sets egfx on a {} target, and only rdp has a graphics pipeline \
                 to switch. Remove the key.",
                target.name,
                target.protocol.name()
            );
            // A count of virtual displays is a count the engine asks the remote
            // for, and three remotes create them: a Windows host, a Mac in High
            // Performance mode and wlshare on sway. On any other target the key
            // would be read and change nothing.
            anyhow::ensure!(
                (1..=MAX_VIRTUAL_DISPLAYS).contains(&target.virtual_displays),
                "target {:?} sets virtual_displays = {}, which must be 1 to {MAX_VIRTUAL_DISPLAYS}",
                target.name,
                target.virtual_displays
            );
            anyhow::ensure!(
                target.virtual_displays == 1
                    || target.protocol == Protocol::Rdp
                    || target.subtype == Some(Subtype::ArdHighPerformance)
                    || target.wlshare(),
                "target {:?} sets virtual_displays = {}, and only an rdp target or one with \
                 subtype = \"ard-high-performance\" or subtype = \"wlshare\" lays out more than \
                 one virtual display. Remove the key.",
                target.name,
                target.virtual_displays
            );
            // Two displays are passed, never encoded here: an RDP host's as its
            // pipeline, which the bitmap path does not have.
            anyhow::ensure!(
                target.virtual_displays == 1 || target.protocol != Protocol::Rdp || target.egfx(),
                "target {:?} sets virtual_displays = {} with egfx = false, and two displays are \
                 passed as the graphics pipeline, never encoded here. Remove one of the keys.",
                target.name,
                target.virtual_displays
            );
            // A gateway built without the `wlshare` feature has nothing of
            // wlshare's in it to speak to the subtype with. A plain `vnc` target
            // still reads a wlshare server through the RFB baseline.
            #[cfg(not(feature = "wlshare"))]
            anyhow::ensure!(
                target.subtype != Some(Subtype::Wlshare),
                "target {:?} is subtype \"wlshare\", and this gateway was built without its \
                 `wlshare` feature. Use a build with the feature, or make the target a plain \
                 \"vnc\" one by removing the subtype.",
                target.name
            );
            // Which credentials a VNC target may carry is the subtype's to say:
            // an Apple subtype authenticates an account to a Mac and nothing else,
            // while a plain target carries an account for RSA-AES, the machine's
            // secret for VncAuth, or both for the server's offer to decide. A
            // credential is refused where it cannot be used rather than quietly
            // ignored, which is how a password ends up authenticating nobody.
            match (target.protocol, target.subtype) {
                (Protocol::Vnc, Some(subtype @ (Subtype::Ard | Subtype::ArdHighPerformance))) => {
                    let name = subtype.name();
                    anyhow::ensure!(
                        !target.username.is_empty() && target.password_ref.is_some(),
                        "target {:?} is subtype {name:?} but has no username and password_ref — \
                         both are needed, and on a Mac they are an account's there",
                        target.name
                    );
                    anyhow::ensure!(
                        target.vnc_password_ref.is_none(),
                        "target {:?} is subtype {name:?} but sets vnc_password_ref, which only a \
                         plain \"vnc\" target uses — Apple's authentication carries the \
                         account credentials above instead",
                        target.name
                    );
                }
                (Protocol::Vnc, None | Some(Subtype::Wlshare)) => {
                    anyhow::ensure!(
                        target.username.is_empty() || target.password_ref.is_some(),
                        "target {:?} is protocol \"vnc\" and sets username without password_ref — \
                         RSA-AES carries the two together; a VNC server's own password goes \
                         in vnc_password_ref, and a Mac account under subtype = \"ard\"",
                        target.name
                    );
                }
                // The protocols without subtypes are named rather than left to a
                // catch-all, so that a second VNC subtype cannot land here and
                // be told it belongs to another protocol. Adding one stops the
                // build until this match says what it means.
                (Protocol::Rdp, Some(subtype)) => anyhow::bail!(
                    "target {:?} is protocol \"rdp\" and sets subtype {:?}, which only \"vnc\" \
                     targets have",
                    target.name,
                    subtype.name()
                ),
                // The client offers only NLA, and CredSSP has nothing to log on
                // with unless both are set.
                (Protocol::Rdp, None) => {
                    anyhow::ensure!(
                        !target.username.is_empty() && target.password_ref.is_some(),
                        "target {:?} is protocol \"rdp\" and needs both username and password_ref — \
                         this client logs on only through NLA, which carries the two together",
                        target.name
                    );
                }
            }
            if target.protocol != Protocol::Vnc {
                anyhow::ensure!(
                    target.vnc_password_ref.is_none(),
                    "target {:?} is protocol {:?} but sets vnc_password_ref, which only \"vnc\" \
                     targets use",
                    target.name,
                    target.protocol.name()
                );
            }
            if target.protocol != Protocol::Rdp {
                anyhow::ensure!(
                    target.domain.is_none(),
                    "target {:?} is protocol {:?} but sets domain, which only \"rdp\" targets use",
                    target.name,
                    target.protocol.name()
                );
            }
        }
        config.check_passwords()?;
        Ok(config)
    }

    /// Every password a target names is in `[passwords]`, every value there but a
    /// placeholder has the shape of one `zdesk password encrypt` prints,
    /// `[server].site_passwd_hash` the shape of what `zdesk password hash` does, and a
    /// `[master]` block is there to open and check them — all of it checked without
    /// the key, which reading a file never has.
    fn check_passwords(&self) -> anyhow::Result<()> {
        if let Some(master) = &self.master {
            master.validate().context("invalid [master]")?;
        }
        for (name, value) in &self.passwords {
            crate::vault::valid_name(name).context("in [passwords]")?;
            if !value.is_empty() {
                crate::vault::check_value(&format!("[passwords].{name}"), value)?;
            }
        }
        anyhow::ensure!(
            self.passwords.values().all(String::is_empty) || self.master.is_some(),
            "[passwords] has no [master] block to open it — `zdesk password master show` or `create` prints one"
        );
        for target in &self.targets {
            for (key, name) in [
                ("password_ref", &target.password_ref),
                ("vnc_password_ref", &target.vnc_password_ref),
            ] {
                let Some(name) = name else { continue };
                anyhow::ensure!(
                    self.passwords.contains_key(name),
                    "target {:?} sets {key} = {name:?}, which [passwords] does not have — \
                     add it as {name} = \"…\", pasting what `zdesk password encrypt` prints",
                    target.name
                );
            }
        }
        if let Some(value) = self.site_passwd_hash() {
            crate::vault::check_hash_value(SITE_PASSWD_HASH, value)?;
            anyhow::ensure!(
                self.master.is_some(),
                "{SITE_PASSWD_HASH} has no [master] block to check it with — `zdesk password master show` or `create` prints one"
            );
        }
        if let Some(value) = self.auth_secret_hash() {
            crate::vault::check_auth_secret_value(AUTH_SECRET_HASH, value)?;
            anyhow::ensure!(
                self.master.is_some(),
                "{AUTH_SECRET_HASH} has no [master] block to check it with — `zdesk password master show` or `create` prints one"
            );
        }
        Ok(())
    }

    /// `[server].auth_secret_hash` as written, when it is there and not blank.
    fn auth_secret_hash(&self) -> Option<&str> {
        self.server
            .as_ref()
            .and_then(|server| server.auth_secret_hash.as_deref())
            .map(str::trim)
            .filter(|value| !value.is_empty())
    }

    /// `[server].site_passwd_hash` as written, when it is there and not blank.
    fn site_passwd_hash(&self) -> Option<&str> {
        self.server
            .as_ref()
            .and_then(|server| server.site_passwd_hash.as_deref())
            .map(str::trim)
            .filter(|value| !value.is_empty())
    }

    /// Whether the web login has a password hash or any target an encrypted
    /// password, and so whether this file needs its master password before it can
    /// serve. A placeholder needs none.
    pub fn needs_master(&self) -> bool {
        self.site_passwd_hash().is_some()
            || self.auth_secret_hash().is_some()
            || self.targets.iter().any(|target| {
                [&target.password_ref, &target.vnc_password_ref]
                    .into_iter()
                    .flatten()
                    .any(|name| {
                        self.passwords
                            .get(name)
                            .is_some_and(|value| !value.is_empty())
                    })
            })
    }

    /// The key that opens this file's `[passwords]`, from `master`.
    pub fn key(&self, master: &MasterPassword) -> anyhow::Result<Key> {
        let section = self
            .master
            .as_ref()
            .context("the config has no [master] block — `zdesk password master show` or `create` prints one")?;
        Key::derive(master, section)
    }

    /// Open the web login's bcrypt hash, and decrypt every
    /// password a target names into the target, with the key from [`Self::key`]. A file that has none, or only
    /// placeholders, needs no key, and is given `None`; a placeholder leaves its
    /// password empty.
    pub fn unlock(&mut self, key: Option<&Key>) -> anyhow::Result<()> {
        if !self.needs_master() {
            return Ok(());
        }
        let key =
            key.context("the config names passwords, and nothing gave its master password")?;
        if let Some(value) = self.site_passwd_hash() {
            let hash = key.open_hash(SITE_PASSWD_HASH, value)?;
            if let Some(server) = &mut self.server {
                server.site_passwd_bcrypt = Some(OpenedHash(hash));
            }
        }
        if let Some(value) = self.auth_secret_hash() {
            let digest = key.open_auth_secret(AUTH_SECRET_HASH, value)?;
            if let Some(server) = &mut self.server {
                server.auth_secret_digest = Some(OpenedDigest(digest));
            }
        }
        let open = |name: &str| match self.passwords[name].as_str() {
            "" => Ok(String::new()),
            value => key.decrypt(&format!("[passwords].{name}"), value),
        };
        for target in &mut self.targets {
            if let Some(name) = &target.password_ref {
                target.password = open(name)?.into();
            }
            if let Some(name) = &target.vnc_password_ref {
                target.vnc_password = open(name)?.into();
            }
        }
        Ok(())
    }

    /// The master password a served gateway opens this file with: the one in the
    /// file `[server].master_password_file` names. Never the keychain, which is the
    /// TUI's, and never asked at a terminal — a gateway is started as often by a
    /// service manager as by hand, and the two must start the same way.
    ///
    /// `config_dir` is what a relative `master_password_file` is taken from.
    pub fn served_master(&self, config_dir: &Path) -> anyhow::Result<MasterPassword> {
        let file = self
            .served_master_file()?
            .context("the config names no [server].master_password_file")?;
        MasterPassword::read_file(&config_dir.join(file))
            .context("invalid [server].master_password_file")
    }

    /// `[server].master_password_file`, which a served config that names passwords
    /// must set. Checked without reading the file, so `check-config` refuses what
    /// `serve` would.
    fn served_master_file(&self) -> anyhow::Result<Option<&Path>> {
        let file = self
            .server
            .as_ref()
            .and_then(|server| server.master_password_file.as_deref());
        anyhow::ensure!(
            file.is_some() || !self.needs_master(),
            "the config names passwords: name a file holding the master password in \
             [server].master_password_file"
        );
        Ok(file)
    }

    /// Resolve the runtime configuration of a managed local instance: its private
    /// endpoint and a freshly minted token.
    ///
    /// Both are arguments here rather than a default that
    /// `[server]` could override, which is what [`Audience::Worker`] enforces on
    /// the way in. `[branding]` is the one thing such a config *may* say about the
    /// gateway itself: it names the instance, and multiple local instances are
    /// easier to tell apart if they can be called different things.
    ///
    /// `state_dir` is the instance directory, where `[meter]` keeps its database, and
    /// `data_dir` is where `[hevc_wasm]` finds its archive; see [`data_dir`].
    #[cfg(feature = "tui")]
    pub fn resolve_worker(
        self,
        token: WorkerToken,
        endpoint: ListenAddr,
        state_dir: &Path,
        data_dir: &Path,
        language: Language,
    ) -> anyhow::Result<AppConfig> {
        let branding = Self::resolve_branding(self.branding.as_ref())?;
        Ok(AppConfig {
            // Only the native control plane reaches this listener. It owns the TCP
            // origin a browser addresses and proxies both HTTP and WebSockets here.
            listen: endpoint,
            targets: self.targets,
            auth: GatewayAuth::Token(token),
            branding,
            meter: Self::resolve_meter(self.meter, state_dir),
            hevc_wasm: Self::resolve_hevc_wasm(self.hevc_wasm, data_dir),
            // The control plane gives each instance an origin of its own.
            base_path: String::new(),
            language,
        })
    }

    /// Where the software HEVC decoder's archive is: the file `[hevc_wasm]` names,
    /// placed in `data_dir`, or with no table the release's own name there if such a
    /// file exists — `None` if not, which is a gateway nobody gave the decoder to.
    /// Only a path: the archive is read and checked when the gateway starts
    /// ([`crate::hevc_wasm::HevcDecoder::load`]), as `[meter]`'s database is opened
    /// then, so a named archive that is missing, and either one that is not the
    /// pinned release, is a refused start.
    /// The software HEVC decoder archive a gateway with `data_dir` would load, as
    /// [`Self::resolve_worker`] places it, for the TUI to say whether it is there.
    pub fn hevc_archive(&self, data_dir: &Path) -> Option<PathBuf> {
        Self::resolve_hevc_wasm(self.hevc_wasm.clone(), data_dir)
    }

    fn resolve_hevc_wasm(section: Option<HevcWasmSection>, data_dir: &Path) -> Option<PathBuf> {
        match section {
            // `join` keeps an absolute path as written.
            Some(section) => Some(data_dir.join(section.archive)),
            None => Some(data_dir.join(crate::hevc_wasm::archive_name()))
                .filter(|archive| archive.is_file()),
        }
    }

    /// The `[meter]` table resolved, its database placed in `state_dir`. `None` unless
    /// the table says `enabled = true`. Its values were checked by [`Self::parse_with`].
    fn resolve_meter(section: Option<MeterSection>, state_dir: &Path) -> Option<MeterConfig> {
        section
            .filter(|section| section.enabled)
            .map(|section| MeterConfig {
                database: section.database_in(state_dir),
                max_records: section.max_records,
            })
    }

    /// The `[branding]` table resolved: the display name (or
    /// [`DEFAULT_BRANDING`]), and the logo with its content type decided.
    ///
    /// Whitespace-only text counts as absent: a heading of one space is not a name
    /// somebody meant to give. Shared by both audiences because it is one table now,
    /// and a second copy of these rules is how the two would come to differ. Failing
    /// here is what puts a bad logo extension in front of `check-config` — both
    /// audiences resolve on the way through it.
    fn resolve_branding(configured: Option<&BrandingSection>) -> anyhow::Result<Branding> {
        let section = configured.cloned().unwrap_or_default();
        Ok(Branding {
            text: section
                .text
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(DEFAULT_BRANDING)
                .to_owned(),
            logo: section.logo.as_deref().map(resolve_logo).transpose()?,
        })
    }

    /// Resolve the runtime configuration with the file's own listen address.
    /// See [`Self::resolve_with`] for the overriding form.
    ///
    /// For checking a config that may not be in any file: the state and data
    /// directories are the working directory, and nothing is opened in either.
    pub fn resolve(self) -> anyhow::Result<AppConfig> {
        self.resolve_with(None, Path::new(""), Path::new(""))
    }

    /// Resolve the runtime configuration: validate the web-login credential and
    /// carry over every target profile (the browser picks one after login).
    ///
    /// `listen` is `--listen`/`ZDESK_LISTEN` when either was given, and it wins
    /// over `[server].listen`. That is the whole precedence: one address, from the
    /// command line if it is there and from the file otherwise.
    ///
    /// `state_dir` is where `[meter]` keeps its database; see [`state_dir`].
    /// `data_dir` is where `[hevc_wasm]` finds its archive; see [`data_dir`].
    pub fn resolve_with(
        self,
        listen: Option<&str>,
        state_dir: &Path,
        data_dir: &Path,
    ) -> anyhow::Result<AppConfig> {
        let server = self.server.unwrap_or_default();
        let listen = match (listen, server.listen.as_deref()) {
            (Some(value), _) => parse_listen(value).context("invalid --listen address")?,
            (None, Some(value)) => parse_listen(value).context("invalid [server].listen")?,
            (None, None) => ListenAddr::Tcp(DEFAULT_LISTEN.to_owned()),
        };
        let base_path = server
            .base_path
            .as_deref()
            .map(parse_base_path)
            .transpose()
            .context("invalid [server].base_path")?
            .unwrap_or_default();
        let auth = Self::resolve_auth(&server)?;
        let branding = Self::resolve_branding(self.branding.as_ref())?;
        Ok(AppConfig {
            listen,
            // Non-empty is guaranteed by `parse`.
            targets: self.targets,
            auth,
            branding,
            meter: Self::resolve_meter(self.meter, state_dir),
            hevc_wasm: Self::resolve_hevc_wasm(self.hevc_wasm, data_dir),
            base_path,
            language: server.language.unwrap_or_default(),
        })
    }

    /// The served gateway's way in: the `[server]` username and password, or the
    /// proxy in front by its secret, one and never both.
    fn resolve_auth(server: &ServerSection) -> anyhow::Result<GatewayAuth> {
        let set = |value: &Option<String>| {
            value
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let username = set(&server.site_username);
        let hash = set(&server.site_passwd_hash);
        let sign_out = set(&server.sign_out_url);
        if let Some(secret) = set(&server.auth_secret_hash) {
            anyhow::ensure!(
                username.is_none() && hash.is_none(),
                "{AUTH_SECRET_HASH} leaves the login to the proxy in front, so \
                 [server].site_username and [server].site_passwd_hash must not be set"
            );
            crate::vault::check_auth_secret_value(AUTH_SECRET_HASH, &secret)?;
            let sign_out = sign_out
                .map(|url| parse_sign_out_url(&url).map(|()| url))
                .transpose()
                .context("invalid [server].sign_out_url")?;
            // The digest is `None` here when the file was only checked, never
            // unlocked; such a secret lets nobody in (see `HeaderSecret::admits`).
            return Ok(GatewayAuth::Header(HeaderSecret::new(
                server.auth_secret_digest.as_ref().map(|digest| digest.0),
                sign_out,
            )));
        }
        anyhow::ensure!(
            sign_out.is_none(),
            "[server].sign_out_url is where log out goes when the login is the proxy's, \
             and {AUTH_SECRET_HASH} is not set"
        );
        let (Some(username), Some(hash)) = (username, hash) else {
            anyhow::bail!(
                "[server].site_username and [server].site_passwd_hash are required — \
                 site_passwd_hash is what `zdesk password hash` prints — unless \
                 {AUTH_SECRET_HASH}, what `zdesk password auth-secret` prints, leaves the \
                 login to the proxy in front"
            );
        };
        crate::vault::check_hash_value(SITE_PASSWD_HASH, &hash)?;
        // The hash is `None` here when the file was only checked, never unlocked;
        // such a login lets nobody in (see `SiteLogin::verify`).
        let login = SiteLogin::new(
            &username,
            server
                .site_passwd_bcrypt
                .as_ref()
                .map(|hash| hash.0.clone()),
        )
        .context("invalid [server] web login")?;
        Ok(GatewayAuth::Login(login))
    }
}

/// Check a `[server].sign_out_url`: a path on the page's own origin, or an
/// `https://` address. Nothing else, since it is where a page that served over
/// HTTPS sends its user next.
///
/// Read as the page's browser reads it, by the WHATWG URL parser `url` implements.
/// An address is written out as `https://` and must parse with a host, so one the
/// browser would refuse to go to, which would leave the page where it was after its
/// login had ended, is refused here. `https:host/…` is not one: against an `https`
/// page a browser takes it as a path. A path starts with one `/`, and neither `//`
/// nor `/\` (a backslash is a slash there), which a browser would take off the
/// origin, and must stay on the origin it is resolved against.
fn parse_sign_out_url(value: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        !value.chars().any(|c| c.is_whitespace() || c.is_control()),
        "{value:?} has a space or a control character in it"
    );
    if value.starts_with("https://") {
        let address = url::Url::parse(value).with_context(|| format!("{value:?} is not a URL"))?;
        anyhow::ensure!(
            address.host().is_some(),
            "{value:?} is not an https:// address"
        );
        return Ok(());
    }
    let page = url::Url::parse("https://gateway.invalid/").expect("a valid URL");
    let on_origin = value.starts_with('/')
        && !value.starts_with("//")
        && !value.starts_with("/\\")
        && page
            .join(value)
            .is_ok_and(|path| path.origin() == page.origin());
    anyhow::ensure!(
        on_origin,
        "{value:?} is neither a path on the page's origin, such as /oauth2/sign_out, \
         nor an https:// address"
    );
    Ok(())
}

/// Validate a base path and return it as the router mounts it: `/zdesk`, with no
/// trailing slash, or empty for `/` or nothing, the root it would be without one.
///
/// One trailing slash is taken off, since `/zdesk/` is the same place written as a
/// directory. Each segment is letters, digits, `-`, `.`, `_` or `~` and not `.` or
/// `..`: the path is written into the page's `<base href>` and the cookie's `Path`
/// as it is, so it is held to what needs no escaping in either, and to what a
/// browser would not normalise into another path before asking for it.
fn parse_base_path(value: &str) -> anyhow::Result<String> {
    let value = value.trim();
    let path = value.strip_suffix('/').unwrap_or(value);
    if path.is_empty() {
        return Ok(String::new());
    }
    let segments = path.strip_prefix('/').with_context(|| {
        format!("{value:?} does not start with / — write it as the proxy's path, as in \"/zdesk\"")
    })?;
    for segment in segments.split('/') {
        anyhow::ensure!(
            !segment.is_empty() && segment != "." && segment != "..",
            "{value:?} has an empty, . or .. segment"
        );
        anyhow::ensure!(
            segment
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-._~".contains(&byte)),
            "{value:?} has a character other than letters, digits, -, ., _ and ~"
        );
    }
    Ok(path.to_owned())
}

/// Validate a listen address and return it in the form the bind path uses.
///
/// `unix:<path>` is taken as written, path and all: everything after the prefix is
/// the socket's path, including anything that looks like a port, because a file
/// name is not parsed for one.
///
/// Otherwise it is TCP, and a port is required rather than defaulted: this value is
/// written in exactly one place now, so `0.0.0.0` on its own is far more likely to
/// be somebody who thinks they also said which port than somebody asking for 52380.
/// `0` is a legitimate port here — it is how the kernel is asked for an ephemeral
/// one.
///
/// An IPv6 literal must be bracketed, because without brackets there is nothing to
/// tell `::1` from `<host>:<port>`: `::1` alone would be read as host `::` on port
/// 1, which is a plausible address and the wrong one. Rather than guess, the
/// unbracketed form is refused and the message says so.
fn parse_listen(value: &str) -> anyhow::Result<ListenAddr> {
    let value = value.trim();
    if let Some(path) = value.strip_prefix(UNIX_LISTEN_PREFIX) {
        anyhow::ensure!(
            !path.is_empty(),
            "{UNIX_LISTEN_PREFIX} names no socket — write the path out, as in \
             \"{UNIX_LISTEN_PREFIX}/run/zdesk/gateway.sock\""
        );
        // Refused here, at the one place the address is read, rather than at the
        // bind: `std::os::unix::net` does not exist on Windows, so a gateway there
        // has no socket to offer and should say so before it reports a listener.
        #[cfg(not(unix))]
        anyhow::bail!(
            "{UNIX_LISTEN_PREFIX}{path} — Unix sockets are not supported on Windows; \
             listen on host:port, as in \"{DEFAULT_LISTEN}\""
        );
        #[cfg(unix)]
        return Ok(ListenAddr::Unix(PathBuf::from(path)));
    }
    let (host, port) = value.rsplit_once(':').with_context(|| {
        format!("{value:?} is not host:port — the port is required, as in \"{DEFAULT_LISTEN}\"")
    })?;
    anyhow::ensure!(
        !host.is_empty(),
        "{value:?} names no host — write the interface out, as in \"0.0.0.0:{port}\""
    );
    let port: u16 = port
        .parse()
        .with_context(|| format!("{port:?} is not a port number (0-65535)"))?;
    // Brackets as well as colons: `[localhost]:52380` has no colon in its host and
    // would otherwise pass here, to fail at `lookup_host` on the way up instead —
    // which is a config mistake reported as a resolver one. A bracket is only ever
    // an IPv6 literal's, so anything wearing them has to be one.
    if host.contains([':', '[', ']']) {
        let literal = host
            .strip_prefix('[')
            .and_then(|h| h.strip_suffix(']'))
            .with_context(|| {
                format!(
                    "a host with a colon or brackets must be a bracketed IPv6 \
                     address, as in \"[::1]:{port}\""
                )
            })?;
        literal
            .parse::<std::net::Ipv6Addr>()
            .with_context(|| format!("{literal:?} is not an IPv6 address"))?;
    }
    Ok(ListenAddr::Tcp(format!("{host}:{port}")))
}

/// Load the config file: the explicit `--config` path, or the global path of the
/// installed layout. Returns the parsed file and the path it came from.
pub fn load(explicit: Option<&Path>) -> anyhow::Result<(ConfigFile, PathBuf)> {
    let path = config_path(explicit)?;
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("failed to read config file {}", path.display()))?;
    let config =
        ConfigFile::parse(&text).with_context(|| format!("in config file {}", path.display()))?;
    Ok((config, path))
}

/// Validate candidate config text the way a deployed browser gateway reads it.
///
/// This lives in the ordinary config module so `check-config` remains useful in
/// feature-minimal builds without pulling in the managed-instance substrate.
pub fn check(text: &str) -> anyhow::Result<()> {
    let file = ConfigFile::parse(text)?;
    file.served_master_file()?;
    file.resolve().map(|_| ())
}

/// Read config text from a file, or from stdin when no path is given.
///
/// Stdin accepts text from an editor that has not been saved, so there is no file
/// to name yet.
pub fn read_candidate(path: Option<&Path>) -> anyhow::Result<String> {
    match path {
        Some(path) => std::fs::read_to_string(path)
            .with_context(|| format!("failed to read {}", path.display())),
        None => {
            let mut text = String::new();
            std::io::stdin()
                .read_to_string(&mut text)
                .context("failed to read the config from stdin")?;
            Ok(text)
        }
    }
}

/// Which config file to read: the one named, or the installed one.
pub fn config_path(explicit: Option<&Path>) -> anyhow::Result<PathBuf> {
    match explicit {
        Some(path) => Ok(path.to_path_buf()),
        None => installed_config_path().context(
            "no --config given and not running from an installed layout — \
             pass --config <path>",
        ),
    }
}

/// The one global config location for the running installation.
pub fn installed_config_path() -> Option<PathBuf> {
    Some(installed_layout()?.config)
}

/// Paths belonging to one recognized installation.
struct InstalledLayout {
    config: PathBuf,
    /// Where the gateway writes what it keeps between runs, outside the replaced files.
    state_dir: PathBuf,
}

/// The `[meter]` database's file name when the config names none.
const METER_DATABASE: &str = "meter.sqlite3";

/// The state directory of a gateway serving the config at `config`: the installation's
/// when that is the installed config, and otherwise the config file's own directory.
pub fn state_dir(config: &Path) -> PathBuf {
    if let Some(layout) = installed_layout()
        && layout.config == config
    {
        return layout.state_dir;
    }
    config.parent().map_or_else(PathBuf::new, Path::to_path_buf)
}

/// Where the gateway finds the files that come with its version but no build
/// holds — the software HEVC decoder's archive: `share/zdesk` in its release
/// tree, beside the `share/doc/zdesk` every release target installs. That is
/// `/usr/share/zdesk` for the `.deb` and `.rpm`, `/usr/local/share/zdesk` for
/// the macOS `.pkg`, `share\zdesk` under the `.msi`'s install directory,
/// and `/opt/zdesk/versions/<version>/share/zdesk` in the container image.
/// They follow the binary, not the config, and are
/// replaced with it: they are pinned to its version, unlike the state directory.
///
/// A binary outside a release tree — a Cargo build — has `outside`: the config's
/// directory, or the worker's instance's.
pub fn data_dir(outside: &Path) -> PathBuf {
    running_exe()
        .and_then(|exe| data_dir_for_exe(&exe))
        .unwrap_or_else(|| outside.to_path_buf())
}

/// Every release target puts the binary in a release tree's `bin`.
fn data_dir_for_exe(exe: &Path) -> Option<PathBuf> {
    let bin_dir = exe.parent()?;
    if !bin_dir.file_name()?.eq_ignore_ascii_case("bin") {
        return None;
    }
    Some(bin_dir.parent()?.join("share").join("zdesk"))
}

/// The executable that is actually running, through any link to it: the
/// container's `/opt/zdesk/current` is one.
fn running_exe() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    Some(exe.canonicalize().unwrap_or(exe))
}

/// Resolve the package-manager layout or the container image's versioned layout
/// from the executable that is actually running.
fn installed_layout() -> Option<InstalledLayout> {
    installed_layout_for_exe(&running_exe()?)
}

fn installed_layout_for_exe(exe: &Path) -> Option<InstalledLayout> {
    let bin_dir = exe.parent()?;

    // Native Linux packages own the executable at its FHS path. Configuration is
    // administrator-created under /etc, not under /usr: package removal must not
    // delete a file containing credentials.
    if bin_dir == Path::new("/usr/bin") {
        return Some(InstalledLayout {
            config: "/etc/zdesk/zdesk.toml".into(),
            state_dir: "/var/lib/zdesk".into(),
        });
    }

    // The macOS package is the same direct layout under the locally managed
    // prefix. Its configuration follows that prefix as well.
    if bin_dir == Path::new("/usr/local/bin") {
        return Some(InstalledLayout {
            config: "/usr/local/etc/zdesk/zdesk.toml".into(),
            state_dir: "/usr/local/var/zdesk".into(),
        });
    }

    // By default the Windows package installs the same tree under %ProgramFiles%\zdesk:
    // <root>\bin\zdesk.exe, and the tree is relocatable. Its configuration lives
    // outside that tree, under %ProgramData%, for the same reason as /etc above —
    // replacing the unpacked release must not touch a file holding credentials.
    #[cfg(windows)]
    if bin_dir
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("bin"))
        && let Some(program_data) = std::env::var_os("ProgramData")
    {
        let program_data = PathBuf::from(program_data).join("zdesk");
        return Some(InstalledLayout {
            config: program_data.join("zdesk.toml"),
            state_dir: program_data,
        });
    }

    // The container image (packaging/Dockerfile) puts the binary at
    // <prefix>/versions/<version>/bin/zdesk, while configuration and state live
    // outside the version, under /opt/zdesk/etc and /opt/zdesk/var.
    let version_root = bin_dir.parent()?;
    let versions_dir = version_root.parent()?;
    if versions_dir.file_name()? != "versions" {
        return None;
    }
    let prefix = versions_dir.parent()?;
    Some(InstalledLayout {
        config: prefix.join("etc/zdesk.toml"),
        state_dir: prefix.join("var"),
    })
}

/// A test's config text with the `[master]` and `[passwords]` blocks its targets'
/// `password_ref`s and `vnc_password_ref`s need, and the `[master]` its
/// `site_passwd_hash` needs, so a fixture names its passwords the way a real config
/// does without spelling out tables only their shape is checked in. The values open under no key: [`ConfigFile::unlock`] is the vault's
/// tests' to drive.
#[cfg(test)]
pub(crate) fn vaulted(text: &str) -> String {
    const SALT: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
    let value = format!("{}{}", crate::vault::PREFIX, "A".repeat(40));
    let mut names = std::collections::BTreeSet::new();
    let mut rest = text;
    while let Some(at) = rest.find("password_ref = \"") {
        rest = &rest[at + "password_ref = \"".len()..];
        let end = rest.find('"').unwrap_or(rest.len());
        names.insert(rest[..end].to_owned());
    }
    if names.is_empty() {
        return if text.contains(crate::vault::PREFIX) {
            format!("{text}\n\n[master]\nsalt = \"{SALT}\"\ncheck = \"{SALT}\"\n")
        } else {
            text.to_owned()
        };
    }
    let mut out =
        format!("{text}\n\n[master]\nsalt = \"{SALT}\"\ncheck = \"{SALT}\"\n\n[passwords]\n");
    for name in names {
        out.push_str(&format!("{name} = \"{value}\"\n"));
    }
    out
}

#[cfg(test)]
impl ConfigFile {
    /// [`Self::parse`] of [`vaulted`] text.
    pub(crate) fn parse_fixture(text: &str) -> anyhow::Result<Self> {
        Self::parse(&vaulted(text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_paths_follow_each_install_layout() {
        let linux = installed_layout_for_exe(Path::new("/usr/bin/zdesk")).unwrap();
        assert_eq!(linux.config, Path::new("/etc/zdesk/zdesk.toml"));
        assert_eq!(linux.state_dir, Path::new("/var/lib/zdesk"));

        let mac = installed_layout_for_exe(Path::new("/usr/local/bin/zdesk")).unwrap();
        assert_eq!(mac.config, Path::new("/usr/local/etc/zdesk/zdesk.toml"));
        assert_eq!(mac.state_dir, Path::new("/usr/local/var/zdesk"));

        // The container's tree is a Unix one; on Windows any `bin` directory is
        // the package's tree, which is the arm below.
        #[cfg(unix)]
        {
            let quick =
                installed_layout_for_exe(Path::new("/srv/zdesk/versions/0.0.144/bin/zdesk"))
                    .unwrap();
            assert_eq!(quick.config, Path::new("/srv/zdesk/etc/zdesk.toml"));
            assert_eq!(quick.state_dir, Path::new("/srv/zdesk/var"));
        }

        #[cfg(windows)]
        {
            let installed =
                installed_layout_for_exe(Path::new(r"C:\Program Files\zdesk\bin\zdesk.exe"))
                    .unwrap();
            let program_data = PathBuf::from(std::env::var_os("ProgramData").unwrap());
            assert_eq!(
                installed.config,
                program_data.join("zdesk").join("zdesk.toml")
            );
            assert_eq!(installed.state_dir, program_data.join("zdesk"));
        }

        assert!(installed_layout_for_exe(Path::new("/checkout/target/debug/zdesk")).is_none());
    }

    #[test]
    fn the_data_directory_is_share_zdesk_in_each_release_tree() {
        let data = |exe: &str| data_dir_for_exe(Path::new(exe));
        assert_eq!(
            data("/usr/bin/zdesk"),
            Some("/usr/share/zdesk".into()),
            ".deb and .rpm"
        );
        assert_eq!(
            data("/usr/local/bin/zdesk"),
            Some("/usr/local/share/zdesk".into()),
            ".pkg"
        );
        assert_eq!(
            data("/opt/zdesk/versions/0.0.294/bin/zdesk"),
            Some("/opt/zdesk/versions/0.0.294/share/zdesk".into()),
            "the container image"
        );
        assert_eq!(
            data("/home/me/zdesk-0.0.294-linux-x86_64/bin/zdesk"),
            Some("/home/me/zdesk-0.0.294-linux-x86_64/share/zdesk".into()),
            "any other release tree"
        );
        #[cfg(windows)]
        assert_eq!(
            data(r"C:\Program Files\zdesk\bin\zdesk.exe"),
            Some(PathBuf::from(r"C:\Program Files\zdesk\share\zdesk")),
            ".msi"
        );
        assert_eq!(data("/checkout/target/debug/zdesk"), None, "a Cargo build");
    }

    #[test]
    fn a_config_outside_an_installation_keeps_state_in_its_own_directory() {
        assert_eq!(
            state_dir(Path::new("/home/me/zdesk/uat.toml")),
            Path::new("/home/me/zdesk")
        );
        assert_eq!(
            state_dir(Path::new("uat.toml")),
            Path::new(""),
            "the working directory"
        );
    }

    /// A value with a login hash's shape that no key opens.
    fn a_login_hash() -> String {
        format!("{}{}", crate::vault::PREFIX, "A".repeat(40))
    }

    /// The web login's `site_username` and `site_passwd_hash` lines, for configs
    /// that get resolved — resolve requires the login.
    fn site_login_lines() -> String {
        format!(
            "site_username = \"admin\"\nsite_passwd_hash = \"{}\"",
            a_login_hash()
        )
    }

    fn minimal() -> String {
        format!(
            r#"
            [server]
            {}

            [[targets]]
            name = "one"
            protocol = "rdp"
            username = "u"
            password_ref = "p"
            host = "192.0.2.10"
            "#,
            site_login_lines()
        )
    }

    /// Two constants, one number: the served default address and the port the TUI
    /// takes when nothing says otherwise cannot drift apart silently.
    #[test]
    fn the_default_listen_address_is_the_default_port() {
        assert_eq!(DEFAULT_LISTEN, format!("127.0.0.1:{DEFAULT_PORT}"));
    }

    #[test]
    fn minimal_config_gets_defaults() {
        let config = ConfigFile::parse_fixture(&minimal())
            .unwrap()
            .resolve()
            .unwrap();
        assert_eq!(config.listen.to_string(), DEFAULT_LISTEN);
        let login = config.auth.login().expect("a served gateway logs in");
        assert_eq!(login.username(), "admin");
        assert_eq!(config.targets.len(), 1);
        let t = &config.targets[0];
        assert_eq!(t.name, "one");
        assert_eq!(t.protocol, Protocol::Rdp);
        assert_eq!((t.host.as_str(), t.port), ("192.0.2.10", 3389));
        assert_eq!(t.size, None, "no size is configured");
        assert_eq!(t.kept_size(), DEFAULT_SIZE);
        assert_eq!(
            (
                t.username.as_str(),
                t.password_ref.as_deref(),
                t.domain.as_deref()
            ),
            ("u", Some("p"), None)
        );
        assert!(
            t.password.is_empty(),
            "a password is the vault's to open, not the parser's"
        );
        assert!(t.egfx(), "the graphics pipeline is on unless turned off");
        assert!(
            !t.sound(Choices::default()),
            "the remote's sound is taken only where it is chosen"
        );
    }

    /// A config with one `[server]` line under test.
    fn with_server(line: &str) -> String {
        format!(
            r#"
            [server]
            {line}
            {}

            [[targets]]
            name = "one"
            protocol = "rdp"
            username = "u"
            password_ref = "p"
            host = "192.0.2.10"
            "#,
            site_login_lines()
        )
    }

    fn resolved(line: &str) -> AppConfig {
        ConfigFile::parse_fixture(&with_server(line))
            .unwrap()
            .resolve()
            .unwrap()
    }

    /// One key, and it carries both halves, an IPv6 host in brackets.
    #[test]
    fn a_listen_address_is_one_key() {
        assert_eq!(
            resolved(r#"listen = "0.0.0.0:8080""#).listen.to_string(),
            "0.0.0.0:8080"
        );
        assert_eq!(
            resolved(r#"listen = "[::1]:52380""#).listen.to_string(),
            "[::1]:52380"
        );
        assert_eq!(
            resolved(r#"listen = "localhost:52380""#).listen.to_string(),
            "localhost:52380"
        );
        // Trimmed: a stray space cannot become part of an address.
        assert_eq!(
            resolved(r#"listen = "  127.0.0.1:1  ""#).listen.to_string(),
            "127.0.0.1:1"
        );
        // Port 0 is how the kernel is asked for an ephemeral one.
        assert_eq!(
            resolved(r#"listen = "127.0.0.1:0""#).listen.to_string(),
            "127.0.0.1:0"
        );
    }

    /// The other kind of address, for a gateway that answers a reverse proxy on
    /// the same machine instead of a browser directly.
    #[cfg(unix)]
    #[test]
    fn a_unix_socket_is_a_listen_address_too() {
        assert_eq!(
            resolved(r#"listen = "unix:/run/zdesk/gateway.sock""#).listen,
            ListenAddr::Unix(PathBuf::from("/run/zdesk/gateway.sock"))
        );
        // Everything after the prefix is the path — a file name is not parsed for
        // a port, however much of one it looks like.
        assert_eq!(
            resolved(r#"listen = "unix:/tmp/gw:52380.sock""#).listen,
            ListenAddr::Unix(PathBuf::from("/tmp/gw:52380.sock"))
        );
        // Relative is allowed: it is a path, and a service's working directory is
        // its own business.
        assert_eq!(
            resolved(r#"listen = "unix:gateway.sock""#).listen,
            ListenAddr::Unix(PathBuf::from("gateway.sock"))
        );
        // It round-trips through the display form, which is what the log prints.
        assert_eq!(
            resolved(r#"listen = "unix:/run/gw.sock""#)
                .listen
                .to_string(),
            "unix:/run/gw.sock"
        );
        // A prefix and nothing else names no socket.
        let err = ConfigFile::parse_fixture(&with_server(r#"listen = "unix:""#))
            .and_then(ConfigFile::resolve)
            .expect_err("a prefix is not a path");
        assert!(format!("{err:#}").contains("[server].listen"), "{err:#}");
    }

    /// Where there are no Unix sockets the address is refused by name, before any
    /// bind — not reported as a listener that then fails to exist.
    #[cfg(not(unix))]
    #[test]
    fn a_unix_socket_is_refused_where_there_are_none() {
        let err = ConfigFile::parse_fixture(&with_server(r#"listen = "unix:/run/gw.sock""#))
            .and_then(ConfigFile::resolve)
            .expect_err("no Unix sockets on this platform");
        let text = format!("{err:#}");
        assert!(text.contains("not supported on Windows"), "{text}");
        assert!(
            text.contains("unix:/run/gw.sock"),
            "it names the address: {text}"
        );
    }

    #[test]
    fn a_listen_address_that_is_not_host_port_is_refused() {
        for bad in [
            // Half an address. A defaulted port here would silently serve
            // something other than what was written.
            "0.0.0.0",
            "localhost",
            // Unbracketed IPv6: `::1` reads as host `::` on port 1, which is a
            // plausible address and the wrong one, so it is refused rather than
            // guessed at.
            "::1",
            "::1:52380",
            "[::1:52380",
            "[::zz]:52380",
            // Brackets are an IPv6 literal's and nothing else's, so a name or an
            // IPv4 address wearing them is a mistake to catch here rather than at
            // the resolver.
            "[localhost]:52380",
            "[127.0.0.1]:52380",
            ":52380",
            "127.0.0.1:",
            "127.0.0.1:notaport",
            "127.0.0.1:65536",
            "127.0.0.1:-1",
        ] {
            let err = ConfigFile::parse_fixture(&with_server(&format!("listen = {bad:?}")))
                .and_then(ConfigFile::resolve)
                .expect_err("should be refused: {bad:?}");
            assert!(
                format!("{err:#}").contains("[server].listen"),
                "{bad:?} was refused without naming the key: {err:#}"
            );
        }
    }

    /// The page is English unless `[server].language` names one of the others, and
    /// a language it does not have is refused, not shown in English.
    #[test]
    fn the_page_language_is_a_server_key() {
        assert_eq!(resolved("").language, Language::En);
        assert_eq!(resolved(r#"language = "zh-TW""#).language, Language::ZhTw);
        assert_eq!(resolved(r#"language = "zh-CN""#).language, Language::ZhCn);
        for bad in ["zh", "fr", "zh_CN"] {
            assert!(
                ConfigFile::parse_fixture(&with_server(&format!("language = {bad:?}"))).is_err(),
                "{bad}"
            );
        }
    }

    /// A base path is mounted without its trailing slash, and the root, written or
    /// not, is no base path.
    #[test]
    fn a_base_path_is_read_as_the_router_mounts_it() {
        for (written, mounted) in [
            ("/zdesk", "/zdesk"),
            ("/zdesk/", "/zdesk"),
            ("/apps/zdesk-1.home_~x", "/apps/zdesk-1.home_~x"),
            ("/", ""),
            ("", ""),
        ] {
            let line = format!("base_path = {written:?}");
            assert_eq!(resolved(&line).base_path, mounted, "{written:?}");
        }
        assert_eq!(resolved("").base_path, "");
    }

    /// What the page's `<base href>` and the cookie's `Path` could not carry as
    /// written, or a browser would ask for as another path, is refused.
    #[test]
    fn a_base_path_that_is_not_a_plain_path_is_refused() {
        for bad in [
            "zdesk",
            "//",
            "/zdesk//",
            "/a//b",
            "/./zdesk",
            "/zdesk/..",
            "/z desk",
            "/z\"desk",
            "/z<desk",
            "/zdesk?x",
            "/zdesk#x",
            "/z%20desk",
            "/zdésk",
        ] {
            let err = ConfigFile::parse_fixture(&with_server(&format!("base_path = {bad:?}")))
                .and_then(ConfigFile::resolve)
                .expect_err("should be refused: {bad:?}");
            assert!(
                format!("{err:#}").contains("[server].base_path"),
                "{bad:?} was refused without naming the key: {err:#}"
            );
        }
    }

    /// `--listen`/`ZDESK_LISTEN` replaces the file's address whole, and is held
    /// to the same shape — an override nobody validated is the one that turns a
    /// typo into a gateway on an address nothing reaches.
    #[test]
    fn the_command_line_listen_address_wins_and_is_checked() {
        let file = ConfigFile::parse_fixture(&with_server(r#"listen = "127.0.0.1:1""#)).unwrap();
        assert_eq!(
            file.clone()
                .resolve_with(Some("0.0.0.0:8080"), Path::new(""), Path::new(""))
                .unwrap()
                .listen
                .to_string(),
            "0.0.0.0:8080"
        );
        // Absent, the file still decides.
        assert_eq!(
            file.clone()
                .resolve_with(None, Path::new(""), Path::new(""))
                .unwrap()
                .listen
                .to_string(),
            "127.0.0.1:1"
        );
        // And a config with no address at all falls back to the default.
        assert_eq!(
            ConfigFile::parse_fixture(&minimal())
                .unwrap()
                .resolve_with(None, Path::new(""), Path::new(""))
                .unwrap()
                .listen
                .to_string(),
            DEFAULT_LISTEN
        );

        let err = file
            .resolve_with(Some("0.0.0.0"), Path::new(""), Path::new(""))
            .unwrap_err();
        assert!(
            format!("{err:#}").contains("--listen"),
            "a bad override must name where it came from: {err:#}"
        );
    }

    #[test]
    fn branding_defaults_and_overrides() {
        // Unset → the default name, no logo.
        let config = ConfigFile::parse_fixture(&minimal())
            .unwrap()
            .resolve()
            .unwrap();
        assert_eq!(config.branding.text, DEFAULT_BRANDING);
        assert!(config.branding.logo.is_none());

        // Set → carried through, trimmed. A top-level table, which is the only
        // place it lives: an app instance's config has no [server] block to hold it.
        let toml = format!(
            r#"
            [branding]
            text = "  Acme Remote  "
            logo = "/etc/zdesk/acme.png"

            [server]
            {}

            [[targets]]
            name = "one"
            protocol = "rdp"
            username = "u"
            password_ref = "p"
            host = "192.0.2.10"
            "#,
            site_login_lines()
        );
        let config = ConfigFile::parse_fixture(&toml).unwrap().resolve().unwrap();
        assert_eq!(config.branding.text, "Acme Remote");
        let logo = config.branding.logo.expect("the logo was configured");
        let LogoSource::File(path) = &logo.source else {
            panic!("a plain string is a path");
        };
        assert_eq!(path, &PathBuf::from("/etc/zdesk/acme.png"));
        assert_eq!(logo.mime, "image/png");

        // Whitespace-only → falls back to the default.
        let toml = toml.replace("  Acme Remote  ", "   ");
        let config = ConfigFile::parse_fixture(&toml).unwrap().resolve().unwrap();
        assert_eq!(config.branding.text, DEFAULT_BRANDING);
    }

    /// Nothing is recorded until `enabled = true`; an enabled table names its database
    /// and may leave the rest to the defaults.
    #[test]
    fn meter_is_recorded_in_the_state_directory_unless_a_database_is_named() {
        let state = Path::new("/var/lib/zdesk");
        let meter = |table: &str| {
            let toml = format!("{table}\n{}", minimal());
            ConfigFile::parse_fixture(&toml)
                .unwrap()
                .resolve_with(None, state, Path::new(""))
                .unwrap()
                .meter
        };
        assert_eq!(meter(""), None, "no [meter] records nothing");
        assert_eq!(
            meter("[meter]\nenabled = false\ndatabase = \"kept.sqlite3\""),
            None,
            "the settings are kept, the switch is off"
        );
        assert_eq!(
            meter("[meter]\nenabled = true"),
            Some(MeterConfig {
                database: PathBuf::from("/var/lib/zdesk/meter.sqlite3"),
                max_records: 10_080,
            })
        );
        assert_eq!(
            meter("[meter]\nenabled = true\ndatabase = \"/srv/meter/zdesk.sqlite3\"")
                .unwrap()
                .database,
            Path::new("/srv/meter/zdesk.sqlite3")
        );
        assert_eq!(
            meter("[meter]\nenabled = true\ndatabase = \"meter/uat.sqlite3\"")
                .unwrap()
                .database,
            Path::new("/var/lib/zdesk/meter/uat.sqlite3"),
            "a relative database is taken from the state directory"
        );

        assert_eq!(
            meter("[meter]\nenabled = true\nmax_records = 12")
                .unwrap()
                .max_records,
            12
        );
        assert!(
            ConfigFile::parse_fixture(&format!(
                "[meter]\nenabled = true\ninterval_secs = 60\n{}",
                minimal()
            ))
            .is_err(),
            "the meter's second is not the file's to set"
        );
    }

    /// With no table, the decoder is the release archive found by its release name in
    /// the data directory, not the state directory, and none where there is no such
    /// file. A table names another, there or not: the gateway reads the archive when
    /// it starts, and refuses one it was told of and cannot read.
    #[test]
    fn the_hevc_decoder_is_looked_for_in_the_data_directory() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let archive = |table: &str| {
            let toml = format!("{table}\n{}", minimal());
            ConfigFile::parse_fixture(&toml)
                .unwrap()
                .resolve_with(None, Path::new("/var/lib/zdesk"), data)
                .unwrap()
                .hevc_wasm
        };
        assert_eq!(archive(""), None, "no archive serves no decoder");
        assert_eq!(
            archive("[hevc_wasm]\narchive = \"decoders/hevc.tar.gz\""),
            Some(data.join("decoders/hevc.tar.gz"))
        );
        // A whole path where this runs: on Windows one without a drive is not.
        let elsewhere = if cfg!(windows) {
            r"C:\opt\hevc.tar.gz"
        } else {
            "/opt/hevc.tar.gz"
        };
        let named = format!("[hevc_wasm]\narchive = '{elsewhere}'");
        assert_eq!(archive(&named), Some(PathBuf::from(elsewhere)));
        let released = data.join(crate::hevc_wasm::archive_name());
        std::fs::write(&released, b"").unwrap();
        assert_eq!(
            archive(""),
            Some(released),
            "the archive is found where the release puts it"
        );
        assert_eq!(
            archive(&named),
            Some(PathBuf::from(elsewhere)),
            "a named archive is the one read"
        );
        for (bad, says) in [
            ("", "archive"),
            ("archive = \"\"", "[hevc_wasm].archive"),
            ("enabled = true\narchive = \"h.tar.gz\"", "enabled"),
            ("archive = \"h.tar.gz\"\ndir = \"/opt/hevc\"", "dir"),
        ] {
            let err = ConfigFile::parse_fixture(&format!("[hevc_wasm]\n{bad}\n{}", minimal()))
                .expect_err(bad);
            assert!(format!("{err:#}").contains(says), "{bad}: {err:#}");
        }
    }

    /// A page whose own decoder refuses a Mac's HEVC takes the Mac's passed
    /// picture where it runs the software decoder and the gateway serves it, and
    /// the gateway is not told which of the two decodes it.
    #[test]
    fn a_page_takes_a_macs_picture_in_its_own_decoder_where_the_gateway_serves_it() {
        let target = |keys: &str| parse_target(keys).unwrap().targets.remove(0);
        let auto = target("");
        let mac = ConfigFile::parse_fixture(&vnc_toml(
            "subtype = \"ard-high-performance\"\nusername = \"andrew\"\npassword_ref = \"h\"\n",
        ))
        .unwrap()
        .targets
        .remove(0);

        assert!(!auto.software(true), "an RDP host has no HEVC to pass");
        assert!(mac.software(true));
        assert!(!mac.software(false), "not on a gateway without the decoder");

        let stated = |native_hevc, page_hevc, serves_hevc| {
            Decoders::stated(
                native_hevc,
                page_hevc,
                serves_hevc,
                false,
                false,
                false,
                false,
                false,
            )
        };
        let passed = Choices {
            passthrough: Some(Passthrough::AppleMedia),
            ..Choices::default()
        };
        assert_eq!(
            mac.beyond(passed, stated(true, false, false)),
            None,
            "the browser's own decoder"
        );
        assert_eq!(
            mac.beyond(passed, stated(false, true, true)),
            None,
            "the page's decoder"
        );
        assert_eq!(
            mac.beyond(passed, stated(false, true, false)),
            Some(Passthrough::AppleMedia),
            "not served"
        );
        assert_eq!(
            mac.beyond(passed, stated(false, false, true)),
            Some(Passthrough::AppleMedia),
            "cannot run it"
        );
    }

    /// wlshare's picture at 4:4:4 is asked for as HEVC of a browser whose decoder
    /// of it keeps the colour: its own where it says so, or the page's where its
    /// own takes none. A browser whose own takes it and halves it is asked for
    /// none, though the page could decode it, since its own is what would.
    #[test]
    fn wlshare_hevc_is_asked_of_a_browser_that_keeps_its_colour() {
        let stated = |native, page, serves, keeps| {
            Decoders::stated(native, page, serves, keeps, false, false, false, false)
        };
        let hevc = |native, page, serves, keeps| stated(native, page, serves, keeps).wlshare_hevc;
        for page in [false, true] {
            assert!(hevc(true, page, true, true), "its own, whole: {page}");
            assert!(!hevc(true, page, true, false), "its own, halved: {page}");
        }
        assert!(hevc(false, true, true, false), "the page's decoder");
        assert!(!hevc(false, true, false, false), "not served");
        assert!(!hevc(false, false, true, false), "neither");
        assert!(
            stated(true, false, true, false).apple_media,
            "a Mac's HEVC is still passed to one that halves it"
        );
    }

    /// The gateway has no decoder of a High Performance Mac's picture, so no key
    /// says where one is.
    #[test]
    fn no_decoder_is_configured() {
        assert!(
            ConfigFile::parse_fixture(&format!(
                "[hp_decoders]\nffmpeg_dir = \"/opt/ffmpeg\"\n{}",
                minimal()
            ))
            .is_err()
        );
    }

    /// The keys are checked as written, enabled or not: a disabled table is still a
    /// config the operator means to turn on. And a table that never says which it is
    /// is refused rather than guessed at.
    #[test]
    fn a_meter_table_that_records_nothing_is_refused() {
        for (bad, says) in [
            ("database = \"u.sqlite3\"", "enabled"),
            ("enabled = false\ndatabase = \"\"", "[meter].database"),
            ("enabled = true\ndatabase = \"\"", "[meter].database"),
            ("enabled = true\ndatabase = \".\"", "names a directory"),
            ("enabled = true\ndatabase = \"meter/\"", "names a directory"),
            (
                "enabled = true\ndatabase = \"u.sqlite3\"\ninterval_secs = 60",
                "interval_secs",
            ),
            (
                "enabled = true\ndatabase = \"u.sqlite3\"\nmax_records = 0",
                "[meter].max_records",
            ),
            (
                "enabled = true\ndatabase = \"u.sqlite3\"\nmax_count = 3",
                "max_count",
            ),
        ] {
            let toml = format!("[meter]\n{bad}\n{}", minimal());
            let err = ConfigFile::parse_fixture(&toml).expect_err(bad);
            assert!(format!("{err:#}").contains(says), "{bad}: {err:#}");
        }
    }

    /// The logo's content type is decided at resolution, so a file no browser
    /// would take as an icon is refused before a gateway ever serves it —
    /// including by `check-config`, which resolves on the way through.
    #[test]
    fn a_logo_that_is_not_an_image_is_refused() {
        for bad in [
            "logo = \"/etc/zdesk/logo.pdf\"",
            "logo = \"/etc/zdesk/logo\"",
        ] {
            let toml = format!("[branding]\n{bad}\n{}", minimal());
            let err = ConfigFile::parse_fixture(&toml)
                .and_then(ConfigFile::resolve)
                .expect_err("not a favicon format");
            assert!(format!("{err:#}").contains("[branding].logo"), "{err:#}");
        }
        // Case does not decide it: .PNG is the same file format.
        let toml = format!("[branding]\nlogo = \"C:/logo.PNG\"\n{}", minimal());
        let config = ConfigFile::parse_fixture(&toml).unwrap().resolve().unwrap();
        assert_eq!(config.branding.logo.unwrap().mime, "image/png");
    }

    /// A 1×1 PNG, so the inline tests carry a real image rather than an arbitrary
    /// blob that happens to be base64.
    const PNG_DATA_URL: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

    /// The image written into the config instead of beside it. Decoded once, here,
    /// so a `data:` URL that is not one fails `check-config` and not the tab.
    #[test]
    fn a_data_url_logo_is_decoded_at_resolution() {
        let logo = resolve_logo(PNG_DATA_URL).expect("a data: URL is the image itself");
        assert_eq!(logo.mime, "image/png");
        let LogoSource::Inline(bytes) = &logo.source else {
            panic!("a data: URL is not a path");
        };
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "the PNG signature");

        // Through a real config, and wrapped the way `base64` prints it: TOML keeps
        // a multi-line string's newlines, so the payload arrives with them in it.
        let wrapped = PNG_DATA_URL
            .replace("base64,", "base64,\n")
            .replace("AAAA", "AAAA\n  ");
        let toml = format!(
            "[branding]\nlogo = \"\"\"\n{wrapped}\n\"\"\"\n{}",
            minimal()
        );
        let config = ConfigFile::parse_fixture(&toml).unwrap().resolve().unwrap();
        let Some(Logo {
            source: LogoSource::Inline(from_file),
            mime,
        }) = config.branding.logo
        else {
            panic!("the wrapped data: URL is the same image");
        };
        assert_eq!(mime, "image/png");
        assert_eq!(&from_file, bytes, "the wrapping is not part of the image");

        // The media type is the value's, not an extension's, and it is canonical:
        // a case a browser would take either way arrives spelled one way.
        let ico = resolve_logo("DATA:IMAGE/VND.MICROSOFT.ICON;BASE64,AAAA").unwrap();
        assert_eq!(ico.mime, "image/x-icon");
        // Including the scheme, which is case-insensitive and is the one part that
        // decides which branch the value takes at all.
        let mixed = resolve_logo("dAtA:image/GIF;Base64,AAAA").unwrap();
        assert_eq!(mixed.mime, "image/gif");
        assert!(matches!(mixed.source, LogoSource::Inline(_)), "not a path");
    }

    /// Every way a `data:` logo can be wrong says which way it was wrong, because
    /// the operator is looking at one long line of base64 either way.
    #[test]
    fn a_data_url_that_is_not_an_image_is_refused() {
        for (value, expected) in [
            // Not base64 — a data: URL may carry percent-encoded text, and that is
            // not a thing this reads.
            ("data:image/png,%89PNG", "not base64"),
            // Base64 of something no tab can show.
            ("data:application/pdf;base64,JVBERi0=", "not an image"),
            ("data:;base64,AAAA", "not an image"),
            // Base64 that is not base64.
            ("data:image/png;base64,not valid!", "does not decode"),
            // Well-formed and empty, which is a tab with a broken icon rather than
            // the no-icon a missing key gets.
            ("data:image/png;base64,", "no image at all"),
            ("data:image/png;base64", "no comma"),
        ] {
            let error = format!("{:#}", resolve_logo(value).unwrap_err());
            assert!(error.contains(expected), "{value:?} said {error}");
            assert!(error.contains("[branding].logo"), "{error}");
        }
    }

    #[test]
    fn full_config_parses() {
        let config = ConfigFile::parse_fixture(&format!(
            r#"
            [server]
            listen = "0.0.0.0:8080"
            {}

            [[targets]]
            name = "win"
            protocol = "rdp"
            host = "10.0.0.2"
            port = 3390
            username = "Administrator"
            password_ref = "hunter2"
            domain = "CORP"
            size = "1920x1080"

            [[targets]]
            name = "other"
            protocol = "vnc"
            host = "10.0.0.3"
            "#,
            site_login_lines()
        ))
        .unwrap();
        let config = config.resolve().unwrap();
        assert_eq!(config.listen.to_string(), "0.0.0.0:8080");
        // Every profile is carried over, in file order, for the picker.
        assert_eq!(config.targets.len(), 2);
        let win = &config.targets[0];
        assert_eq!(win.name, "win");
        assert_eq!(win.domain.as_deref(), Some("CORP"));
        assert_eq!(win.size, Some((1920, 1080)));
        let other = &config.targets[1];
        assert_eq!(other.name, "other");
        assert_eq!(other.protocol, Protocol::Vnc);
    }

    #[test]
    fn a_missing_site_login_is_rejected() {
        // Parse succeeds (the file is well-formed); resolve refuses to run
        // without the web login and says how to make its password.
        let toml = r#"
            [[targets]]
            name = "one"
            protocol = "rdp"
            username = "u"
            password_ref = "p"
            host = "192.0.2.10"
        "#;
        let refused = |text: &str| {
            let err = ConfigFile::parse_fixture(text)
                .unwrap()
                .resolve()
                .unwrap_err();
            let msg = format!("{err:#}");
            assert!(
                msg.contains("site_username") && msg.contains("password hash"),
                "{msg}"
            );
        };
        refused(toml);
        let value = a_login_hash();
        refused(&format!("[server]\nsite_passwd_hash = \"{value}\"\n{toml}"));
        refused(&format!("[server]\nsite_username = \"admin\"\n{toml}"));
        // Whitespace-only is as good as absent.
        refused(&format!(
            "[server]\nsite_username = \"  \"\nsite_passwd_hash = \"{value}\"\n{toml}"
        ));
        refused(&format!(
            "[server]\nsite_username = \"admin\"\nsite_passwd_hash = \"  \"\n{toml}"
        ));
    }

    /// A password written as it is, rather than hashed, is refused when the file is
    /// read, as a target's would be.
    #[test]
    fn a_plaintext_site_passwd_hash_is_rejected() {
        let toml = r#"
            [server]
            site_username = "admin"
            site_passwd_hash = "hunter2"

            [[targets]]
            name = "one"
            protocol = "rdp"
            username = "u"
            password_ref = "p"
            host = "192.0.2.10"
        "#;
        let err = ConfigFile::parse_fixture(toml).unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("[server].site_passwd_hash") && msg.contains("zdesk password hash"),
            "{msg}"
        );
    }

    /// The web login's hash is opened under the file's `[master]`, and a file that
    /// encrypts nothing else still needs its master password for it.
    #[test]
    fn the_site_passwd_hash_is_checked_under_the_master() {
        let master = crate::vault::MasterPassword::new("correct horse".to_owned()).unwrap();
        let (section, key) = crate::vault::Key::create(&master).unwrap();
        let text = format!(
            "[server]\nsite_username = \"admin\"\nsite_passwd_hash = \"{}\"\n\n\
             [master]\nsalt = \"{}\"\ncheck = \"{}\"\n\n\
             [[targets]]\nname = \"one\"\nprotocol = \"vnc\"\nhost = \"192.0.2.10\"\n",
            key.hash("hunter22").unwrap(),
            section.salt,
            section.check,
        );
        let mut file = ConfigFile::parse(&text).unwrap();
        assert!(file.needs_master());
        assert!(file.clone().unlock(None).is_err());
        // Only checked, never unlocked: the login lets nobody in.
        let checked = file.clone().resolve().unwrap();
        assert!(!checked.auth.login().unwrap().verify("admin", "hunter22"));
        file.unlock(Some(&key)).unwrap();
        let dump = format!("{file:?}");
        assert!(
            dump.contains("OpenedHash(..)") && !dump.contains("$2b$"),
            "{dump}"
        );
        let config = file.resolve().unwrap();
        let login = config.auth.login().unwrap();
        assert!(login.verify("admin", "hunter22"));
        assert!(!login.verify("admin", "wrong"));

        // A target's password pasted as the hash opens, but is no bcrypt hash.
        let value = text
            .lines()
            .find_map(|line| line.strip_prefix("site_passwd_hash = \""))
            .unwrap()
            .trim_end_matches('"')
            .to_owned();
        let pasted = text.replace(&value, &key.encrypt("hunter22").unwrap());
        let mut file = ConfigFile::parse(&pasted).unwrap();
        file.unlock(Some(&key)).unwrap();
        let err = file.resolve().unwrap_err();
        assert!(format!("{err:#}").contains("not bcrypt"), "{err:#}");

        // Without [master] there is nothing to open it with.
        let text = text.replace(
            &format!(
                "[master]\nsalt = \"{}\"\ncheck = \"{}\"\n",
                section.salt, section.check
            ),
            "",
        );
        let err = ConfigFile::parse(&text).unwrap_err();
        assert!(
            format!("{err:#}").contains("site_passwd_hash has no [master]"),
            "{err:#}"
        );
    }

    /// `[server].auth_secret_hash` leaves the login to the proxy: it opens under the
    /// master to the secret's digest, admits that secret and nothing until opened,
    /// stands alone without the password login, and alone takes a sign-out
    /// address, which is a path on the origin or an https:// one.
    #[test]
    fn the_auth_secret_hash_leaves_the_login_to_the_proxy() {
        let master = crate::vault::MasterPassword::new("correct horse".to_owned()).unwrap();
        let (section, key) = crate::vault::Key::create(&master).unwrap();
        let (secret, value) = key.auth_secret().unwrap();
        let config = |server: &str| {
            format!(
                "[server]\n{server}\n\n\
                 [master]\nsalt = \"{}\"\ncheck = \"{}\"\n\n\
                 [[targets]]\nname = \"one\"\nprotocol = \"vnc\"\nhost = \"192.0.2.10\"\n",
                section.salt, section.check,
            )
        };
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            crate::auth::SECRET_HEADER,
            axum::http::HeaderValue::from_str(&secret).unwrap(),
        );

        let text = config(&format!(
            "auth_secret_hash = \"{value}\"\nsign_out_url = \"/oauth2/sign_out\""
        ));
        let mut file = ConfigFile::parse(&text).unwrap();
        assert!(file.needs_master());
        let checked = file.clone().resolve().unwrap();
        let unopened = checked.auth.header_secret().unwrap();
        assert!(!unopened.admits(&headers), "only checked, never unlocked");
        file.unlock(Some(&key)).unwrap();
        assert!(format!("{file:?}").contains("OpenedDigest(..)"));
        let resolved = file.resolve().unwrap();
        assert!(resolved.auth.login().is_none());
        let opened = resolved.auth.header_secret().unwrap();
        assert!(opened.admits(&headers));
        assert_eq!(opened.sign_out(), Some("/oauth2/sign_out"));

        let refused = |server: String, says: &str| {
            let err = ConfigFile::parse(&config(&server))
                .and_then(ConfigFile::resolve)
                .unwrap_err();
            assert!(format!("{err:#}").contains(says), "{err:#}");
        };
        refused(
            format!("auth_secret_hash = \"{value}\"\nsite_username = \"admin\""),
            "must not be set",
        );
        refused(
            format!(
                "auth_secret_hash = \"{value}\"\nsite_passwd_hash = \"{}\"",
                key.hash("hunter22").unwrap()
            ),
            "must not be set",
        );
        refused(
            format!("auth_secret_hash = \"{secret}\""),
            "zdesk password auth-secret",
        );
        // Literal TOML strings, so a backslash reaches the check as it is.
        for url in [
            "http://example.com/out",
            "//example.com/out",
            "/\\example.com/out",
            "/\\/example.com/out",
            "out",
            "/a b",
            "https://",
            "https://example.com:abc/out",
            "javascript:alert(1)",
            "https:auth.example/out",
            "https:/auth.example/out",
            "//gateway.invalid/out",
            "/\\gateway.invalid/out",
        ] {
            refused(
                format!("auth_secret_hash = \"{value}\"\nsign_out_url = '{url}'"),
                "sign_out_url",
            );
        }
        refused(
            format!(
                "site_username = \"admin\"\nsite_passwd_hash = \"{}\"\n\
                 sign_out_url = \"/oauth2/sign_out\"",
                key.hash("hunter22").unwrap()
            ),
            "auth_secret_hash is not set",
        );
        let https = config(&format!(
            "auth_secret_hash = \"{value}\"\nsign_out_url = \"https://auth.example.com/out\""
        ));
        ConfigFile::parse(&https).unwrap().resolve().unwrap();
    }

    #[test]
    fn no_targets_is_rejected() {
        assert!(ConfigFile::parse_fixture("[server]\nport = 1").is_err());
    }

    #[test]
    fn duplicate_target_names_are_rejected() {
        let err = ConfigFile::parse_fixture(
            r#"
            [[targets]]
            name = "a"
            protocol = "rdp"
            username = "u"
            password_ref = "p"
            host = "h1"
            [[targets]]
            name = "a"
            protocol = "rdp"
            username = "u"
            password_ref = "p"
            host = "h2"
            "#,
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("duplicate"), "{err:#}");
    }

    /// A name is ASCII or Chinese, Japanese or Korean: nothing that joins or
    /// modifies another character, or cannot be seen.
    #[test]
    fn a_target_name_is_ascii_or_chinese_japanese_or_korean() {
        for name in [
            "office",
            "windows-ent-sandbox_2 (lab)",
            "Andrew's Mac #2",
            "办公室电脑",
            "辦公室（一樓）、測試",
            "ゲートウェイ",
            "東京・開発",
            "게이트웨이 1",
        ] {
            assert_eq!(check_target_name(name), Ok(()), "{name}");
        }
        for (name, refused) in [
            ("smile ☺️", '☺'),
            ("coder 👩‍💻", '👩'),
            ("flag 🇺🇸", '🇺'),
            ("one 1\u{fe0f}\u{20e3}", '\u{fe0f}'),
            ("joined a\u{200d}b", '\u{200d}'),
            ("accent e\u{301}", '\u{301}'),
            ("tab\there", '\t'),
            // What "a letter" would have let in.
            ("Büro", 'ü'),
            ("لا", 'ل'),
            ("office\u{3164}", '\u{3164}'),
            ("greek α\u{345}", 'α'),
            ("a\u{345}", '\u{345}'),
            ("tone 一\u{302a}", '\u{302a}'),
            ("か\u{3099}", '\u{3099}'),
        ] {
            assert_eq!(
                check_target_name(name),
                Err(TargetNameError::Character(refused)),
                "{name}"
            );
        }
        // As long as the lists have room for, counted in characters.
        assert_eq!(check_target_name(&"名".repeat(TARGET_NAME_MAX)), Ok(()));
        assert_eq!(
            check_target_name(&"n".repeat(TARGET_NAME_MAX + 1)),
            Err(TargetNameError::TooLong)
        );

        let err = ConfigFile::parse_fixture(
            "[[targets]]\nname = \"mac 💻\"\nprotocol = \"vnc\"\nhost = \"h\"\n",
        )
        .unwrap_err();
        assert!(
            format!("{err:#}").contains("target \"mac 💻\": the name cannot hold '💻'"),
            "{err:#}"
        );
    }

    #[test]
    fn typos_are_rejected() {
        // deny_unknown_fields: a misspelled key is an error, not silence.
        let err = ConfigFile::parse_fixture(
            r#"
            [[targets]]
            name = "a"
            protocol = "rdp"
            username = "u"
            password_ref = "p"
            host = "h"
            passwd = "oops"
            "#,
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("passwd"), "{err:#}");

        // Same for the [server] block and the top level.
        let err = ConfigFile::parse_fixture("[server]\nprot = 1").unwrap_err();
        assert!(format!("{err:#}").contains("prot"), "{err:#}");
        let err = ConfigFile::parse_fixture("[srv]\nport = 1").unwrap_err();
        assert!(format!("{err:#}").contains("srv"), "{err:#}");
    }

    #[test]
    fn missing_protocol_is_rejected() {
        // No default protocol: every target must say what it speaks.
        let err = ConfigFile::parse_fixture(
            r#"
            [[targets]]
            name = "a"
            host = "h"
            "#,
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("protocol"), "{err:#}");
    }

    #[test]
    fn unknown_protocol_is_rejected() {
        let err = ConfigFile::parse_fixture(
            r#"
            [[targets]]
            name = "a"
            host = "h"
            protocol = "telnet"
            "#,
        )
        .unwrap_err();
        // The error should say what is supported.
        let msg = format!("{err:#}");
        assert!(msg.contains("rdp") && msg.contains("vnc"), "{msg}");
    }

    /// A bare target is tiles: the tiles follow the browser's painting.
    #[test]
    fn a_bare_target_is_tiles() {
        let cfg = parse_target("").expect("a bare target");
        assert_eq!(
            cfg.targets[0].render_plan(Choices::default(), Decoders::ALL),
            RenderPlan {
                apple_media: false,
                apple_h264: false,
                hevc_instead: false,
                apple_standard: None,
                apple_combined: false,
                rdp_graphics: false,
                rdp_h264: false,
                rdp_video: false,
                rdp_small_cache: false,
                wlshare: false,
                wlshare_tiles: None,
                wlshare_codec: WlshareCodec::H264,
                wlshare_hevc: false,
            }
        );
    }

    /// There is one way to code each picture, so no key tunes one: a quality or
    /// a walk is refused as any key the file does not know is, on every target.
    #[test]
    fn no_key_tunes_the_picture() {
        for key in ["video_quality = 60", "render_adaptive = false"] {
            let err = parse_target(key).unwrap_err();
            assert!(
                format!("{err:#}").contains("unknown field"),
                "{key}: {err:#}"
            );
            #[cfg(feature = "wlshare")]
            assert!(
                ConfigFile::parse_fixture(&vnc_toml(&format!("subtype = \"wlshare\"\n{key}")))
                    .is_err(),
                "{key}"
            );
        }
    }

    /// The TUI reads a config file with no browser in front of it, and a session
    /// card reads the resolved plan: both say the picture.
    #[cfg(feature = "wlshare")]
    #[test]
    fn a_card_describes_the_picture() {
        assert_eq!(
            parse_target("").unwrap().targets[0].render_summary(),
            "tiles"
        );
        let plain = &ConfigFile::parse_fixture(&vnc_toml("")).unwrap().targets[0];
        assert_eq!(plain.render_summary(), "tiles");
        assert_eq!(
            plain
                .render_plan(Choices::default(), Decoders::ALL)
                .describe(),
            "tiles"
        );
        let wlshare = ConfigFile::parse_fixture(&vnc_toml("subtype = \"wlshare\""))
            .unwrap()
            .targets
            .remove(0);
        assert_eq!(
            wlshare.render_summary(),
            "H.264 video, or video at 4:4:4, or tiles with motion, or lossless tiles"
        );
        assert_eq!(
            wlshare
                .render_plan(Choices::default(), Decoders::ALL)
                .describe(),
            "H.264 video"
        );
    }

    // Nothing in a target says what the remote runs. The engines discover it
    // (src/vnc.rs asks the RFB greeting), so a config that tried to declare it
    // is a typo, not a supported knob.
    #[test]
    fn a_target_cannot_declare_the_remote_os() {
        let err = ConfigFile::parse_fixture(
            r#"
            [[targets]]
            name = "a"
            protocol = "vnc"
            os = "windows"
            host = "h"
            "#,
        )
        .unwrap_err();
        assert!(format!("{err:#}").contains("os"), "{err:#}");
    }

    #[test]
    fn vnc_target_gets_the_vnc_default_port() {
        let config = ConfigFile::parse_fixture(&format!(
            r#"
            [server]
            {}

            [[targets]]
            name = "mac"
            protocol = "vnc"
            host = "10.0.0.4"
            vnc_password_ref = "hunter2"
            "#,
            site_login_lines()
        ))
        .unwrap()
        .resolve()
        .unwrap();
        assert_eq!(config.targets[0].protocol, Protocol::Vnc);
        assert_eq!(config.targets[0].port, 5900);

        // An explicit port wins over the protocol default.
        let config = ConfigFile::parse_fixture(&format!(
            r#"
            [server]
            {}

            [[targets]]
            name = "mac"
            protocol = "vnc"
            host = "10.0.0.4"
            port = 5901
            "#,
            site_login_lines()
        ))
        .unwrap()
        .resolve()
        .unwrap();
        assert_eq!(config.targets[0].port, 5901);
    }

    /// An `rdp` target body, with whatever keys the case is about.
    fn rdp_toml(extra: &str) -> String {
        format!(
            r#"
            [server]
            {}

            [[targets]]
            name = "win"
            protocol = "rdp"
            username = "u"
            password_ref = "p"
            host = "192.0.2.10"
            {extra}
            "#,
            site_login_lines()
        )
    }

    /// The Apple subtypes.
    const APPLE_SUBTYPES: &[&str] = &["ard", "ard-high-performance"];

    /// A `vnc` target body, with whatever keys the case is about.
    fn vnc_toml(extra: &str) -> String {
        format!(
            r#"
            [server]
            {}

            [[targets]]
            name = "mac"
            protocol = "vnc"
            host = "10.0.0.4"
            {extra}
            "#,
            site_login_lines()
        )
    }

    /// A plain `vnc` target carries an account for RSA-AES, the machine's
    /// secret for VncAuth, or both; what it cannot carry is half an account,
    /// because no security type takes a name without a password.
    #[test]
    fn a_plain_vnc_target_takes_an_account_or_the_servers_own_password() {
        let err = ConfigFile::parse_fixture(&vnc_toml(r#"username = "andrew""#)).unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("username without password_ref") && msg.contains("RSA-AES"),
            "{msg}"
        );

        let account = ConfigFile::parse_fixture(&vnc_toml(
            "username = \"andrew\"\npassword_ref = \"hunter2\"",
        ))
        .unwrap();
        assert_eq!(account.targets[0].username, "andrew");
        assert_eq!(account.targets[0].password_ref.as_deref(), Some("hunter2"));
        assert!(account.targets[0].subtype.is_none());
        // A password alone is an RSA-AES server that asks for no name.
        assert!(ConfigFile::parse_fixture(&vnc_toml(r#"password_ref = "hunter2""#)).is_ok());
        // Both credentials at once leave the choice to the server's offer.
        let both = ConfigFile::parse_fixture(&vnc_toml(
            "username = \"andrew\"\npassword_ref = \"hunter2\"\nvnc_password_ref = \"secret\"",
        ))
        .unwrap();
        assert_eq!(both.targets[0].vnc_password_ref.as_deref(), Some("secret"));

        // A plain target takes the server's own password, and nothing at all is
        // still a target: a VNC server may need no credential whatsoever.
        let plain =
            ConfigFile::parse_fixture(&vnc_toml(r#"vnc_password_ref = "hunter2""#)).unwrap();
        assert_eq!(
            plain.targets[0].vnc_password_ref.as_deref(),
            Some("hunter2")
        );
        assert!(plain.targets[0].subtype.is_none());
        assert!(ConfigFile::parse_fixture(&vnc_toml("")).is_ok());
    }

    /// A password is named, never written: the old inline keys are unknown, a name
    /// `[passwords]` lacks is refused with the command that adds it, a value that
    /// was typed in rather than encrypted is refused by its shape, and `[passwords]`
    /// without `[master]` has nothing to open it.
    #[test]
    fn a_target_names_its_password_in_the_vault() {
        for inline in [r#"password = "hunter2""#, r#"vnc_password = "hunter2""#] {
            let err = ConfigFile::parse(&vnc_toml(inline)).unwrap_err();
            assert!(
                format!("{err:#}").contains("unknown field"),
                "{inline}: {err:#}"
            );
        }
        let err = ConfigFile::parse(&vnc_toml(r#"vnc_password_ref = "pi""#)).unwrap_err();
        assert!(
            format!("{err:#}").contains("zdesk password encrypt"),
            "{err:#}"
        );

        let vaulted = vaulted(&vnc_toml(r#"vnc_password_ref = "pi""#));
        let typed = vaulted.replace(&format!("pi = \"{}", crate::vault::PREFIX), "pi = \"");
        let err = ConfigFile::parse(&typed).unwrap_err();
        assert!(
            format!("{err:#}").contains("not an encrypted value"),
            "{err:#}"
        );

        let (no_master, _) = vaulted.split_once("[master]").unwrap();
        let orphaned = format!(
            "{no_master}[passwords]\npi = \"{}{}\"\n",
            crate::vault::PREFIX,
            "A".repeat(40)
        );
        let err = ConfigFile::parse(&orphaned).unwrap_err();
        assert!(format!("{err:#}").contains("no [master]"), "{err:#}");
    }

    /// An empty `[passwords]` value is a placeholder for a password not set yet: it
    /// takes no `[master]`, no master password file and no key, and is the empty
    /// password until an encrypted value replaces it.
    #[test]
    fn a_placeholder_password_needs_no_master() {
        // Without the web login, whose own password always needs the master.
        let target = vnc_toml(r#"vnc_password_ref = "pi""#).replace(&site_login_lines(), "");
        let placeholder = format!("{target}\n[passwords]\npi = \"\"\n");
        let mut file = ConfigFile::parse(&placeholder).unwrap();
        assert!(!file.needs_master());
        file.unlock(None).unwrap();
        assert!(file.targets[0].vnc_password.is_empty());
    }

    /// A served config names the file its master password is in, since its web
    /// login's password is encrypted whether or not a target's is, and
    /// `check-config` refuses one that does not, as `serve` would.
    #[test]
    fn a_served_config_names_its_master_password_file() {
        for text in [
            vaulted(&vnc_toml(r#"vnc_password_ref = "pi""#)),
            vaulted(&vnc_toml("")),
        ] {
            let err = check(&text).unwrap_err();
            assert!(
                format!("{err:#}").contains("[server].master_password_file"),
                "{err:#}"
            );
            check(&text.replacen("[server]", "[server]\nmaster_password_file = \"mp\"", 1))
                .unwrap();
        }
    }

    /// `ard` is a declaration about the far end, so it comes with the credentials
    /// that declaration implies and refuses the ones it does not use.
    #[test]
    fn the_ard_subtype_wants_an_account_and_nothing_else() {
        let ard = |extra: &str| {
            ConfigFile::parse_fixture(&vnc_toml(&format!("subtype = \"ard\"\n{extra}")))
        };

        let target = &ard("username = \"andrew\"\npassword_ref = \"hunter2\"")
            .unwrap()
            .targets[0];
        assert_eq!(target.subtype, Some(Subtype::Ard));
        assert_eq!(target.username, "andrew");

        // Half a credential is no credential.
        let err = ard(r#"username = "andrew""#).unwrap_err();
        assert!(
            format!("{err:#}").contains("no username and password"),
            "{err:#}"
        );

        // The machine's own password has no part in it.
        let err = ard("username = \"andrew\"\npassword_ref = \"h\"\nvnc_password_ref = \"other\"")
            .unwrap_err();
        assert!(format!("{err:#}").contains("sets vnc_password"), "{err:#}");

        // Standard mode exposes physical displays, which this gateway never resizes,
        // and never touches the Mac's sound: the picker offers its picture alone,
        // the tiles of the Mac's Full quality or its Adaptive picture passed.
        let standard = &ard("username = \"andrew\"\npassword_ref = \"h\"")
            .unwrap()
            .targets[0];
        assert_eq!(
            standard.offers(),
            Offers {
                resize: false,
                audio: false,
                passthrough: &[Passthrough::AppleAdaptive],
                placement: false,
                pipeline: false,
                standard_view: true,
                camera: false,
                microphone: false,
            }
        );

        // And it is a VNC subtype only.
        let err = ConfigFile::parse_fixture(&format!(
            r#"
            [server]
            {}

            [[targets]]
            name = "pc"
            protocol = "rdp"
            host = "10.0.0.5"
            subtype = "ard"
            username = "Administrator"
            password_ref = "hunter2"
            "#,
            site_login_lines()
        ))
        .unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("only \"vnc\" targets have"), "{msg}");
    }

    /// The unofficial `virtual_display` opens Standard mode on a virtual display:
    /// it is `ard`'s key alone, and the one thing that lets `ard` offer resize.
    /// A build without the media stream's decoders takes it, which is its point.
    #[test]
    fn ard_opens_a_virtual_display_only_when_asked() {
        let ard = |extra: &str| {
            ConfigFile::parse_fixture(&vnc_toml(&format!(
                "subtype = \"ard\"\nusername = \"andrew\"\npassword_ref = \"h\"\n{extra}"
            )))
        };

        let plain = &ard("").unwrap().targets[0];
        assert!(!plain.virtual_display);
        assert!(!plain.has_virtual_display());
        assert!(!plain.media_stream(), "no stream, and no sound, on either");

        let target = &ard("virtual_display = true\nsize = \"1600x1000\"")
            .unwrap()
            .targets[0];
        assert_eq!(target.subtype, Some(Subtype::Ard), "still Standard mode");
        assert!(target.has_virtual_display());
        assert_eq!(
            target.offers(),
            Offers {
                resize: true,
                audio: false,
                passthrough: &[Passthrough::AppleAdaptive],
                placement: false,
                pipeline: false,
                standard_view: false,
                camera: false,
                microphone: false,
            },
            "a display to resize, and no sound on Standard's virtual display either"
        );
        assert!(!target.media_stream());
        assert!(!target.offers().audio);
        assert_eq!(target.size, Some((1600, 1000)));
        // At a kept size, the display opens at it and stays there, as High
        // Performance does.
        assert!(ard("virtual_display = true").unwrap().targets[0].has_virtual_display());

        // The key says nothing on High Performance, and nothing else has a virtual
        // display to open.
        let refused = [
            (
                "subtype = \"ard-high-performance\"\nusername = \"andrew\"\npassword_ref = \"h\"\n",
                "always opens a virtual display",
            ),
            ("", "only subtype \"ard\" takes"),
        ];
        for (subtype, reason) in refused {
            let err =
                ConfigFile::parse_fixture(&vnc_toml(&format!("{subtype}virtual_display = true")))
                    .unwrap_err();
            assert!(format!("{err:#}").contains(reason), "{err:#}");
        }
        let err = ConfigFile::parse_fixture(&format!(
            "[server]\n{}\n\n[[targets]]\nname = \"pc\"\nprotocol = \"rdp\"\nhost = \"10.0.0.5\"\n\
             username = \"Administrator\"\npassword_ref = \"h\"\nvirtual_display = true\n",
            site_login_lines()
        ))
        .unwrap_err();
        assert!(
            format!("{err:#}").contains("only subtype \"ard\" takes"),
            "{err:#}"
        );
    }

    /// A relay is High Performance's alone, and is written host:port.
    #[test]
    fn a_relay_is_a_high_performance_targets_host_and_port() {
        let hp =
            "subtype = \"ard-high-performance\"\nusername = \"andrew\"\npassword_ref = \"h\"\n";
        for relay in ["macwork.lan:15900", "10.0.0.1:15900", "[fdb8::1]:15900"] {
            let target = &ConfigFile::parse_fixture(&vnc_toml(&format!("{hp}relay = \"{relay}\"")))
                .unwrap()
                .targets[0];
            assert_eq!(target.relay.as_deref(), Some(relay));
        }
        for relay in [
            "macwork.lan",
            "fdb8::1:15900",
            "macwork.lan:0",
            ":15900",
            "macwork.lan:x",
            "[localhost]:15900",
            "[fdb8::zz]:15900",
            "[10.0.0.1]:15900",
            "mac]work:15900",
        ] {
            let err = ConfigFile::parse_fixture(&vnc_toml(&format!("{hp}relay = \"{relay}\"")))
                .unwrap_err();
            assert!(
                format!("{err:#}").contains("is not host:port"),
                "{relay}: {err:#}"
            );
        }
        let ard = "subtype = \"ard\"\nusername = \"andrew\"\npassword_ref = \"h\"\n";
        let err = ConfigFile::parse_fixture(&vnc_toml(&format!("{ard}relay = \"10.0.0.1:15900\"")))
            .unwrap_err();
        assert!(
            format!("{err:#}").contains("only an ard-high-performance target takes"),
            "{err:#}"
        );
    }

    /// The high-performance subtype carries the same account credentials as plain
    /// `ard`, and requests a virtual display at the configured size.
    #[test]
    fn the_high_performance_subtype_offers_resize() {
        let hp = |extra: &str| {
            ConfigFile::parse_fixture(&vnc_toml(&format!(
                "subtype = \"ard-high-performance\"\nusername = \"andrew\"\npassword_ref = \"h\"\n{extra}"
            )))
        };

        let target = &hp("size = \"1600x1000\"").unwrap().targets[0];
        assert_eq!(target.subtype, Some(Subtype::ArdHighPerformance));
        assert_eq!(target.size, Some((1600, 1000)));
        assert!(target.offers().resize);
        // The name is what a config file writes, hyphens and all — the enum is
        // kebab-case, not lowercase, and this is what pins that.
        assert_eq!(target.subtype.unwrap().name(), "ard-high-performance");

        // The credential rules are the ones `ard` has, shared rather than restated.
        let err = ConfigFile::parse_fixture(&vnc_toml(
            "subtype = \"ard-high-performance\"\nvnc_password_ref = \"other\"",
        ))
        .unwrap_err();
        assert!(
            format!("{err:#}").contains("no username and password"),
            "{err:#}"
        );
    }

    /// A Standard Mac's picture is the tiles of its Full quality, inflated here,
    /// unless its Adaptive picture is chosen, which is passed to any browser and
    /// started over rather than resumed. A session that names no passthrough is
    /// the tiles, on one screen at a time and on Combined Display alike.
    #[test]
    fn a_standard_session_is_the_tiles_unless_the_macs_adaptive_picture_is_chosen() {
        let standard = ConfigFile::parse_fixture(&vnc_toml(
            "subtype = \"ard\"\nusername = \"andrew\"\npassword_ref = \"h\"\n",
        ))
        .unwrap()
        .targets
        .remove(0);
        let adaptive = Choices {
            passthrough: Some(Passthrough::AppleAdaptive),
            ..Choices::default()
        };
        let none = Decoders {
            apple_media: false,
            wlshare_hevc: false,
            rdp_graphics: false,
            rdp_h264: false,
            rdp_video: false,
            tight_memory: false,
        };

        assert!(standard.standard_mode());
        assert_eq!(standard.accepts(Choices::default()), Ok(()));
        assert_eq!(standard.passthrough(Choices::default()), None);
        let plan = standard.render_plan(Choices::default(), none);
        assert_eq!(plan.apple_standard, Some(StandardQuality::Full));
        assert!(!plan.apple_combined);
        assert_eq!(plan.passthrough(), None);
        assert!(
            plan.resumes(),
            "the tiles start over for a browser that comes back"
        );
        assert_eq!(plan.describe(), "the Mac's Full quality, tiles");

        assert_eq!(standard.accepts(adaptive), Ok(()));
        assert_eq!(
            standard.beyond(adaptive, none),
            None,
            "every browser takes it"
        );
        let plan = standard.render_plan(adaptive, none);
        assert_eq!(plan.apple_standard, Some(StandardQuality::Adaptive));
        assert_eq!(plan.passthrough(), Some(Passthrough::AppleAdaptive));
        assert!(!plan.resumes(), "drawn against what the page holds");
        assert_eq!(
            plan.describe(),
            "the Mac's Adaptive picture, passed through"
        );
        assert_eq!(Passthrough::AppleAdaptive.name(), "apple-adaptive");

        assert_eq!(
            standard.render_summary(),
            "the Mac's Adaptive picture, passed through, or the Mac's Full quality, tiles"
        );

        // Combined Display takes either picture, as Apple's viewer does: one that
        // names no passthrough is the tiles of the Mac's Full quality.
        let combined = Choices {
            standard_view: StandardView::Combined,
            ..Choices::default()
        };
        assert_eq!(standard.accepts(combined), Ok(()));
        let plan = standard.render_plan(combined, none);
        assert!(plan.apple_combined);
        assert_eq!(
            (plan.apple_standard, plan.passthrough()),
            (Some(StandardQuality::Full), None)
        );
        assert!(
            plan.resumes(),
            "the tiles start over for a browser that comes back"
        );
        assert_eq!(plan.describe(), "Combined Display, tiles");

        // And one that names the Adaptive picture passes it, as on one screen.
        let combined_adaptive = Choices {
            passthrough: Some(Passthrough::AppleAdaptive),
            ..combined
        };
        assert_eq!(standard.accepts(combined_adaptive), Ok(()));
        let plan = standard.render_plan(combined_adaptive, none);
        assert!(plan.apple_combined);
        assert_eq!(
            (plan.apple_standard, plan.passthrough()),
            (
                Some(StandardQuality::Adaptive),
                Some(Passthrough::AppleAdaptive)
            )
        );
        assert!(!plan.resumes(), "drawn against what the page holds");
        assert_eq!(
            plan.describe(),
            "Combined Display, the Mac's Adaptive picture, passed through"
        );

        // No other target has a Standard quality.
        let plain = ConfigFile::parse_fixture(&vnc_toml(""))
            .unwrap()
            .targets
            .remove(0);
        assert!(!plain.standard_mode());
        assert_eq!(
            plain.render_plan(Choices::default(), none).apple_standard,
            None
        );
    }

    /// The Mac's stream is passed in the codec the session was started with,
    /// whatever the browser decodes: a browser that cannot take it is not served
    /// that session, rather than sent another. A session that names neither is
    /// refused, since the gateway encodes no picture of the Mac's. It is the media
    /// stream's choice, offered by no target without one.
    #[test]
    fn a_high_performance_session_passes_the_macs_stream_where_it_was_chosen() {
        let mac = |subtype: &str| {
            ConfigFile::parse_fixture(&vnc_toml(&format!(
                "subtype = \"{subtype}\"\nusername = \"andrew\"\npassword_ref = \"h\"\n"
            )))
            .unwrap()
            .targets
            .remove(0)
        };
        let hp = mac("ard-high-performance");
        let takes = Decoders {
            apple_media: true,
            wlshare_hevc: true,
            rdp_graphics: false,
            rdp_h264: false,
            rdp_video: false,
            tight_memory: false,
        };
        let declines = Decoders {
            apple_media: false,
            wlshare_hevc: false,
            rdp_graphics: false,
            rdp_h264: false,
            rdp_video: false,
            tight_memory: false,
        };
        let passed = Choices {
            passthrough: Some(Passthrough::AppleMedia),
            ..Choices::default()
        };
        let h264 = Choices {
            passthrough: Some(Passthrough::AppleH264),
            ..Choices::default()
        };

        assert_eq!(
            hp.offers().passthrough,
            [Passthrough::AppleMedia, Passthrough::AppleH264],
            "the picker's order"
        );
        assert!(hp.render_plan(passed, takes).apple_media);
        assert_eq!(
            hp.render_plan(passed, takes).describe(),
            "the Mac's HEVC, passed through"
        );
        assert_eq!(hp.accepts(passed), Ok(()));
        assert_eq!(
            hp.accepts(Choices::default()),
            Err(NotOffered {
                target: "mac".to_owned(),
                choice: "a picture encoded here"
            }),
            "neither stream named"
        );
        assert_eq!(hp.beyond(passed, takes), None);
        assert_eq!(hp.beyond(passed, declines), Some(Passthrough::AppleMedia));

        // The Mac's H.264 is the other stream to pass, and the gateway is not told
        // whether a browser decodes it.
        assert_eq!(hp.accepts(h264), Ok(()));
        let plan = hp.render_plan(h264, declines);
        assert!(plan.apple_h264 && !plan.apple_media);
        assert_eq!(plan.passthrough(), Some(Passthrough::AppleH264));
        assert_eq!(plan.describe(), "the Mac's H.264, passed through");
        assert_eq!(hp.beyond(h264, declines), None, "served to any browser");
        // Its HEVC is suggested where the Mac sends no picture only to a browser
        // that takes it.
        assert!(!plan.hevc_instead);
        assert!(hp.render_plan(h264, takes).hevc_instead);
        assert!(
            !hp.render_plan(passed, takes).hevc_instead,
            "the HEVC is what it passes"
        );
        assert_eq!(Passthrough::AppleH264.name(), "apple-h264");
        assert_eq!(
            hp.accepts(Choices {
                passthrough: Some(Passthrough::RdpGraphics),
                ..Choices::default()
            }),
            Err(NotOffered {
                target: "mac".to_owned(),
                choice: "a passthrough"
            }),
            "another type's stream"
        );
        assert_eq!(
            hp.render_summary(),
            "the Mac's HEVC or the Mac's H.264, passed through",
            "the file chooses neither"
        );

        // The sound comes with the picture, chosen or not, so it is not offered.
        assert!(!hp.offers().audio);
        assert!(hp.sound(Choices::default()));
        assert_eq!(
            hp.accepts(Choices {
                audio: Sound::Opus,
                ..Choices::default()
            }),
            Err(NotOffered {
                target: "mac".to_owned(),
                choice: "sound"
            })
        );

        // One tile is asked of a Mac whose picture is passed, and of no other.
        assert_eq!(
            hp.accepts(Choices {
                whole: true,
                ..passed
            }),
            Ok(())
        );
        assert_eq!(
            hp.accepts(Choices {
                whole: true,
                ..h264
            }),
            Ok(())
        );

        let standard = mac("ard");
        assert_eq!(
            standard.accepts(Choices {
                whole: true,
                passthrough: Some(Passthrough::AppleAdaptive),
                ..Choices::default()
            }),
            Err(NotOffered {
                target: "mac".to_owned(),
                choice: "a picture in one tile"
            })
        );
        assert_eq!(
            standard.accepts(Choices {
                whole: true,
                ..Choices::default()
            }),
            Err(NotOffered {
                target: "mac".to_owned(),
                choice: "a picture in one tile"
            }),
            "the Full quality is the tiles, which have no one tile to ask for"
        );
        assert_eq!(standard.offers().passthrough, [Passthrough::AppleAdaptive]);
        assert_eq!(
            standard.accepts(passed),
            Err(NotOffered {
                target: "mac".to_owned(),
                choice: "a passthrough"
            })
        );
        assert_eq!(
            standard.accepts(Choices {
                size: Sizing::Window,
                ..Choices::default()
            }),
            Err(NotOffered {
                target: "mac".to_owned(),
                choice: "resize"
            })
        );
    }

    /// The opening size resolves the same way for every engine: a kept size is
    /// the configured one or the default, and only a session that follows the
    /// window opens at the size the client asks for.
    #[cfg(feature = "wlshare")]
    #[test]
    fn the_opening_size_is_the_kept_size_or_the_clients_window() {
        let window = HostDisplay {
            w: 1728,
            h: 1004,
            scale: 200,
        };

        let sized =
            &ConfigFile::parse_fixture(&vnc_toml("subtype = \"wlshare\"\nsize = \"1600x1000\""))
                .unwrap()
                .targets[0];
        assert_eq!(sized.kept_size(), (1600, 1000));
        let unsized_ = &ConfigFile::parse_fixture(&vnc_toml("subtype = \"wlshare\""))
            .unwrap()
            .targets[0];
        assert_eq!(unsized_.kept_size(), DEFAULT_SIZE);

        for display in [Some(window), None] {
            // The target's size, whatever window the client has.
            assert_eq!(sized.opening_size(Sizing::Target, display), (1600, 1000));
            assert_eq!(unsized_.opening_size(Sizing::Target, display), DEFAULT_SIZE);
            // The default, though the target configures another.
            assert_eq!(sized.opening_size(Sizing::BuiltIn, display), DEFAULT_SIZE);
        }

        // Following the window, the configured size is not used: the session opens
        // at the client's window, and at the default for a client that named none.
        for target in [sized, unsized_] {
            assert_eq!(
                target.opening_size(Sizing::Window, Some(window)),
                (1728, 1004)
            );
            assert_eq!(target.opening_size(Sizing::Window, None), DEFAULT_SIZE);
        }
    }

    /// One key, a width by a height.
    #[test]
    fn a_size_is_written_as_a_width_by_a_height() {
        for wrong in [
            "1600",
            "1600x",
            "x1000",
            "1600 x 1000",
            "1600X1000",
            "1600x1000x2",
            "70000x1000",
        ] {
            let err =
                ConfigFile::parse_fixture(&vnc_toml(&format!("size = \"{wrong}\""))).unwrap_err();
            assert!(
                format!("{err:#}").contains("is not a width by a height"),
                "{wrong}: {err:#}"
            );
        }
    }

    /// A virtual display opens at the client's density, so the picker's size is
    /// one a 2x client's display can hold.
    #[cfg(feature = "wlshare")]
    #[test]
    fn a_size_a_retina_client_would_shrink_is_refused_on_a_virtual_display() {
        let hp =
            "subtype = \"ard-high-performance\"\nusername = \"andrew\"\npassword_ref = \"h\"\n";
        let virt = "subtype = \"ard\"\nvirtual_display = true\nusername = \"andrew\"\npassword_ref = \"h\"\n";
        for mac in [hp, virt] {
            ConfigFile::parse_fixture(&vnc_toml(&format!("{mac}size = \"1920x1080\"")))
                .expect("the most it holds at 2x");
            for over in ["2560x1440", "1921x1080", "1920x1200"] {
                let err = ConfigFile::parse_fixture(&vnc_toml(&format!("{mac}size = \"{over}\"")))
                    .unwrap_err();
                assert!(format!("{err:#}").contains("at most 1920x1080"), "{err:#}");
            }
        }
        ConfigFile::parse_fixture(&vnc_toml("subtype = \"wlshare\"\nsize = \"2560x1440\""))
            .expect("no ceiling of points elsewhere");
    }

    /// Standard mode shows the Mac's physical displays as they are, so a size there
    /// would never be stated.
    #[test]
    fn a_size_is_refused_on_a_mac_sharing_its_physical_displays() {
        let ard = "subtype = \"ard\"\nusername = \"andrew\"\npassword_ref = \"h\"\n";
        let standard = &ConfigFile::parse_fixture(&vnc_toml(ard)).unwrap().targets[0];
        assert!(!standard.sized());
        let err = ConfigFile::parse_fixture(&vnc_toml(&format!("{ard}size = \"1600x1000\"")))
            .unwrap_err();
        assert!(format!("{err:#}").contains("never sizes them"), "{err:#}");
        let virtual_display = &ConfigFile::parse_fixture(&vnc_toml(&format!(
            "{ard}virtual_display = true\nsize = \"1600x1000\""
        )))
        .unwrap()
        .targets[0];
        assert!(virtual_display.sized());
    }

    /// A plain target is shown at its server's own size, so a size there would
    /// never be stated either.
    #[cfg(feature = "wlshare")]
    #[test]
    fn a_size_is_refused_on_a_plain_vnc_target() {
        let plain = &ConfigFile::parse_fixture(&vnc_toml("")).unwrap().targets[0];
        assert!(!plain.sized());
        let err = ConfigFile::parse_fixture(&vnc_toml("size = \"1600x1000\"")).unwrap_err();
        assert!(
            format!("{err:#}").contains("own size and never sizes it"),
            "{err:#}"
        );
        let wlshare =
            &ConfigFile::parse_fixture(&vnc_toml("subtype = \"wlshare\"\nsize = \"1600x1000\""))
                .unwrap()
                .targets[0];
        assert!(wlshare.sized());
    }

    /// A count of virtual displays is one unless asked, at most two, and a key
    /// only an rdp target, a High Performance Mac and a wlshare target take:
    /// everywhere else it would change nothing. The pipeline's passthrough keeps
    /// its row beside two: the browser composes the span once and shows a
    /// display of it.
    #[cfg(feature = "wlshare")]
    #[test]
    fn virtual_displays_are_one_unless_asked_and_only_where_they_are_created() {
        let one = ConfigFile::parse_fixture(&rdp_toml(""))
            .unwrap()
            .targets
            .remove(0);
        assert_eq!(one.virtual_displays, 1);
        assert_eq!(one.offers().passthrough, [Passthrough::RdpGraphics]);

        let two = ConfigFile::parse_fixture(&rdp_toml("virtual_displays = 2"))
            .unwrap()
            .targets
            .remove(0);
        assert_eq!(two.virtual_displays, 2);
        // Two displays are passed, never encoded: the bitmap path is one.
        let err =
            ConfigFile::parse_fixture(&rdp_toml("virtual_displays = 2\negfx = false")).unwrap_err();
        assert!(format!("{err:#}").contains("never encoded here"), "{err:#}");
        assert_eq!(
            two.offers().passthrough,
            [Passthrough::RdpGraphics],
            "the passthrough shows one display of the span"
        );
        assert!(
            two.offers().resize,
            "the window still drives each display's size"
        );
        assert_eq!(
            two.accepts(Choices {
                passthrough: Some(Passthrough::RdpGraphics),
                ..Choices::default()
            }),
            Ok(())
        );
        // Where the second sits is chosen only where there is a second, on a host
        // that is told where: the Mac places its own.
        let below = Choices {
            placement: Placement::Bottom,
            ..Choices::default()
        };
        assert_eq!(two.accepts(below), Ok(()));
        assert_eq!(
            one.accepts(below).unwrap_err().choice,
            "a place for the second display"
        );

        for bad in ["virtual_displays = 0", "virtual_displays = 3"] {
            let err = ConfigFile::parse_fixture(&rdp_toml(bad)).unwrap_err();
            assert!(
                format!("{err:#}").contains("must be 1 to 2"),
                "{bad}: {err:#}"
            );
        }
        let err = ConfigFile::parse_fixture(&vnc_toml(
            "virtual_displays = 2
vnc_password_ref = \"x\"",
        ))
        .unwrap_err();
        assert!(
            format!("{err:#}").contains("lays out more than one virtual display"),
            "{err:#}"
        );
        // Standard mode's unofficial virtual display is one.
        let err = ConfigFile::parse_fixture(&vnc_toml(
            "subtype = \"ard\"\nusername = \"andrew\"\npassword_ref = \"h\"\nvirtual_display = true\nvirtual_displays = 2",
        ))
        .unwrap_err();
        assert!(
            format!("{err:#}").contains("lays out more than one virtual display"),
            "{err:#}"
        );
        // wlshare makes them on sway, so the key is taken.
        let wlshare = ConfigFile::parse_fixture(&vnc_toml(
            "subtype = \"wlshare\"\nusername = \"andrew\"\npassword_ref = \"h\"\nvirtual_displays = 2",
        ))
        .unwrap()
        .targets
        .remove(0);
        assert_eq!(wlshare.virtual_displays, 2);
        let mac = ConfigFile::parse_fixture(&vnc_toml(
            "subtype = \"ard-high-performance\"\nusername = \"andrew\"\npassword_ref = \"h\"\nvirtual_displays = 2",
        ))
        .unwrap()
        .targets
        .remove(0);
        assert_eq!(mac.virtual_displays, 2);
        assert!(mac.accepts(below).is_err());
        assert!(
            mac.offers().passthrough.contains(&Passthrough::AppleMedia),
            "each display is a stream of its own"
        );
        // One is every target's default and so is accepted anywhere.
        ConfigFile::parse_fixture(&vnc_toml(
            "virtual_displays = 1
vnc_password_ref = \"x\"",
        ))
        .unwrap();
    }

    /// Which sizings a target takes: following a window where the window can drive
    /// it, and the default beside a configured size only there.
    #[cfg(feature = "wlshare")]
    #[test]
    fn a_sizing_is_refused_where_the_target_does_not_offer_it() {
        let window = Choices {
            size: Sizing::Window,
            ..Choices::default()
        };
        let built_in = Choices {
            size: Sizing::BuiltIn,
            ..Choices::default()
        };
        let refused = |choice| {
            Err(NotOffered {
                target: "mac".to_owned(),
                choice,
            })
        };

        // A plain target is shown at its server's own size and never follows a window.
        let plain = &ConfigFile::parse_fixture(&vnc_toml("")).unwrap().targets[0];
        assert!(!plain.offers().resize);
        assert_eq!(plain.accepts(Choices::default()), Ok(()));
        assert_eq!(plain.accepts(window), refused("resize"));
        assert_eq!(plain.accepts(built_in), refused("the default size"));

        let wlshare = |extra: &str| {
            ConfigFile::parse_fixture(&vnc_toml(&format!("subtype = \"wlshare\"\n{extra}")))
                .unwrap()
                .targets
                .remove(0)
        };
        let sized = wlshare("size = \"1600x1000\"");
        for choices in [Choices::default(), window, built_in] {
            assert_eq!(sized.accepts(choices), Ok(()));
        }
        // With no size configured, the target's size already is the default.
        let unsized_ = wlshare("");
        assert_eq!(unsized_.accepts(window), Ok(()));
        assert_eq!(unsized_.accepts(built_in), refused("the default size"));
    }

    /// The one oversize check-config can see: a size the video stream would refuse
    /// at 1x. The ceiling is the stream's, so the bitmap path takes the size.
    #[test]
    fn a_size_over_the_video_ceiling_is_refused_where_the_picture_is_a_stream() {
        let err = ConfigFile::parse_fixture(&rdp_toml("size = \"5120x2880\""))
            .expect_err("a 5K size parsed");
        assert!(format!("{err:#}").contains("3840"), "{err:#}");
        for size in ["size = \"3840x2400\"", "size = \"2400x3840\""] {
            ConfigFile::parse_fixture(&rdp_toml(size))
                .expect("a 4K size, either way up, is a picture the stream takes");
        }
        ConfigFile::parse_fixture(&rdp_toml("size = \"5120x2880\"\negfx = false"))
            .expect("the bitmap path's tiles have no ceiling");
        // Up to what a Windows host opens, 8192 a side, which it would clamp a
        // larger size to: a desktop the operator did not configure.
        ConfigFile::parse_fixture(&rdp_toml("size = \"8192x8192\"\negfx = false"))
            .expect("the host's own most");
        let err = ConfigFile::parse_fixture(&rdp_toml("size = \"8194x4000\"\negfx = false"))
            .expect_err("a side past the host's most parsed");
        assert!(format!("{err:#}").contains("8192"), "{err:#}");
    }

    /// A Mac's virtual display is not configured under the smallest window
    /// Apple's own client allows, and a client's window under it opens the
    /// display at it; any other target takes either as it is.
    #[cfg(feature = "wlshare")]
    #[test]
    fn a_mac_is_not_sized_under_its_own_clients_smallest_window() {
        let hp =
            "subtype = \"ard-high-performance\"\nusername = \"andrew\"\npassword_ref = \"h\"\n";
        for size in ["640x480", "800x599", "799x600"] {
            let err = ConfigFile::parse_fixture(&vnc_toml(&format!("{hp}size = \"{size}\"")))
                .unwrap_err();
            assert!(format!("{err:#}").contains("800x600"), "{err:#}");
            ConfigFile::parse_fixture(&vnc_toml(&format!(
                "subtype = \"wlshare\"\nsize = \"{size}\""
            )))
            .expect("a wlshare target takes it");
        }
        let mac = &ConfigFile::parse_fixture(&vnc_toml(&format!("{hp}size = \"800x600\"")))
            .unwrap()
            .targets[0];
        assert_eq!(mac.kept_size(), (800, 600));
        let wlshare = &ConfigFile::parse_fixture(&vnc_toml("subtype = \"wlshare\""))
            .unwrap()
            .targets[0];
        for (small, raised) in [
            ((640, 480), (800, 600)),
            ((800, 599), (800, 600)),
            ((799, 900), (800, 900)),
        ] {
            let small = HostDisplay {
                w: small.0,
                h: small.1,
                scale: 100,
            };
            assert_eq!(
                mac.opening_size(Sizing::Window, Some(small)),
                raised,
                "raised side by side"
            );
            assert_eq!(
                wlshare.opening_size(Sizing::Window, Some(small)),
                (small.w, small.h)
            );
        }
        let least = HostDisplay {
            w: 800,
            h: 600,
            scale: 200,
        };
        assert_eq!(mac.opening_size(Sizing::Window, Some(least)), (800, 600));
    }

    /// A zero axis is refused on every target that takes a size alike — a High
    /// Performance virtual display was merely the first place it was caught
    /// misbehaving.
    #[test]
    fn a_size_requires_nonzero_dimensions() {
        for size in ["size = \"0x1000\"", "size = \"1600x0\""] {
            let apple = APPLE_SUBTYPES.iter().map(|subtype| {
                format!("subtype = \"{subtype}\"\nusername = \"andrew\"\npassword_ref = \"h\"\n")
            });
            for subtype in std::iter::once(String::new()).chain(apple) {
                let err =
                    ConfigFile::parse_fixture(&vnc_toml(&format!("{subtype}{size}"))).unwrap_err();
                assert!(
                    format!("{err:#}").contains("width and height must both be greater than zero"),
                    "{err:#}"
                );
            }
        }
    }

    #[test]
    fn a_vnc_password_on_a_non_vnc_target_is_rejected() {
        let err = ConfigFile::parse_fixture(&format!(
            r#"
            [server]
            {}

            [[targets]]
            name = "pc"
            protocol = "rdp"
            username = "u"
            password_ref = "p"
            host = "10.0.0.5"
            vnc_password_ref = "hunter2"
            "#,
            site_login_lines()
        ))
        .unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.contains("vnc_password") && msg.contains("vnc"), "{msg}");
    }

    #[test]
    fn a_domain_on_a_vnc_target_is_rejected() {
        let apple = APPLE_SUBTYPES
            .iter()
            .map(|subtype| format!("subtype = \"{subtype}\"\n"));
        for subtype in std::iter::once(String::new()).chain(apple) {
            let err = ConfigFile::parse_fixture(&vnc_toml(&format!(
                "{subtype}username = \"u\"\npassword_ref = \"p\"\ndomain = \"CORP\""
            )))
            .unwrap_err();
            let msg = format!("{err:#}");
            assert!(msg.contains("sets domain"), "{subtype:?}: {msg}");
        }
    }

    /// The RDP client logs on only through NLA, so a target without both halves of
    /// its credential could never connect and is refused up front.
    #[test]
    fn an_rdp_target_needs_username_and_password() {
        for keys in ["", "username = \"u\"", "password_ref = \"p\""] {
            let err = ConfigFile::parse_fixture(&format!(
                "[server]\n{}\n[[targets]]\nname = \"w\"\nprotocol = \"rdp\"\nhost = \"h\"\n{keys}\n",
                site_login_lines()
            ))
            .unwrap_err();
            let msg = format!("{err:#}");
            assert!(
                msg.contains("username") && msg.contains("password"),
                "{keys}: {msg}"
            );
        }
    }

    /// The clipboard is every engine's and always bridged, so a target has no key
    /// for it.
    #[test]
    fn clipboard_is_not_a_target_key() {
        for (protocol, host) in [("vnc", "10.0.0.4"), ("rdp", "10.0.0.5")] {
            let err = ConfigFile::parse_fixture(&format!(
                r#"
                [server]
                {}

                [[targets]]
                name = "box"
                protocol = "{protocol}"
                host = "{host}"
                username = "u"
                password_ref = "p"
                clipboard = true
                "#,
                site_login_lines()
            ))
            .unwrap_err();
            assert!(
                format!("{err:#}").contains("clipboard"),
                "{protocol}: {err:#}"
            );
        }
    }

    /// RDP and wlshare both offer the remote's sound as a choice; `ard` carries
    /// none and `ard-high-performance` always carries its own, so neither Apple
    /// subtype offers it, and neither does a plain `vnc` target, which lists no
    /// extension to carry any.
    #[cfg(feature = "wlshare")]
    #[test]
    fn sound_is_offered_by_rdp_and_wlshare() {
        let target = |body: &str| {
            ConfigFile::parse_fixture(&format!(
                "[server]\n{}\n[[targets]]\nname = \"desk\"\nhost = \"10.0.0.5\"\n{body}\n",
                site_login_lines()
            ))
            .unwrap()
            .resolve()
            .unwrap()
            .targets
            .remove(0)
        };
        let sound = Choices {
            audio: Sound::Opus,
            ..Choices::default()
        };

        // A plain `vnc` target lists no audio extension.
        let plain = target("protocol = \"vnc\"");
        assert!(!plain.offers().audio);
        assert!(!plain.offers().audio);
        assert_eq!(
            plain.accepts(sound),
            Err(NotOffered {
                target: "desk".to_owned(),
                choice: "sound"
            })
        );

        // A `wlshare` target lists wlshare's audio extension where it was chosen.
        let wlshare = target("protocol = \"vnc\"\nsubtype = \"wlshare\"");
        assert!(wlshare.offers().audio);
        assert_eq!(wlshare.accepts(sound), Ok(()));
        assert!(wlshare.sound(sound));
        assert!(
            !wlshare.sound(Choices::default()),
            "a session started without it asks for none"
        );
        assert_eq!(
            wlshare.audio_source_format(),
            crate::vnc_audio::SOURCE_FORMAT
        );

        // An rdp target negotiates MS-RDPEA when it connects, and what the host
        // redirects is CD-quality PCM, which is the source format the encoder is
        // built from.
        let rdp = target("protocol = \"rdp\"\nusername = \"u\"\npassword_ref = \"p\"");
        assert!(rdp.offers().audio);
        assert!(rdp.sound(sound));
        assert!(!rdp.sound(Choices::default()));
        assert_eq!(rdp.audio_source_format(), crate::audio::PCM_CD_QUALITY);
    }

    /// The camera and the microphone are offered at the picker on `rdp`, over
    /// MS-RDPECAM and MS-RDPEAI, and on `wlshare`, over its camera and microphone
    /// extensions, and refused on both Apple subtypes and on a plain `vnc` target,
    /// none of which speaks such an extension. Either stands on its own: a remote
    /// records with or without redirected sound.
    #[cfg(feature = "wlshare")]
    #[test]
    fn a_camera_and_a_microphone_are_offered_on_rdp_and_wlshare_alone() {
        let parse = |target: &str| {
            ConfigFile::parse_fixture(&format!(
                "[server]\n{}\n\n[[targets]]\n{target}",
                site_login_lines()
            ))
            .and_then(|file| file.resolve())
            .unwrap()
            .targets
            .remove(0)
        };
        let camera = Choices {
            camera: true,
            ..Choices::default()
        };
        let microphone = Choices {
            microphone: true,
            ..Choices::default()
        };
        let win = parse(
            "name = \"win\"\nprotocol = \"rdp\"\nusername = \"u\"\npassword_ref = \"p\"\nhost = \"10.0.0.5\"",
        );
        let desk = parse(
            "name = \"desk\"\nprotocol = \"vnc\"\nsubtype = \"wlshare\"\nhost = \"10.0.0.7\"",
        );
        for target in [&win, &desk] {
            let offers = target.offers();
            assert!(offers.camera && offers.microphone, "{}", target.name);
            target.accepts(camera).unwrap();
            target.accepts(microphone).unwrap();
            assert!(
                !target.sound(microphone),
                "the microphone does not need the remote's sound"
            );
        }
        let plain = parse("name = \"desk\"\nprotocol = \"vnc\"\nhost = \"10.0.0.7\"");
        let macs: Vec<TargetConfig> = APPLE_SUBTYPES
            .iter()
            .map(|subtype| {
                parse(&format!(
                    "name = \"mac\"\nprotocol = \"vnc\"\nsubtype = \"{subtype}\"\nhost = \"10.0.0.5\"\nusername = \"andrew\"\npassword_ref = \"h\""
                ))
            })
            .collect();
        for target in std::iter::once(&plain).chain(&macs) {
            let offers = target.offers();
            assert!(!offers.camera && !offers.microphone, "{}", target.name);
            // With a picture a High Performance Mac accepts, so the device is what is refused.
            let picture = offers.passthrough.first().copied();
            let camera = Choices {
                passthrough: picture,
                ..camera
            };
            let microphone = Choices {
                passthrough: picture,
                ..microphone
            };
            assert_eq!(
                target.accepts(camera).unwrap_err().choice,
                "a camera",
                "{}",
                target.name
            );
            assert_eq!(
                target.accepts(microphone).unwrap_err().choice,
                "a microphone",
                "{}",
                target.name
            );
        }
    }

    /// EGFX is RDP's, and refused on VNC by name — either value, since a key
    /// that could not do anything is a config error, not a preference. On RDP the
    /// key is read, and `false` is the bitmap path.
    #[test]
    fn egfx_belongs_to_rdp_and_is_refused_on_vnc() {
        for value in ["true", "false"] {
            let err = ConfigFile::parse_fixture(&format!(
                r#"
                [server]
                {}

                [[targets]]
                name = "nope"
                protocol = "vnc"
                host = "10.0.0.5"
                egfx = {value}
                "#,
                site_login_lines()
            ))
            .unwrap_err();
            let rendered = format!("{err:#}");
            assert!(rendered.contains("egfx"), "{rendered}");
            assert!(
                rendered.contains("rdp"),
                "the protocol that has it is named: {rendered}"
            );
        }

        let parse = |value: &str| {
            ConfigFile::parse_fixture(&format!(
                r#"
                [server]
                {}

                [[targets]]
                name = "win"
                protocol = "rdp"
                username = "u"
                password_ref = "p"
                host = "10.0.0.5"
                egfx = {value}
                "#,
                site_login_lines()
            ))
        };
        assert!(
            !parse("false").unwrap().resolve().unwrap().targets[0].egfx(),
            "the bitmap path is one key away"
        );
        assert!(parse("true").unwrap().resolve().unwrap().targets[0].egfx());
        // How the host draws it is the session's choice, not a value of the key.
        for value in [
            "\"high-quality\"",
            "\"adaptive_h264_desktop\"",
            "\"disabled\"",
        ] {
            assert!(parse(value).is_err(), "{value} is not a switch");
        }
    }

    /// The pipeline is passed in every session of a target with it on, and a page
    /// that cannot compose it is turned away. An RDP resize, which is a graphics
    /// reset, is the pipeline's too: the bitmap path offers neither.
    #[test]
    fn an_rdp_target_offers_its_pipeline_and_resize_while_the_pipeline_is_on() {
        let rdp = |extra: &str| {
            ConfigFile::parse_fixture(&format!(
                r#"
                [server]
                {}

                [[targets]]
                name = "win"
                protocol = "rdp"
                username = "u"
                password_ref = "p"
                host = "10.0.0.5"
                {extra}
                "#,
                site_login_lines()
            ))
            .and_then(ConfigFile::resolve)
            .unwrap()
            .targets
            .remove(0)
        };
        let passed = Choices {
            passthrough: Some(Passthrough::RdpGraphics),
            ..Choices::default()
        };
        let win = rdp("");
        assert_eq!(
            win.offers(),
            Offers {
                resize: true,
                audio: true,
                passthrough: &[Passthrough::RdpGraphics],
                placement: false,
                pipeline: true,
                standard_view: false,
                camera: true,
                microphone: true
            }
        );
        let composes = Decoders {
            apple_media: false,
            wlshare_hevc: false,
            rdp_graphics: true,
            rdp_h264: false,
            rdp_video: false,
            tight_memory: false,
        };
        let plan = win.render_plan(passed, composes);
        assert!(plan.rdp_graphics);
        assert_eq!(
            plan.describe(),
            "the host's graphics pipeline, passed through"
        );
        assert_eq!(win.beyond(passed, composes), None);
        let cannot = Decoders {
            rdp_graphics: false,
            rdp_h264: false,
            ..composes
        };
        assert_eq!(win.beyond(passed, cannot), Some(Passthrough::RdpGraphics));
        assert!(
            !Passthrough::RdpGraphics.chosen(),
            "passing it is no choice"
        );
        let unasked = Choices::default();
        assert!(
            win.render_plan(unasked, composes).rdp_graphics,
            "it is passed unasked"
        );
        assert_eq!(
            win.beyond(unasked, cannot),
            Some(Passthrough::RdpGraphics),
            "and refused to a page that cannot"
        );
        assert_eq!(
            win.render_summary(),
            "the host's graphics pipeline, passed through"
        );

        // H.264 on the pipeline is the session's choice and the browser's answer
        // together, and neither alone.
        let decodes = Decoders {
            apple_media: false,
            wlshare_hevc: false,
            rdp_graphics: true,
            rdp_h264: true,
            rdp_video: true,
            tight_memory: false,
        };
        for pipeline in [Pipeline::AdaptiveDesktop, Pipeline::AdaptiveRegion] {
            let adaptive = Choices {
                pipeline,
                ..Choices::default()
            };
            assert_eq!(win.accepts(adaptive), Ok(()));
            let plan = win.render_plan(adaptive, decodes);
            assert!(plan.rdp_graphics && plan.rdp_h264, "{pipeline:?}");
            // Full screen is the whole desktop's H.264 as a stream, which resumes.
            let whole = pipeline == Pipeline::AdaptiveDesktop;
            assert_eq!(plan.rdp_video, whole, "{pipeline:?}");
            assert_eq!(plan.resumes(), whole, "{pipeline:?}");
            assert_eq!(
                plan.describe(),
                if whole {
                    "the host's H.264 of the whole desktop, passed through"
                } else {
                    "the host's graphics pipeline with H.264, passed through"
                }
            );
            let cannot = Decoders {
                rdp_h264: false,
                rdp_video: false,
                ..decodes
            };
            let without = win.render_plan(adaptive, cannot);
            assert!(
                without.rdp_graphics && !without.rdp_h264,
                "a browser that cannot is passed a pipeline without it"
            );
            assert_eq!(win.beyond(adaptive, cannot), None, "and is not turned away");
            assert!(
                !cannot.draws(pipeline),
                "but is not started one that chose it"
            );
        }
        assert!(
            !win.render_plan(unasked, decodes).rdp_h264,
            "high quality unless chosen"
        );

        // The whole desktop's H.264 is composed by nothing, so a browser that
        // decodes it and cannot compose is served it, and nothing else.
        let video_only = Decoders {
            apple_media: false,
            wlshare_hevc: false,
            rdp_graphics: false,
            rdp_h264: false,
            rdp_video: true,
            tight_memory: false,
        };
        let whole = Choices {
            pipeline: Pipeline::AdaptiveDesktop,
            ..Choices::default()
        };
        assert_eq!(win.beyond(whole, video_only), None);
        assert!(video_only.draws(Pipeline::AdaptiveDesktop));
        assert!(win.render_plan(whole, video_only).rdp_video);
        for pipeline in [Pipeline::HighQuality, Pipeline::AdaptiveRegion] {
            let composed = Choices {
                pipeline,
                ..Choices::default()
            };
            assert_eq!(
                win.beyond(composed, video_only),
                Some(Passthrough::RdpGraphics),
                "{pipeline:?}"
            );
        }
        // And a browser that composes but decodes no video is not started it.
        let compose_only = Decoders {
            rdp_video: false,
            ..decodes
        };
        assert!(!compose_only.draws(Pipeline::AdaptiveDesktop));
        assert!(!win.render_plan(whole, compose_only).rdp_h264);

        let bitmap = rdp("egfx = false");
        assert_eq!(
            bitmap.offers(),
            Offers {
                resize: false,
                audio: true,
                passthrough: &[],
                placement: false,
                pipeline: false,
                standard_view: false,
                camera: true,
                microphone: true
            }
        );
        assert_eq!(
            bitmap.accepts(passed),
            Err(NotOffered {
                target: "win".to_owned(),
                choice: "a passthrough"
            })
        );
        assert_eq!(
            bitmap.accepts(Choices {
                size: Sizing::Window,
                ..Choices::default()
            }),
            Err(NotOffered {
                target: "win".to_owned(),
                choice: "resize"
            })
        );
        assert_eq!(
            bitmap.accepts(Choices {
                pipeline: Pipeline::AdaptiveDesktop,
                ..Choices::default()
            }),
            Err(NotOffered {
                target: "win".to_owned(),
                choice: "adaptive H.264"
            })
        );
    }

    /// Standard mode never touches the Mac's sound, so an `ard` target has none to
    /// offer, and its picture is the Mac's own but for Combined Display's tiles,
    /// whose quality alone it takes.
    #[test]
    fn a_standard_mac_carries_no_sound() {
        let target = "[[targets]]\nname = \"mac\"\nprotocol = \"vnc\"\nsubtype = \"ard\"\n\
                      host = \"10.0.0.5\"\nusername = \"andrew\"\npassword_ref = \"h\"\n";
        let config =
            ConfigFile::parse_fixture(&format!("[server]\n{}\n{target}", site_login_lines()))
                .unwrap()
                .resolve()
                .unwrap();
        assert!(!config.targets[0].offers().audio);
        assert!(!config.targets[0].sound(Choices {
            audio: Sound::Opus,
            ..Choices::default()
        }));
    }

    /// High Performance brings the Mac's sound on its own media stream, beside the
    /// picture: always on, and not a session's to choose.
    #[test]
    fn high_performance_carries_its_media_streams_sound() {
        let target = "[[targets]]\nname = \"mac\"\nprotocol = \"vnc\"\nsubtype = \"ard-high-performance\"\n\
                      host = \"10.0.0.5\"\nusername = \"andrew\"\npassword_ref = \"h\"\n";
        let config =
            ConfigFile::parse_fixture(&format!("[server]\n{}\n{target}", site_login_lines()))
                .unwrap()
                .resolve()
                .unwrap();
        let mac = &config.targets[0];
        assert_eq!(mac.subtype, Some(Subtype::ArdHighPerformance));
        assert!(mac.media_stream());
        assert!(
            mac.sound(Choices::default()),
            "the sound leg comes with the picture"
        );
        assert!(!mac.offers().audio, "so there is nothing to choose");
    }

    /// The pre-negotiation format follows the engine: CD quality is what RDP is
    /// asked for, 48 kHz stereo is what wlshare is asked for.
    #[cfg(feature = "wlshare")]
    #[test]
    fn the_audio_source_format_is_the_engines() {
        // The format is the protocol's, and is what the RDP client asks a host for.
        let rdp = ConfigFile::parse_fixture(&format!(
            "[server]\n{}\n[[targets]]\nname = \"w\"\nprotocol = \"rdp\"\nhost = \"h\"\nusername = \"u\"\npassword_ref = \"p\"\n",
            site_login_lines()
        ))
        .unwrap()
        .resolve()
        .unwrap();
        assert_eq!(
            rdp.targets[0].audio_source_format(),
            crate::audio::PCM_CD_QUALITY
        );

        // A wlshare target's is the format this client asks the extension
        // for, which is the same 48 kHz stereo and needs no resampling either.
        let vnc = ConfigFile::parse_fixture(&format!(
            "[server]\n{}\n[[targets]]\nname = \"v\"\nprotocol = \"vnc\"\nsubtype = \"wlshare\"\nhost = \"h\"\n",
            site_login_lines()
        ))
        .unwrap()
        .resolve()
        .unwrap();
        assert_eq!(
            vnc.targets[0].audio_source_format(),
            crate::vnc_audio::SOURCE_FORMAT
        );
        assert_eq!(crate::vnc_audio::SOURCE_FORMAT.sample_rate, 48_000);
        assert_eq!(crate::vnc_audio::SOURCE_FORMAT.bits_per_sample, 16);
    }

    // ---- the adaptive dials --------------------------------------------------

    /// A wlshare target, whose sessions can carry sound, with `body` added to it.
    #[cfg(feature = "wlshare")]
    fn parse_audio_target(body: &str) -> anyhow::Result<AppConfig> {
        ConfigFile::parse_fixture(&format!(
            r#"
            [server]
            {}

            [[targets]]
            name = "t"
            protocol = "vnc"
            subtype = "wlshare"
            host = "10.0.0.5"
            {body}
            "#,
            site_login_lines()
        ))?
        .resolve()
    }

    /// An RDP target on bitmap updates, whose picture is encoded here: the stream
    /// keys reach no other RDP target, whose pipeline is passed.
    fn parse_target(body: &str) -> anyhow::Result<AppConfig> {
        ConfigFile::parse_fixture(&format!(
            r#"
            [server]
            {}

            [[targets]]
            name = "t"
            protocol = "rdp"
            username = "u"
            password_ref = "p"
            host = "10.0.0.5"
            egfx = false
            {body}
            "#,
            site_login_lines()
        ))?
        .resolve()
    }

    /// Lossless sound is a session's choice, on the two targets whose sound is
    /// one, and not a key of the file.
    #[cfg(feature = "wlshare")]
    #[test]
    fn lossless_sound_is_chosen_at_the_picker_where_there_is_sound_to_choose() {
        let wlshare = parse_audio_target("").unwrap().targets[0].clone();
        let rdp = parse_target("").unwrap().targets[0].clone();
        let chose = |audio| Choices {
            audio,
            ..Choices::default()
        };

        for target in [&wlshare, &rdp] {
            for audio in [Sound::Off, Sound::Opus] {
                assert!(!target.lossless(chose(audio)));
            }
            assert_eq!(target.accepts(chose(Sound::Flac)), Ok(()));
            assert!(target.sound(chose(Sound::Flac)) && target.lossless(chose(Sound::Flac)));
        }

        assert!(
            parse_target("audio_format = \"flac\"").is_err(),
            "not a key of the file"
        );
        assert!(
            serde_json::from_str::<Sound>("\"pcm\"").is_err(),
            "no third format"
        );
        // No sound to choose a format for: a plain vnc target, and both Macs.
        for kind in [
            "",
            "subtype = \"ard\"\nusername = \"u\"",
            "subtype = \"ard-high-performance\"\nusername = \"u\"",
        ] {
            let target = ConfigFile::parse_fixture(&format!(
                "[server]\n{}\n[[targets]]\nname = \"v\"\nprotocol = \"vnc\"\n{kind}\nhost = \"h\"\npassword_ref = \"p\"\n",
                site_login_lines()
            ))
            .and_then(ConfigFile::resolve)
            .unwrap()
            .targets
            .remove(0);
            assert_eq!(
                target.accepts(chose(Sound::Flac)),
                Err(NotOffered {
                    target: "v".to_owned(),
                    choice: "sound"
                }),
                "{kind}"
            );
            assert!(!target.lossless(chose(Sound::Flac)), "{kind}");
        }
    }

    /// wlshare's two tiles are chosen at the picker, against its video: a session
    /// started with one asks wlshare for those tiles, the lossless ones decoded
    /// by the page's module; one that names its video, or
    /// nothing, is sent the video.
    #[cfg(feature = "wlshare")]
    #[test]
    fn wlshares_tiles_are_a_choice_at_the_picker() {
        let video = Choices {
            passthrough: Some(Passthrough::WlshareVideo),
            ..Choices::default()
        };
        let cfg = ConfigFile::parse_fixture(&vnc_toml("subtype = \"wlshare\""))
            .expect("a wlshare target");
        let target = &cfg.targets[0];
        assert_eq!(
            target.offers().passthrough,
            &[
                Passthrough::WlshareVideo,
                Passthrough::Wlshare444,
                Passthrough::WlshareTilesMotion,
                Passthrough::WlshareTilesLossless
            ]
        );
        for (passthrough, kind, describe) in [
            (
                Passthrough::WlshareTilesMotion,
                WlshareTiles::Motion,
                "tiles with motion",
            ),
            (
                Passthrough::WlshareTilesLossless,
                WlshareTiles::Lossless,
                "lossless tiles",
            ),
        ] {
            let tiles = Choices {
                passthrough: Some(passthrough),
                ..Choices::default()
            };
            target.accepts(tiles).expect("the tiles are offered");
            let plan = target.render_plan(tiles, Decoders::ALL);
            assert_eq!(
                plan,
                RenderPlan {
                    apple_media: false,
                    apple_h264: false,
                    hevc_instead: false,
                    apple_standard: None,
                    apple_combined: false,
                    rdp_graphics: false,
                    rdp_h264: false,
                    rdp_video: false,
                    rdp_small_cache: false,
                    wlshare: true,
                    wlshare_tiles: Some(kind),
                    wlshare_codec: WlshareCodec::H264,
                    wlshare_hevc: false,
                },
                "{passthrough:?}"
            );
            assert_eq!(plan.describe(), describe);
            assert_eq!(plan.passthrough(), Some(passthrough));
        }
        // The lossless tiles are decoded by the module that composes an RDP
        // host's pipeline: a browser without it is beyond them, and no other.
        let moduleless = Decoders {
            apple_media: false,
            wlshare_hevc: false,
            rdp_graphics: false,
            rdp_h264: false,
            rdp_video: false,
            tight_memory: false,
        };
        let lossless = Choices {
            passthrough: Some(Passthrough::WlshareTilesLossless),
            ..Choices::default()
        };
        assert_eq!(
            target.beyond(lossless, moduleless),
            Some(Passthrough::WlshareTilesLossless)
        );
        assert_eq!(target.beyond(lossless, Decoders::ALL), None);
        assert_eq!(
            target.beyond(
                Choices {
                    passthrough: Some(Passthrough::WlshareTilesMotion),
                    ..Choices::default()
                },
                moduleless
            ),
            None
        );
        for choices in [video, Choices::default()] {
            let plan = target.render_plan(choices, Decoders::ALL);
            assert!(
                plan.wlshare
                    && plan.wlshare_tiles.is_none()
                    && plan.wlshare_codec == WlshareCodec::H264,
                "{choices:?}"
            );
            assert_eq!(
                plan.passthrough(),
                Some(Passthrough::WlshareVideo),
                "{choices:?}"
            );
        }
        // Its video at 4:4:4 is its video in another codec, chosen as its tiles
        // are, and served to a browser whatever it said: the page greys it by
        // its decoder.
        let other = Choices {
            passthrough: Some(Passthrough::Wlshare444),
            ..Choices::default()
        };
        target.accepts(other).expect("the codec is offered");
        let plan = target.render_plan(other, Decoders::ALL);
        assert!(plan.wlshare && plan.wlshare_tiles.is_none());
        assert_eq!(plan.wlshare_codec, WlshareCodec::Yuv444);
        assert_eq!(plan.describe(), "video at 4:4:4");
        assert_eq!(plan.passthrough(), Some(Passthrough::Wlshare444));
        assert!(plan.resumes());
        assert_eq!(target.beyond(other, moduleless), None);
    }

    /// wlshare's pictures are wlshare's alone: a plain `vnc` target, which reads the
    /// same server through the RFB baseline, and an RDP target refuse a session that
    /// names either.
    #[test]
    fn wlshares_pictures_are_refused_elsewhere() {
        let plain = ConfigFile::parse_fixture(&vnc_toml(""))
            .unwrap()
            .targets
            .remove(0);
        let rdp = parse_target("").unwrap().targets.remove(0);
        for target in [&plain, &rdp] {
            for passthrough in [
                Passthrough::WlshareVideo,
                Passthrough::Wlshare444,
                Passthrough::WlshareTilesMotion,
                Passthrough::WlshareTilesLossless,
            ] {
                let err = target
                    .accepts(Choices {
                        passthrough: Some(passthrough),
                        ..Choices::default()
                    })
                    .unwrap_err();
                assert_eq!(
                    err.choice, "a passthrough",
                    "{:?} {passthrough:?}",
                    target.protocol
                );
            }
        }
    }
}
