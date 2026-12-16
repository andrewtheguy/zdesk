//! The picture this gateway codes itself, plain VNC's, the RDP bitmap path's and a
//! Standard Mac's Full quality: the desktop in 64×64 tiles, each changed tile a PNG
//! the browser decodes on its own.
//!
//! Every tile is lossless the moment it is sent: a PNG of a palette where it holds
//! few enough colours ([`PALETTE`]), which is most of a desktop, text, rules and flat
//! panels, and a PNG of RGB where it does not, a photograph or a gradient. Nothing is
//! sent twice, and no tile is coarser on a slow link: what a slow link gets is fewer
//! rounds. Every tile is drawn on its own, so a tile sent replaces what the browser
//! held there whatever it held, and none depends on another.
//!
//! The coder holds the desktop's pixels in a [`Mirror`] and which tiles the browser
//! is owed. A round ([`Tiles::take_round`]) takes the tiles owed, a row's run of them
//! at a time, out of the mirror, so the engine goes on blitting into it while the
//! round is coded on a blocking worker; what lands meanwhile marks its tiles owed
//! again for the next. Runs are coded on every core ([`Round::code`]), and each run
//! is cut where its tiles go from a palette to RGB, so a row is as few images as it
//! can be. What paces the rounds is [`crate::encode`]'s: the browser's painting,
//! which a slow link holds back, so damage merges in the mirror.

use anyhow::Context as _;
use rayon::prelude::*;

use crate::shadow::Rect;
use crate::video::Mirror;

/// The side of a tile, in pixels. A tile at the right or bottom edge of a desktop
/// whose side is not a multiple of it is cut there.
pub const TILE: u16 = 64;

/// The most colours a tile may hold to be a PNG of a palette: a tile of text, rules
/// and flat panels fits one, and costs a fraction of its RGB. A tile with more is a
/// PNG of RGB.
const PALETTE: usize = 256;

/// The image a coded rectangle is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// A PNG, lossless: every tile this gateway codes.
    Png,
    /// A lossless WebP, which only wlshare's tiles with motion send, where the
    /// desktop is still: the rectangle's pixels, depending on nothing before it.
    /// Nothing here codes one.
    Webp,
    /// A planar bitmap in wlshare's still stream, which only its lossless tiles
    /// send where the desktop is still: the rectangle's pixels, lossless, read
    /// after the stream's bodies before it. Nothing here codes one.
    Still,
    /// A median predictor's residuals, which only wlshare's lossless tiles send
    /// where the desktop moves: the rectangle's pixels, lossless, depending on
    /// nothing before it. Nothing here codes one.
    Median,
}

impl Format {
    /// The format's byte in a `TILE` record ([`crate::protocol::batch`]).
    pub fn code(self) -> u8 {
        match self {
            Self::Png => crate::protocol::batch::TILE_PNG,
            Self::Webp => crate::protocol::batch::TILE_WEBP,
            Self::Still => crate::protocol::batch::TILE_STILL,
            Self::Median => crate::protocol::batch::TILE_MEDIAN,
        }
    }
}

/// The desktop's pixels and which tiles the browser is owed.
pub struct Tiles {
    /// The desktop, learned from [`crate::protocol::ServerMsg::Resize`]. `None` until
    /// the engine has announced one, which it always does before any damage.
    size: Option<(u16, u16)>,
    /// Built by the first blit of a desktop: see [`Self::mirror_mut`].
    mirror: Option<Mirror>,
    /// One per tile, row by row: changed since it was last taken for a round, so the
    /// next round takes it.
    owed: Vec<bool>,
    cols: usize,
    rows: usize,
    /// How many tiles are owed.
    dirty: usize,
    /// Whether a round is away being coded. At most one is, so rounds reach the
    /// browser in the order they were taken.
    round_out: bool,
    /// The browser is to be told the picture starts here, from nothing, ahead of the
    /// next round's tiles: the first of a session, and after [`Self::reset`].
    start_owed: bool,
}

impl Default for Tiles {
    fn default() -> Self {
        Self::new()
    }
}

impl Tiles {
    pub fn new() -> Self {
        Self {
            size: None,
            mirror: None,
            owed: Vec::new(),
            cols: 0,
            rows: 0,
            dirty: 0,
            round_out: false,
            start_owed: true,
        }
    }

    /// Adopt the desktop the client is about to be told about.
    ///
    /// Cannot fail, and is all that happens on the message path. A different size
    /// drops the mirror and every tile: the browser's canvas starts over black at the
    /// new size, and the remote repaints it, which the next blit builds the mirror for.
    pub fn want(&mut self, w: u16, h: u16) {
        if self.size != Some((w, h)) {
            self.size = Some((w, h));
            self.mirror = None;
            self.owed.clear();
            (self.cols, self.rows, self.dirty) = (0, 0, 0);
            self.start_owed = true;
        }
    }

    /// The desktop as last [`Self::want`]ed, or `None` before any: what a source
    /// that refuses a desktop past the picture ceiling checks before a blit
    /// ([`crate::encode::VideoSink::damage`]). The tiles themselves have no ceiling:
    /// they hold a desktop of any size the remote sends.
    pub fn size(&self) -> Option<(u16, u16)> {
        self.size
    }

    /// The mirror, built if it is not there yet, with every tile clean: what the
    /// mirror starts as is the black the browser's canvas does.
    ///
    /// Built on the pixel path rather than where the size arrives, because it can
    /// fail, and the size arrives inside `VideoSink::msg`, whose error every caller
    /// reads as "the browser has gone". Every caller of this is on the engines' `?`
    /// path, which ends the session with the message attached.
    fn mirror_mut(&mut self) -> anyhow::Result<&mut Mirror> {
        if self.mirror.is_none() {
            let (w, h) = self.size.ok_or_else(|| {
                anyhow::anyhow!("the tiles were asked for pixels before a desktop size")
            })?;
            let mirror = Mirror::new(w, h)?;
            self.cols = usize::from(w.div_ceil(TILE));
            self.rows = usize::from(h.div_ceil(TILE));
            self.owed = vec![false; self.cols * self.rows];
            self.mirror = Some(mirror);
        }
        Ok(self.mirror.as_mut().expect("just built"))
    }

    /// Copy a changed rectangle's source pixels into the mirror, and mark every tile
    /// it touches owed.
    pub fn blit(&mut self, rect: Rect, rgb: &[u8]) -> anyhow::Result<()> {
        self.mirror_mut()?.blit(rect, rgb)?;
        let (first_col, last_col) = (
            usize::from(rect.left / TILE),
            usize::from(rect.right / TILE),
        );
        let (first_row, last_row) = (
            usize::from(rect.top / TILE),
            usize::from(rect.bottom / TILE),
        );
        for row in first_row..=last_row {
            for owed in &mut self.owed[row * self.cols + first_col..=row * self.cols + last_col] {
                if !*owed {
                    *owed = true;
                    self.dirty += 1;
                }
            }
        }
        Ok(())
    }

    /// Owe the browser the whole picture again, from its start: for a client that has
    /// to be able to draw from here, after a reattach, a repaint or the gap of a passed
    /// stream. Before the first blit there is nothing to owe but the start.
    pub fn reset(&mut self) {
        self.start_owed = true;
        if self.mirror.is_some() {
            self.owed.fill(true);
            self.dirty = self.owed.len();
        }
    }

    /// Whether a round is away being coded.
    pub fn round_out(&self) -> bool {
        self.round_out
    }

    /// Whether a round would take anything now: tiles changed. Never while a round is
    /// out, whose return says so instead, so an engine waiting on this is not woken to
    /// take nothing.
    pub fn owes(&self) -> bool {
        !self.round_out && self.dirty > 0
    }

    /// Whether the next round starts the picture over: what the order task tells the
    /// browser ahead of its tiles, and what the frame interval does not hold back.
    pub fn restarting(&self) -> bool {
        self.start_owed && self.dirty > 0
    }

    /// Take every tile owed, for a round coded on a blocking worker. `None` when
    /// nothing is owed, and while a round is out.
    pub fn take_round(&mut self) -> Option<Round> {
        if !self.owes() {
            return None;
        }
        let mirror = self.mirror.as_ref()?;
        let (w, h) = mirror.size();
        let mut runs = Vec::new();
        for row in 0..self.rows {
            let mut col = 0;
            while col < self.cols {
                let start = col;
                while col < self.cols && std::mem::take(&mut self.owed[row * self.cols + col]) {
                    col += 1;
                }
                if col == start {
                    col += 1;
                    continue;
                }
                let x = start as u16 * TILE;
                let y = row as u16 * TILE;
                let width = (col as u16 * TILE).min(w) - x;
                let height = TILE.min(h - y);
                let rect = Rect::from_size(x, y, width, height).expect("a run of tiles has a size");
                let mut rgb = Vec::new();
                mirror
                    .crop_into(rect, &mut rgb)
                    .expect("a run of tiles is inside the desktop");
                runs.push(Run {
                    cols: col - start,
                    rect,
                    rgb,
                });
            }
        }
        self.dirty = 0;
        self.round_out = true;
        let start = std::mem::take(&mut self.start_owed);
        Some(Round { runs, start })
    }

    /// The round that was out is back: the next may be taken. A tile that changed
    /// while it was out is owed already, and goes in the next.
    pub fn put_back(&mut self) {
        self.round_out = false;
    }
}

/// A row's run of tiles a round took, and their pixels.
struct Run {
    /// How many tiles it is.
    cols: usize,
    rect: Rect,
    /// The run's pixels, packed RGB888, `rect`'s width a row.
    rgb: Vec<u8>,
}

/// The tiles a round took, away from [`Tiles`] while a blocking worker codes them.
pub struct Round {
    runs: Vec<Run>,
    /// The browser is to be told the picture starts here, ahead of this round's tiles.
    pub start: bool,
}

impl Round {
    /// How many tiles the round took.
    pub fn tiles(&self) -> usize {
        self.runs.iter().map(|run| run.cols).sum()
    }

    /// Code every run, on every core, in the order the browser draws them: rows top
    /// to bottom, each left to right. Blocking: call it on a worker.
    pub fn code(&self) -> anyhow::Result<Vec<Coded>> {
        let coded: Vec<Vec<Coded>> = self
            .runs
            .par_iter()
            .map(code_run)
            .collect::<anyhow::Result<_>>()?;
        Ok(coded.into_iter().flatten().collect())
    }
}

/// One rectangle of a run, coded: where it is, and its image.
#[derive(Debug)]
pub struct Coded {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
    pub format: Format,
    pub data: Vec<u8>,
}

/// Code `run` as PNGs, cut where its tiles go from fitting a palette to not, so a
/// photograph beside text does not take the text's tiles to RGB with it.
///
/// Each tile is weighed alone, so adjacent tiles that each fit a palette but
/// together hold more than [`PALETTE`] colours are one PNG of RGB: still lossless,
/// only larger than a palette's would be.
fn code_run(run: &Run) -> anyhow::Result<Vec<Coded>> {
    let (width, height) = (usize::from(run.rect.w()), usize::from(run.rect.h()));
    let tile = usize::from(TILE);
    let indexed: Vec<bool> = (0..run.cols)
        .map(|i| {
            let left = i * tile;
            let right = (left + tile).min(width);
            palette(rows(&run.rgb, width, left, right, height)).is_some()
        })
        .collect();
    let mut coded = Vec::new();
    let mut first = 0;
    while first < run.cols {
        let last = (first..run.cols)
            .take_while(|&i| indexed[i] == indexed[first])
            .last()
            .expect("a run of at least one");
        let left = first * tile;
        let right = ((last + 1) * tile).min(width);
        let rgb: Vec<u8> = rows(&run.rgb, width, left, right, height)
            .flatten()
            .copied()
            .collect();
        let (w, h) = ((right - left) as u16, height as u16);
        let data = png(w, h, &rgb).with_context(|| format!("coding a {w}x{h} tile as PNG"))?;
        coded.push(Coded {
            x: run.rect.left + left as u16,
            y: run.rect.top,
            w,
            h,
            format: Format::Png,
            data,
        });
        first = last + 1;
    }
    Ok(coded)
}

/// The columns `left..right` of each of `height` rows of a `width`-wide RGB888
/// picture.
fn rows(
    rgb: &[u8],
    width: usize,
    left: usize,
    right: usize,
    height: usize,
) -> impl Iterator<Item = &[u8]> + Clone {
    (0..height).map(move |row| &rgb[(row * width + left) * 3..(row * width + right) * 3])
}

/// The picture's colours, at most [`PALETTE`] of them, and each pixel's index into
/// them; `None` for a picture of more.
///
/// An open-addressed table of twice the palette's slots, a pixel the same as the one
/// before it taking no lookup: a desktop's runs of one colour are most of its pixels.
fn palette<'a>(rows: impl Iterator<Item = &'a [u8]>) -> Option<(Vec<u8>, Vec<u8>)> {
    const SLOTS: usize = PALETTE * 4;
    // A slot holds its colour plus one, so zero is empty, and its index.
    let mut table = [(0u32, 0u8); SLOTS];
    let mut colours: Vec<u8> = Vec::new();
    let mut indices = Vec::new();
    let mut last: Option<(u32, u8)> = None;
    for row in rows {
        for pixel in row.as_chunks::<3>().0 {
            let key = u32::from(pixel[0]) << 16 | u32::from(pixel[1]) << 8 | u32::from(pixel[2]);
            if let Some((colour, index)) = last
                && colour == key
            {
                indices.push(index);
                continue;
            }
            let mut slot = (key.wrapping_mul(0x9E37_79B1) >> 22) as usize % SLOTS;
            let index = loop {
                match table[slot] {
                    (0, _) => {
                        let count = colours.len() / 3;
                        if count == PALETTE {
                            return None;
                        }
                        colours.extend_from_slice(pixel);
                        table[slot] = (key + 1, count as u8);
                        break count as u8;
                    }
                    (held, index) if held == key + 1 => break index,
                    _ => slot = (slot + 1) % SLOTS,
                }
            };
            last = Some((key, index));
            indices.push(index);
        }
    }
    Some((colours, indices))
}

/// `rgb`, a `w`×`h` picture, as a PNG: of a palette where it fits one, unfiltered,
/// since a palette's indices are not a signal a filter predicts, and otherwise of RGB
/// with each row's filter chosen.
fn png(w: u16, h: u16, rgb: &[u8]) -> anyhow::Result<Vec<u8>> {
    let width = usize::from(w);
    let mut out = Vec::with_capacity(rgb.len() / 4 + 256);
    let mut encoder = png::Encoder::new(&mut out, u32::from(w), u32::from(h));
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let indexed = palette(rgb.chunks_exact(width * 3));
    if let Some((colours, _)) = &indexed {
        encoder.set_color(png::ColorType::Indexed);
        encoder.set_palette(colours.clone());
        encoder.set_filter(png::Filter::NoFilter);
    } else {
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_filter(png::Filter::Adaptive);
    }
    let mut writer = encoder.write_header()?;
    match &indexed {
        Some((_, indices)) => writer.write_image_data(indices)?,
        None => writer.write_image_data(rgb)?,
    }
    writer.finish()?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(x: u16, y: u16, w: u16, h: u16) -> Rect {
        Rect::from_size(x, y, w, h).expect("a rectangle with a size")
    }

    fn flat(w: u16, h: u16, colour: [u8; 3]) -> Vec<u8> {
        colour
            .iter()
            .copied()
            .cycle()
            .take(usize::from(w) * usize::from(h) * 3)
            .collect()
    }

    /// `w`×`h` of noise, more colours than any palette.
    fn noise(w: u16, h: u16, salt: u32) -> Vec<u8> {
        let mut seed = salt;
        (0..usize::from(w) * usize::from(h) * 3)
            .map(|_| {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                (seed >> 16) as u8
            })
            .collect()
    }

    fn tiles(w: u16, h: u16) -> Tiles {
        let mut tiles = Tiles::new();
        tiles.want(w, h);
        tiles
    }

    /// A round, coded and brought back.
    fn sent(tiles: &mut Tiles) -> (Round, Vec<Coded>) {
        let round = tiles.take_round().expect("something owed");
        let coded = round.code().expect("a round codes");
        tiles.put_back();
        (round, coded)
    }

    /// A PNG's pixels, as RGB, and whether it was of a palette.
    fn unpng(data: &[u8]) -> (u32, u32, Vec<u8>, bool) {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(data));
        decoder.set_transformations(png::Transformations::EXPAND);
        let mut reader = decoder.read_info().expect("a PNG");
        let indexed = reader.info().color_type == png::ColorType::Indexed;
        let mut buf = vec![0; reader.output_buffer_size().expect("a size")];
        let info = reader.next_frame(&mut buf).expect("a frame");
        assert_eq!(info.color_type, png::ColorType::Rgb);
        buf.truncate(info.buffer_size());
        (info.width, info.height, buf, indexed)
    }

    /// A blit owes the tiles it touches and no others, a round takes a row's owed
    /// tiles as one run, and a round taken leaves nothing owed.
    #[test]
    fn a_round_takes_the_tiles_a_blit_touched_a_rows_run_at_a_time() {
        let mut tiles = tiles(320, 200);
        tiles
            .blit(placed(60, 10, 80, 60), &flat(80, 60, [10, 20, 30]))
            .expect("a blit");
        assert!(tiles.owes());
        let (round, coded) = sent(&mut tiles);
        assert!(round.start, "the session's first round starts the picture");
        assert_eq!(round.tiles(), 6, "columns 0–2 of rows 0 and 1");
        let rects: Vec<_> = coded
            .iter()
            .map(|part| (part.x, part.y, part.w, part.h, part.format))
            .collect();
        assert_eq!(
            rects,
            [(0, 0, 192, 64, Format::Png), (0, 64, 192, 64, Format::Png)]
        );
        assert!(!tiles.owes(), "a round taken leaves nothing owed");
        assert!(tiles.take_round().is_none());
    }

    /// Every tile is a PNG of exactly its pixels, of a palette where it fits one and
    /// of RGB where it does not, a run cut where that changes.
    #[test]
    fn every_tile_is_sent_losslessly_at_once() {
        let mut tiles = tiles(256, 64);
        let mut picture = flat(256, 64, [200, 200, 200]);
        let photo = noise(64, 64, 7);
        for row in 0..64 {
            picture[(row * 256 + 64) * 3..(row * 256 + 128) * 3]
                .copy_from_slice(&photo[row * 192..(row + 1) * 192]);
        }
        tiles.blit(placed(0, 0, 256, 64), &picture).expect("a blit");
        let (_, coded) = sent(&mut tiles);
        let parts: Vec<_> = coded
            .iter()
            .map(|part| (part.x, part.w, part.format))
            .collect();
        assert_eq!(
            parts,
            [
                (0, 64, Format::Png),
                (64, 64, Format::Png),
                (128, 128, Format::Png)
            ]
        );
        let kinds: Vec<_> = coded.iter().map(|part| unpng(&part.data).3).collect();
        assert_eq!(kinds, [true, false, true], "palette, RGB, palette");
        let (w, h, rgb, _) = unpng(&coded[1].data);
        assert_eq!((w, h), (64, 64));
        assert_eq!(rgb, photo, "the photograph's PNG is not its pixels");
        let (w, h, rgb, _) = unpng(&coded[2].data);
        assert_eq!((w, h), (128, 64));
        assert!(
            rgb.as_chunks::<3>()
                .0
                .iter()
                .all(|pixel| *pixel == [200, 200, 200]),
            "the PNG is not the pixels"
        );
    }

    /// A tile is sent once: nothing is owed after it however long it stays still, and
    /// it is owed again only when it changes.
    #[test]
    fn a_still_tile_is_owed_nothing_more() {
        let mut tiles = tiles(128, 64);
        tiles
            .blit(placed(0, 0, 64, 64), &noise(64, 64, 3))
            .expect("a blit");
        sent(&mut tiles);
        assert!(!tiles.owes());
        tiles
            .blit(placed(0, 0, 64, 64), &noise(64, 64, 4))
            .expect("a blit");
        let (round, _) = sent(&mut tiles);
        assert_eq!(round.tiles(), 1);
    }

    /// The whole picture again, for a client starting over: every tile, behind a start.
    #[test]
    fn a_reset_owes_the_whole_picture_from_its_start() {
        let mut tiles = tiles(200, 100);
        tiles
            .blit(placed(0, 0, 10, 10), &flat(10, 10, [1, 1, 1]))
            .expect("a blit");
        sent(&mut tiles);
        tiles.reset();
        assert!(tiles.restarting());
        let (round, coded) = sent(&mut tiles);
        assert!(round.start && round.tiles() == 8);
        // An odd desktop's last column and row are cut at its edge.
        let rects: Vec<_> = coded
            .iter()
            .map(|part| (part.x, part.y, part.w, part.h))
            .collect();
        assert_eq!(rects, [(0, 0, 200, 64), (0, 64, 200, 36)]);
        assert!(!tiles.restarting());
    }

    /// Nothing is taken while a round is out, and a resize meanwhile owes the new
    /// desktop's first pixels to a round of their own, which starts the picture over.
    #[test]
    fn a_resize_while_a_round_is_out_starts_the_next_round_over() {
        let mut tiles = tiles(128, 128);
        tiles
            .blit(placed(0, 0, 128, 128), &noise(128, 128, 1))
            .expect("a blit");
        let stale = tiles.take_round().expect("owed");
        stale.code().expect("a round codes");
        tiles.want(64, 64);
        tiles
            .blit(placed(0, 0, 64, 64), &flat(64, 64, [5, 5, 5]))
            .expect("a blit at the new size");
        assert!(!tiles.owes(), "nothing while the round is out");
        tiles.put_back();
        let (round, coded) = sent(&mut tiles);
        assert!(round.start, "the new desktop's picture starts over");
        assert_eq!(coded.len(), 1);
    }

    /// Pixels before a size are refused by name, and a desktop past the video
    /// stream's ceiling is held like any other: the tiles have no ceiling of their
    /// own, and a source that refuses one does so before its pixels reach here.
    #[test]
    fn a_desktop_without_a_size_is_refused_and_one_past_the_ceiling_is_held() {
        let mut tiles = Tiles::new();
        assert!(tiles.size().is_none());
        assert!(tiles.blit(placed(0, 0, 1, 1), &[0, 0, 0]).is_err());
        tiles.want(5120, 2880);
        assert_eq!(tiles.size(), Some((5120, 2880)));
        tiles
            .blit(placed(0, 0, 1, 1), &[0, 0, 0])
            .expect("a 5K desktop is tiles like any other");
        assert_eq!((tiles.cols, tiles.rows), (80, 45));
    }

    /// The palette is at most 256 colours, each pixel its index.
    #[test]
    fn a_palette_holds_up_to_256_colours() {
        let colours: Vec<u8> = (0..=255u8).flat_map(|i| [i, 255 - i, i / 2]).collect();
        let (held, indices) = palette(std::iter::once(colours.as_slice())).expect("256 colours");
        assert_eq!(held, colours);
        assert_eq!(indices, (0..=255u8).collect::<Vec<_>>());
        let more: Vec<u8> = [colours.as_slice(), &[1, 1, 1]].concat();
        assert!(palette(std::iter::once(more.as_slice())).is_none());
    }
}
