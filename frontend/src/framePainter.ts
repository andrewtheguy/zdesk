import type { Avc444View } from "./avc444View.ts";
import {
  createRelaySink,
  createRelaySource,
  openRelayPort,
  type RelayPort,
  type RelaySink,
  type RelaySource,
} from "./displayRelay.ts";
import {
  type ComposedRun,
  type EgfxCompositor,
  type EgfxFactory,
  GPU_FIELDS,
  type GpuArea,
  type H264Unit,
  loadEgfx,
  loadTilesDecoder,
  type RunPlan,
  type TilesDecoder,
} from "./egfxCompositor.ts";
import type { GraphicsPicture, PicturePart } from "./egfxPicture.ts";
import { createEgfxVideo, drawnAsCoded, type EgfxVideo } from "./egfxVideo.ts";
import { t } from "./i18n/index.ts";
import type { PlanesPicture } from "./planesPicture.ts";
import {
  type AvcView,
  type BatchRecord,
  CACHE_SLOTS,
  CACHE_TILE,
  type CacheMsg,
  type CopyMsg,
  decodeBatchFrame,
  type GraphicsMsg,
  type RegionMsg,
  type StandardMsg,
  stripRows,
  type TileMsg,
  type VideoMsg,
} from "./protocol.ts";
import { reconnect } from "./reconnect.ts";
import { createRegionStreams, type RegionStreams } from "./regionStreams.ts";
import { type DecodedPicture, isSoftwarePlanes } from "./softwareDecoder.ts";
import type { PageDecoding } from "./softwareSupport.ts";
import {
  loadStandard,
  type StandardFactory,
  type StandardPicture,
} from "./standardPicture.ts";
import {
  createDesktopVideo,
  type DesktopVideo,
  type VideoFormat,
} from "./videoDecoder.ts";
import type { PlanesView } from "./wlsharePlanes.ts";

// The browser SPA's batch draw loop: each batch's records — access units, runs
// of an RDP host's graphics pipeline, a Mac's own rectangles, tiles and the
// moving regions of wlshare's (regionStreams.ts) — decoded or composed in wire
// order and drawn onto the canvas. The decoder lives here rather than beside
// each caller: it belongs to exactly one attachment, and `clear` is the one
// place that ends it.

// What a pipeline this page could not compose points to, in `video.composeFailed`:
// the target's other way of drawing it, which no page composes. Every target with
// the pipeline offers it, greyed with the reason in a browser whose decoder cannot
// take it.

// The destination's 2D context. A union rather than the element's alone because
// the painter runs inside the paint worker, drawing through an `OffscreenCanvas` —
// the element context remains for the unit tests, which drive the painter directly.
export type PaintContext =
  | CanvasRenderingContext2D
  | OffscreenCanvasRenderingContext2D;

export interface FramePainter {
  /**
   * Decode one binary batch frame and paint it, in wire order. Malformed framing
   * drops the batch, which cuts the stream's chain, so it also asks for a keyframe.
   */
  draw(frame: ArrayBuffer): Promise<void>;
  /**
   * Drop the decoder. The next attachment's stream starts again from a keyframe.
   */
  clear(): void;
  /**
   * Adopt a `videoFormat`: the exact string to configure the decoder with. Always
   * arrives before the stream's first access unit.
   *
   * Held here rather than passed with each unit because it is announced once and used
   * by every unit after it. A runtime that fails here says so through `onVideoError`
   * exactly as a failing decode does.
   */
  setVideoFormat(format: VideoFormat): void;
  /**
   * Adopt a `graphicsStart`: an RDP host's graphics pipeline begins, from nothing,
   * and the GRAPHICS records after it are the picture. Whatever decoder or
   * compositor stood before is done with.
   */
  startGraphics(): void;
  /**
   * Adopt a `standardStart`: a Mac's own picture begins, from nothing, in
   * `quality`, and the STANDARD records after it are the picture, decoded here
   * and painted on the desktop's canvas. Whatever decoder or compositor stood
   * before is done with.
   */
  startStandard(): void;
  /**
   * Adopt a `tilesStart`: the picture is tiles from here, the gateway's or
   * wlshare's, the TILE records after it each an image drawn on the desktop's
   * canvas where it says. Whatever decoder or compositor stood before is done
   * with, every moving region's of the tiles before it included.
   */
  startTiles(): void;
  /**
   * Adopt a `regionFormat`: build the decoder of wlshare's moving region
   * `stream`, whose REGION records follow, each drawn in its place among the
   * tiles. Dropped where the picture is no tiles.
   */
  setRegionFormat(stream: number, format: VideoFormat): void;
  /**
   * Adopt a `regionEnd`: moving region `stream` has stopped, and what it last
   * drew stays on the canvas.
   */
  endRegion(stream: number): void;
  /**
   * Adopt a `graphicsView` on the page that composes the pipeline: the part of
   * its picture this display is, shown from now, by this pipeline and the next.
   */
  setGraphicsView(part: PicturePart): void;
  /**
   * Adopt a `graphicsView` in a tab showing display `display` of its own: the
   * part of the session page's picture the tab is painted from
   * (displayRelay.ts). The tab composes nothing.
   */
  mirrorGraphics(display: number, part: PicturePart): void;
  /**
   * The desktop's canvas was replaced at this size and filled black. A pipeline's
   * picture is shown over that canvas, so its canvas is blanked with it, and what
   * it holds is kept for the `graphicsView` that follows: over a span, the resize
   * is the picker's switch between displays. A software decoder's is no
   * longer shown, until the stream's next picture.
   */
  blank(w: number, h: number): void;
}

/**
 * The rectangles a run changed in the picture, `x, y, width, height` each: those
 * it painted, then those the GPU drew from the pictures shown there.
 */
function withGpu(run: ComposedRun): Uint32Array {
  if (run.gpu.length === 0) {
    return run.painted;
  }
  const rects = Array.from(run.painted);
  for (let i = 0; i + GPU_FIELDS <= run.gpu.length; i += GPU_FIELDS) {
    rects.push(run.gpu[i + 1], run.gpu[i + 2], run.gpu[i + 3], run.gpu[i + 4]);
  }
  return Uint32Array.from(rects);
}

// A lossless tile's `R, G, B, A` rows, out of its batch's, by the decoder given.
type LosslessOf = (decoder: TilesDecoder, record: TileMsg) => Uint8Array;

// A tile the module decodes rather than the browser: one of wlshare's progressive
// tiles, or one of its lossless ones, a planar bitmap in its still stream or a
// median predictor's residuals framed alone.
const isLosslessTile = (
  record: TileMsg,
): record is TileMsg & { format: "still" | "median" } =>
  record.format === "still" || record.format === "median";
const isModuleTile = (record: TileMsg) =>
  record.format === "progressive" || isLosslessTile(record);

export function createFramePainter(options: {
  /**
   * The destination, read per batch rather than captured, so a resize that
   * replaces the 2D context does not need the painter rebuilt.
   */
  context: () => PaintContext | null;
  /**
   * Why this client is showing nothing, or null once it is showing something. This
   * cannot be swallowed: the stream is all a target sends, so the alternative to
   * saying it is a desktop that never paints and never explains itself.
   */
  onVideoError: (reason: string | null) => void;
  /**
   * The stream's chain has been cut — its decoder went quiet, or it failed and was
   * thrown away — so the desktop cannot paint again until a keyframe only the gateway
   * can send. Separate from `onVideoError` because it asks for something rather than
   * saying something: it is the recovery, where the banner is the report, and the two
   * are answered in different places.
   */
  onVideoNeedsKeyframe: (reason: string) => void;
  /**
   * Where compositors come from: the WebAssembly module, loaded once. Injectable
   * for a test, which has the module's bytes and nothing to fetch them from.
   */
  loadCompositor?: () => Promise<EgfxFactory>;
  /**
   * Where a Mac's own pictures come from: their WebAssembly module, loaded
   * once. Injectable for a test, as the compositor's is.
   */
  loadStandard?: () => Promise<StandardFactory>;
  /**
   * Where wlshare's progressive and lossless tiles are decoded: the compositor's
   * module, loaded on the first one. Injectable for a test, as the compositor's
   * is.
   */
  loadTiles?: () => Promise<TilesDecoder>;
  /**
   * Where a pipeline's picture comes from: the WebGL canvas the page shows it on
   * (egfxPicture.ts). A painter given none composes no pipeline.
   */
  makePicture?: () => GraphicsPicture;
  /**
   * The channel the second display's picture crosses the browser on
   * (displayRelay.ts), opened by the page that composes it and by the tab that
   * shows it. Injectable for a test, which has no BroadcastChannel to open.
   */
  makeRelay?: () => RelayPort;
  /**
   * ALPHA: what decodes the H.264 a pipeline may carry (egfxVideo.ts): the
   * browser's `VideoDecoder`, a stream for each surface. Injectable for a test,
   * which has no decoder.
   */
  makeGraphicsVideo?: () => EgfxVideo;
  /**
   * Where a software decoder's pictures are drawn, the same canvas
   * (planesPicture.ts). A painter given none presents none.
   */
  makePlanesPicture?: () => PlanesPicture;
  /**
   * Where wlshare's video at 4:4:4 in three planes is put together, the same
   * canvas (wlsharePlanes.ts). A painter given none shows none.
   */
  makePlanesView?: () => PlanesView;
  /**
   * Where an RDP host's AVC444v2 views are put back together, the same canvas
   * (avc444View.ts). A painter given none shows the luma views alone, at 4:2:0.
   */
  makeAvc444View?: () => Avc444View;
  /**
   * Whether that canvas holds what the page should be showing: true once a
   * pipeline has drawn its first run or the software decoder a picture, false
   * when the desktop's own canvas is the picture again. It lies over the
   * desktop's, and only the page can show or hide it.
   */
  onGraphicsShown?: (shown: boolean) => void;
  /** How this page decodes (see `createDesktopVideo`). */
  decoding?: PageDecoding;
  /** How long a region's decoder outlives its stream (regionStreams.ts): injectable for a test. */
  regionRetireMs?: number;
  /**
   * Where the cache of wlshare's tiles is kept: the 2D context of a canvas
   * `CACHE_TILE` × `CACHE_SLOTS` pixels square, 64 MiB, made on the first tile
   * stored. Injectable for a test, which has no OffscreenCanvas.
   */
  makeCache?: () => PaintContext | null;
}): FramePainter {
  // Which attachment the decoder belongs to. `clear()` is the attachment boundary and
  // is not queued behind draws — an eviction closes the socket from under whatever
  // batch is mid-decode — so a draw that outlives the generation it started in must
  // not paint onto the next one.
  let generation = 0;

  // The decoder, built on the first announcement or unit.
  let video: DesktopVideo | null = null;

  // The pipeline being composed, from its `graphicsStart`. `compositor` and
  // `picture` are null until the module has loaded, and for good once `broken`: a
  // compositor that refused a command no longer holds what the host believes its
  // client does, and nothing composed from it afterwards could be trusted.
  interface Pipeline {
    compositor: EgfxCompositor | null;
    picture: GraphicsPicture | null;
    /** Its H.264 decoders, made by the first access unit it carries. */
    video: EgfxVideo | null;
    /** Whether the page has been told to show the picture. */
    shown: boolean;
    broken: boolean;
    ready: Promise<void>;
  }
  let pipeline: Pipeline | null = null;
  const loadCompositor = options.loadCompositor ?? (() => loadEgfx());
  const makeGraphicsVideo = options.makeGraphicsVideo ?? createEgfxVideo;
  const makePicture =
    options.makePicture ??
    (() => {
      throw new Error("the page gave no canvas for the pipeline's picture");
    });
  const makeRelay = options.makeRelay ?? openRelayPort;

  // A Mac's own picture, from its `standardStart`: `picture` is null until
  // the module has loaded, and for good once `broken`, as a pipeline's
  // compositor is: a rectangle it could not draw, or one it was never given,
  // leaves a framebuffer the Mac's next rectangles are not drawn against.
  interface Standard {
    picture: StandardPicture | null;
    broken: boolean;
    ready: Promise<void>;
  }
  let standard: Standard | null = null;
  const loadStandardPicture = options.loadStandard ?? (() => loadStandard());
  // Whether the picture is tiles, from its `tilesStart`: a tile is drawn only
  // then, so one of a picture since replaced is not.
  let tiles = false;
  // The moving regions of wlshare's tiles, from the same `tilesStart`, which
  // ends the ones before: a decoder for each, built by its `regionFormat`.
  let regions: RegionStreams | null = null;

  const releaseRegions = () => {
    regions?.close();
    regions = null;
  };

  // The decoder of wlshare's progressive and lossless tiles, from the first one:
  // what it holds of each progressive tile is what wlshare's next block of that
  // tile is coded against, so it lives as long as the tiles do, and a
  // `tilesStart`, whose picture wlshare sends whole again, starts it over. A tile
  // that did not decode, or a batch dropped with tiles in it, leaves it holding
  // what wlshare's next blocks are not coded against: it is given back, and no
  // tile is decoded until the next `tilesStart`, which the whole picture asked
  // for brings. A lossless tile depends on nothing, but one that did not decode
  // is a picture short of it all the same.
  const loadTiles = options.loadTiles ?? (() => loadTilesDecoder());
  let tileDecoder: Promise<TilesDecoder> | null = null;
  let tileDecoderBroken = false;

  const releaseTileDecoder = () => {
    // One that never loaded holds nothing.
    tileDecoder?.then((decoder) => decoder.close()).catch(() => {});
    tileDecoder = null;
  };

  const breakTileDecoder = () => {
    releaseTileDecoder();
    tileDecoderBroken = true;
  };

  // The cache of wlshare's tiles: `CACHE_SLOTS` tiles in a grid `CACHE_SIDE` wide
  // on one canvas, each slot's place its number along the grid, and which slots
  // hold a tile. wlshare keeps the record of it, through every picture that
  // starts over, so a `tilesStart` leaves the slots as they are, to be drawn
  // from again; the attachment's end lets the canvas go, and the gateway tells
  // wlshare the cache is empty with the repaint the next attachment is given.
  const CACHE_SIDE = Math.ceil(Math.sqrt(CACHE_SLOTS));
  const makeCache =
    options.makeCache ??
    (() =>
      new OffscreenCanvas(
        CACHE_SIDE * CACHE_TILE,
        CACHE_SIDE * CACHE_TILE,
      ).getContext("2d"));
  let cache: PaintContext | null = null;
  const cacheHeld = new Uint8Array(CACHE_SLOTS);

  const releaseCache = () => {
    cache = null;
    cacheHeld.fill(0);
  };

  // The desktop's size in pixels, from the last resize: what a Mac's own
  // picture's framebuffer is, the resize coming ahead of the picture's start.
  let framebuffer: { w: number; h: number } | null = null;

  // The part of the picture this page's display is, from the gateway's last word:
  // the whole of it until told, which is every pipeline the host draws over one
  // display. Kept across pipelines, since the host's layout is not theirs.
  let graphicsPart: PicturePart | null = null;
  // The second display's end of displayRelay.ts on the page that composes: made
  // with the first pipeline, told what every run paints, and kept for the page's
  // life — the tab may open before a pipeline or outlive one.
  let source: RelaySource | null = null;
  // The other end, in a tab showing a display of its own: its picture, and
  // whether the page has been told to show it.
  interface Mirror {
    sink: RelaySink;
    picture: GraphicsPicture;
    shown: boolean;
  }
  let mirror: Mirror | null = null;

  // A pipeline's compositor, given back; it composes nothing more. Its picture
  // stays where it is, showing what was last drawn.
  const stop = (done: Pipeline) => {
    done.broken = true;
    // Settles the unit a run is waiting on, which is what lets a run that this
    // ended in mid-decode come back and find it ended.
    done.video?.close();
    done.video = null;
    done.compositor?.close();
    done.compositor = null;
  };

  // Whatever a pipeline holds, given back, and its picture no longer shown.
  const finish = (done: Pipeline) => {
    stop(done);
    done.picture?.close();
    done.picture = null;
    if (done.shown) {
      done.shown = false;
      options.onGraphicsShown?.(false);
    }
  };

  const releasePipeline = () => {
    if (pipeline) {
      finish(pipeline);
    }
    pipeline = null;
    source?.reset();
  };

  const releaseStandard = () => {
    if (standard) {
      standard.broken = true;
      standard.picture?.close();
      standard.picture = null;
    }
    standard = null;
  };

  // A tab's mirror, given back, and its picture no longer shown.
  const releaseMirror = () => {
    if (!mirror) {
      return;
    }
    const done = mirror;
    mirror = null;
    done.sink.close();
    done.picture.close();
    if (done.shown) {
      options.onGraphicsShown?.(false);
    }
  };

  const describe = (error: unknown) =>
    error instanceof Error ? error.message : String(error);

  // A software decoder's picture, made by the first one it decodes. A stream it
  // decodes gives way to a picture the browser's decoder takes, or to the
  // gateway's tiles, painted on the desktop's own canvas, so `shown` goes both
  // ways in a session.
  // `broken` once the GPU would not take a picture: said once, and the pictures
  // after it are dropped, since nothing sent again would be taken either.
  const planar: {
    picture: PlanesPicture | null;
    shown: boolean;
    broken: boolean;
  } = { picture: null, shown: false, broken: false };

  const hidePlanes = () => {
    if (planar.shown) {
      planar.shown = false;
      options.onGraphicsShown?.(false);
    }
  };

  const releasePlanes = () => {
    hidePlanes();
    closePlanar();
    closePlanesView();
    avc444.picture?.close();
    avc444.picture = null;
    avc444.held?.close();
    avc444.held = null;
    avc444.on = false;
    avc444.broken = false;
  };

  // wlshare's video at 4:4:4 in three planes: the picture they are put together
  // in, on the canvas over the desktop's, made by the first plane decoded, and
  // `broken` as a software decoder's picture is. Y is decoded by the desktop's
  // decoder, and U and V each by one of their own (`planeVideo`), built by their
  // first unit with the format the stream was announced with.
  const planesView: { picture: PlanesView | null; broken: boolean } = {
    picture: null,
    broken: false,
  };

  // A picture on the WebGL canvas closed, which leaves the context as the next
  // picture made on it expects to find it.
  const closePlanar = () => {
    planar.picture?.close();
    planar.picture = null;
    planar.broken = false;
  };
  const closePlanesView = () => {
    planesView.picture?.close();
    planesView.picture = null;
    planesView.broken = false;
  };

  // An RDP host's H.264 full screen at 4:4:4: its luma and chroma views, each a
  // picture of the desktop's one stream, put back together on the canvas over
  // the desktop's from a stream's first chroma view on (`on`), made then. Until
  // then a luma view is painted as any picture is, and the latest is `held`, a
  // copy of the decoder's picture, as the one the first chroma view is put
  // together with. Where they cannot be put together (`broken`), the luma views
  // are painted alone, at 4:2:0, which they are as pictures of their own once
  // the decoder has had every unit.
  const avc444: {
    picture: Avc444View | null;
    held: VideoFrame | null;
    on: boolean;
    broken: boolean;
  } = { picture: null, held: null, on: false, broken: false };
  let chroma: DesktopVideo[] = [];
  let announced: VideoFormat | null = null;

  // What is on screen about video, and whether a painted frame may take it down.
  //
  // A decoder giving up is answered by a painted frame: what the banner says is that
  // this client is showing nothing, so a frame is it ceasing to be true. A refusal is
  // not: the browser will not take that configuration, and nothing painted under it
  // says otherwise — the banner stays until the attachment ends or the gateway
  // announces a different configuration. That can happen: the announced level
  // follows the desktop's size, so a browser that refused a large picture may take
  // the smaller one a resize brings, and then its first painted frame is the answer.
  let videoComplained = false;
  // The configuration that was refused, or null.
  let refused: string | null = null;

  const complainAboutVideo = (
    reason: string,
    recoverable: boolean,
    decode: string,
  ) => {
    if (refused !== null && recoverable) {
      // The standing fact is the more useful sentence and it is already up.
      return;
    }
    if (!recoverable) {
      refused = decode;
    }
    videoComplained = recoverable;
    options.onVideoError(reason);
  };

  const releaseVideo = () => {
    tiles = false;
    releaseRegions();
    releasePipeline();
    releaseStandard();
    releaseMirror();
    releasePlanes();
    releaseStrips();
    video?.close();
    video = null;
    for (const decoder of chroma) {
      decoder.close();
    }
    chroma = [];
    announced = null;
    videoComplained = false;
    refused = null;
    // Retracted, and not merely forgotten. This is the attachment boundary: the
    // decoder that said it is gone, the next attachment may be a different target
    // through a different origin, and the page clears its own copy on the way back to
    // the picker only — a reattach would otherwise inherit the sentence.
    options.onVideoError(null);
  };

  const desktopVideo = (): DesktopVideo => {
    if (video) {
      return video;
    }
    // Rebuilding a failed decoder is not this client's decision: the stream begins
    // again when the gateway sends a keyframe, which a repaint or a resize does.
    video = createDesktopVideo(
      {
        onError: complainAboutVideo,
        onNeedsKeyframe: (reason) => options.onVideoNeedsKeyframe(reason),
      },
      undefined,
      options.decoding,
    );
    videoComplained = false;
    options.onVideoError(null);
    return video;
  };

  // The decoder of plane `index` of wlshare's video in three planes: Y's is the
  // desktop's, and U's and V's are their own, each a stream of its own as wlshare
  // codes it.
  const planeVideo = (index: number): DesktopVideo => {
    if (index === 0) {
      return desktopVideo();
    }
    let decoder = chroma[index - 1];
    if (!decoder) {
      decoder = createDesktopVideo(
        {
          onError: complainAboutVideo,
          onNeedsKeyframe: (reason) => options.onVideoNeedsKeyframe(reason),
        },
        undefined,
        options.decoding,
      );
      if (announced) {
        decoder.setFormat(announced);
      }
      chroma[index - 1] = decoder;
    }
    return decoder;
  };

  // The end of a pipeline this page can no longer follow. Its compositor holds what
  // the host believes its client does only while it has composed every command, so
  // one that refused a command or was never given one is not fed again; and nothing
  // is asked of the gateway, since a host answers a repaint out of the caches this
  // compositor no longer has. Said once: what follows is the same fact. The picture
  // is kept, as the desktop under the sentence, until the pipeline is replaced.
  const endPipeline = (broken: Pipeline, why: string) => {
    if (broken.broken) {
      return;
    }
    stop(broken);
    videoComplained = false;
    options.onVideoError(
      t("video.composeFailed", { why, reconnect: reconnect() }),
    );
  };

  // The end of a Mac's own picture this page can no longer follow, said once: a
  // rectangle that did not decode, or a batch that never arrived whole, leaves a
  // framebuffer the Mac's next rectangles are not drawn against, and no repaint
  // brings a running session back to it. What it last drew stays on the canvas.
  const endStandard = (broken: Standard, why: string) => {
    if (broken.broken) {
      return;
    }
    broken.broken = true;
    broken.picture?.close();
    broken.picture = null;
    videoComplained = false;
    options.onVideoError(
      t("video.standardFailed", { why, reconnect: reconnect() }),
    );
  };

  // One of a Mac's own rectangles, decoded onto the picture's framebuffer and
  // painted where it drew, when its turn comes. As a pipeline's run, it needs what
  // the rectangles before it left, so the module's load is waited for in place,
  // and one for a picture that has been replaced, broken or never started is
  // dropped.
  const paintStandard = async (record: StandardMsg, born: number) => {
    const current = standard;
    if (!current) {
      return;
    }
    await current.ready;
    const { picture } = current;
    if (generation !== born || current !== standard || !picture) {
      return;
    }
    let drew: boolean;
    try {
      drew = picture.decode(
        record.x,
        record.y,
        record.w,
        record.h,
        record.data,
      );
    } catch (error) {
      endStandard(current, describe(error));
      return;
    }
    const image = picture.image();
    const ctx = options.context();
    if (!drew || !image || !ctx || record.w === 0 || record.h === 0) {
      return;
    }
    ctx.putImageData(image, 0, 0, record.x, record.y, record.w, record.h);
  };

  // Every unit is part of one chain, so a dropped batch cuts it: the deltas after it
  // name a picture this decoder never made. Restarted rather than fed them, and a
  // keyframe asked for, exactly as a failed decoder is. A dropped batch of tiles
  // leaves the canvas without them, and the same ask brings the whole picture. A pipeline's dropped batch
  // is commands its
  // compositor never composed, which no repaint brings back, so it ends there.
  const dropMalformed = () => {
    if (pipeline) {
      endPipeline(pipeline, "a batch of its commands arrived malformed");
      return;
    }
    if (standard) {
      endStandard(standard, "a batch of its rectangles arrived malformed");
      return;
    }
    releaseStrips();
    video?.restart();
    for (const decoder of chroma) {
      decoder.restart();
    }
    regions?.restart();
    if (tiles) {
      breakTileDecoder();
    }
    options.onVideoNeedsKeyframe("a malformed batch was dropped");
  };

  // One unit's picture, handed to the compositor: left on the GPU, in `shown` until
  // the run is drawn, where the run's plan allows and the browser draws it as the
  // compositor would; supplied otherwise. False for a pipeline that has ended,
  // whose compositor is not to be touched.
  const handOver = async (
    current: Pipeline,
    compositor: EgfxCompositor,
    found: { unit: H264Unit; number: number },
    frame: VideoFrame,
    plan: RunPlan,
    shown: Map<number, VideoFrame>,
  ): Promise<boolean> => {
    if (current.broken) {
      frame.close();
      return false;
    }
    if (plan.gpu[found.number] && drawnAsCoded(frame)) {
      compositor.showOnGpu(found.number);
      shown.set(found.number, frame);
      return true;
    }
    try {
      await compositor.supply(found.number, found.unit.window, frame);
    } finally {
      frame.close();
    }
    return !current.broken;
  };

  // A run's H.264, where it has any, ahead of composing it: each access unit
  // through its surface's decoder in command order, and the picture handed to the
  // compositor, which paints it where the run's commands say or leaves it to the
  // GPU. Every wait is one the pipeline may end during, and an ended one's
  // compositor is not to be touched: false then, and the run is dropped.
  const decodeUnits = async (
    current: Pipeline,
    compositor: EgfxCompositor,
    commands: Uint8Array,
    plan: RunPlan,
    shown: Map<number, VideoFrame>,
  ): Promise<boolean> => {
    for (const found of compositor.scan(commands)) {
      if ("gone" in found) {
        current.video?.drop(found.gone);
        continue;
      }
      current.video ??= makeGraphicsVideo();
      const frame = await current.video.decode(
        found.unit,
        commands.subarray(found.unit.start, found.unit.end),
      );
      if (!(await handOver(current, compositor, found, frame, plan, shown))) {
        return false;
      }
    }
    return true;
  };

  // What the GPU shows of `areas`, read back into the compositor's framebuffer:
  // what a run reads of it, or all of it for a copy of the whole picture.
  const restoreFromGpu = (
    compositor: EgfxCompositor,
    picture: GraphicsPicture,
    areas: GpuArea[],
  ) => {
    for (const area of areas) {
      compositor.restore(
        area,
        picture.read(area.outputX, area.outputY, area.w, area.h),
      );
    }
  };

  // One run of the pipeline, composed and painted when its turn comes. Everything a
  // run needs is what the runs before it left, so nothing here starts early: the
  // module's load is waited for in place, and a run for a pipeline that has been
  // replaced, broken or never started is dropped.
  const compose = async (record: GraphicsMsg, born: number) => {
    const current = pipeline;
    if (!current) {
      return;
    }
    await current.ready;
    const { compositor, picture } = current;
    if (
      generation !== born ||
      current !== pipeline ||
      !compositor ||
      !picture
    ) {
      return;
    }
    let run: ReturnType<EgfxCompositor["compose"]>;
    const shown = new Map<number, VideoFrame>();
    try {
      // Unwrapped first and in its turn, whatever becomes of it after: the
      // messages after it are compressed against it.
      const commands = compositor.unwrap(record.data);
      const plan = compositor.plan(commands);
      restoreFromGpu(compositor, picture, plan.restore);
      if (!(await decodeUnits(current, compositor, commands, plan, shown))) {
        return;
      }
      run = compositor.compose(commands);
      picture.upload(run, shown);
    } catch (error) {
      endPipeline(current, describe(error));
      return;
    } finally {
      for (const frame of shown.values()) {
        frame.close();
      }
    }
    // And the tab's share of it, out of the same picture: what the GPU drew too.
    source?.painted({ ...run, painted: withGpu(run) });
    // Shown from its first drawn run, and not before: until then the picture's
    // canvas holds nothing of this pipeline's.
    if (!current.shown && run.width > 0 && run.height > 0) {
      current.shown = true;
      options.onGraphicsShown?.(true);
    }
  };

  // One tile's image, decoded by the browser off this thread as soon as its batch
  // lands: null for a record that is no tile, or a tile of no picture of tiles.
  const tileImage = (record: BatchRecord): Promise<ImageBitmap> | null => {
    if (record.kind !== "tile" || isModuleTile(record) || !tiles) {
      return null;
    }
    const type = `image/${record.format}`;

    return createImageBitmap(
      new Blob([record.data as Uint8Array<ArrayBuffer>], { type }),
      {
        colorSpaceConversion: "none",
        premultiplyAlpha: "none",
      },
    );
  };

  // One tile, drawn where it says when its turn comes. One that does not decode
  // leaves the canvas without it, and the gateway sends nothing of a tile twice
  // unasked, so the whole picture is asked for.
  const paintTile = async (
    record: TileMsg,
    pending: Promise<ImageBitmap> | null,
    born: number,
  ) => {
    if (!pending) {
      return;
    }
    let image: ImageBitmap;
    try {
      image = await pending;
    } catch (error) {
      if (generation === born && tiles) {
        options.onVideoNeedsKeyframe(
          `a tile did not decode: ${describe(error)}`,
        );
      }
      return;
    }
    try {
      const ctx = options.context();
      if (generation !== born || !tiles || !ctx) {
        return;
      }
      ctx.drawImage(image, record.x, record.y);
      // The desktop's own canvas is the picture again.
      hidePlanes();
      painted();
    } finally {
      image.close();
    }
  };

  // A batch's lossless tiles, decoded together in the turn of the first of them
  // to be drawn, so that the module decodes them side by side; each tile's `R,
  // G, B, A` rows then taken in its own turn. A decoding that throws is thrown at
  // the tile whose turn it was, which breaks the decoder, so none after it asks.
  const losslessOf = (records: readonly BatchRecord[]): LosslessOf => {
    const batch = records.filter(
      (record): record is TileMsg & { format: "still" | "median" } =>
        record.kind === "tile" && isLosslessTile(record),
    );
    let decoded: {
      decoder: TilesDecoder;
      rgba: Map<TileMsg, Uint8Array>;
    } | null = null;
    return (decoder, record) => {
      if (decoded?.decoder !== decoder) {
        const rgba = decoder.lossless(
          batch.map(({ format, w, h, data }) => ({
            kind: format,
            w,
            h,
            body: data,
          })),
        );
        decoded = {
          decoder,
          rgba: new Map(batch.map((tile, i) => [tile, rgba[i]])),
        };
      }
      const rgba = decoded.rgba.get(record);
      if (!rgba) {
        throw new Error("a lossless tile of no batch");
      }
      return rgba;
    };
  };

  // A tile of the module's, as `R, G, B, A` rows of its rectangle: a progressive
  // one against what the decoder holds of it, on a desktop the canvas's size, or
  // a lossless one, alone or in the still stream, with its batch's.
  const decodeModuleTile = (
    decoder: TilesDecoder,
    record: TileMsg,
    canvas: { width: number; height: number },
    lossless: LosslessOf,
  ): Uint8Array => {
    const { format, x, y, w, h, data } = record;
    switch (format) {
      case "still":
      case "median":
        return lossless(decoder, record);
      default:
        return decoder.progressive(
          canvas.width,
          canvas.height,
          x,
          y,
          w,
          h,
          data,
        );
    }
  };

  // `R, G, B, A` rows put on the canvas at a rectangle.
  const putRgba = (
    ctx: PaintContext,
    rgba: Uint8Array,
    { x, y, w, h }: TileMsg,
  ) =>
    ctx.putImageData(
      new ImageData(
        new Uint8ClampedArray(
          rgba.buffer as ArrayBuffer,
          rgba.byteOffset,
          rgba.byteLength,
        ),
        w,
        h,
      ),
      x,
      y,
    );

  // A tile of the module's that did not decode, or whose decoder did not load:
  // the decoder is broken and the whole picture asked for, once.
  const moduleTileFailed = (record: TileMsg, born: number, error: unknown) => {
    if (generation !== born || !tiles || tileDecoderBroken) {
      return;
    }
    breakTileDecoder();
    const kind = record.format === "progressive" ? "progressive" : "lossless";
    options.onVideoNeedsKeyframe(
      `a ${kind} tile did not decode: ${describe(error)}`,
    );
  };

  // One of wlshare's progressive tiles, decoded in its turn against what the
  // decoder holds of the tile, or one of its lossless tiles, a planar bitmap or a
  // median predictor's residuals decoded with the rest of its batch's, and put
  // where it says. One that does
  // not decode, or a decoder that does not load, leaves the canvas without it,
  // so the whole picture is asked for, as for a tile that does not decode, and
  // the decoder is broken until that picture starts.
  const paintModuleTile = async (
    record: TileMsg,
    born: number,
    lossless: LosslessOf,
  ) => {
    if (!tiles || tileDecoderBroken) {
      return;
    }
    tileDecoder ??= loadTiles();
    const loading = tileDecoder;
    try {
      const decoder = await loading;
      const ctx = options.context();
      // A decoder broken or started over while it loaded was given back.
      if (generation !== born || !tiles || !ctx || tileDecoder !== loading) {
        return;
      }
      putRgba(
        ctx,
        decodeModuleTile(decoder, record, ctx.canvas, lossless),
        record,
      );
    } catch (error) {
      moduleTileFailed(record, born, error);
      return;
    }
    // The desktop's own canvas is the picture again.
    hidePlanes();
    painted();
  };

  // What the canvas holds elsewhere, drawn in its turn: a scroll, or a window moved,
  // in wlshare's tiles. A canvas drawn onto itself reads its source whole first, so
  // a source the rectangle overlaps is drawn as it was.
  const paintCopy = (record: CopyMsg, born: number) => {
    const ctx = options.context();
    if (generation !== born || !tiles || !ctx) {
      return;
    }
    const { sx, sy, x, y, w, h } = record;
    ctx.drawImage(ctx.canvas, sx, sy, w, h, x, y, w, h);
    // The desktop's own canvas is the picture again.
    hidePlanes();
    painted();
  };

  // A tile kept in the cache, from the canvas as the records before it left it, or
  // drawn from it in its turn, in wlshare's tiles. A draw from a slot nothing was
  // stored in is a gateway and a page that disagree about the cache, which no
  // later record mends: the batch is dropped as a malformed one is.
  const paintCache = (record: CacheMsg, born: number) => {
    const ctx = options.context();
    if (generation !== born || !tiles || !ctx) {
      return;
    }
    const { slot, x, y } = record;
    const sx = (slot % CACHE_SIDE) * CACHE_TILE;
    const sy = Math.floor(slot / CACHE_SIDE) * CACHE_TILE;
    if (record.store) {
      cache ??= makeCache();
      if (!cache) {
        return;
      }
      cache.drawImage(
        ctx.canvas,
        x,
        y,
        CACHE_TILE,
        CACHE_TILE,
        sx,
        sy,
        CACHE_TILE,
        CACHE_TILE,
      );
      cacheHeld[slot] = 1;
      return;
    }
    if (!cache || !cacheHeld[slot]) {
      dropMalformed();
      return;
    }
    ctx.drawImage(
      cache.canvas,
      sx,
      sy,
      CACHE_TILE,
      CACHE_TILE,
      x,
      y,
      CACHE_TILE,
      CACHE_TILE,
    );
    // The desktop's own canvas is the picture again.
    hidePlanes();
    painted();
  };

  // One unit's picture. Null when there is nothing to draw — a decoder that dropped
  // the unit has said so itself. A run of the pipeline has no picture of its own: it
  // is composed in its turn. A region's unit with no picture of tiles is of one that
  // has ended, and is dropped.
  const decode = (record: BatchRecord): Promise<DecodedPicture | null> => {
    if (record.kind === "region") {
      return regions ? regions.decode(record) : Promise.resolve(null);
    }
    if (record.kind !== "video") {
      return Promise.resolve(null);
    }
    if (record.plane) {
      return planeVideo(record.plane.index).decode(
        { w: record.w, h: record.h },
        record.data,
        record.keyframe,
      );
    }
    return desktopVideo().decode(
      { w: record.w, h: record.h },
      record.data,
      record.keyframe,
      record.strip,
    );
  };

  // One plane's picture of wlshare's video in three planes, placed in the picture
  // the planes are put together in, which is drawn where the unit ends its frame:
  // a plane that is not its frame's last is placed and not drawn, as one that
  // would show the desktop between two frames. The GPU refusing it is said, and
  // ends the showing, as a software decoder's picture does.
  const showPlane = (record: VideoMsg, image: DecodedPicture) => {
    // Every plane is H.264, which the browser's own decoder takes.
    try {
      if (!isSoftwarePlanes(image)) {
        presentPlane(record, image);
      }
    } finally {
      image.close();
    }
  };

  const presentPlane = (record: VideoMsg, frame: VideoFrame) => {
    const plane = record.plane;
    if (!plane || planesView.broken || !options.makePlanesView) {
      return;
    }
    try {
      if (!planesView.picture) {
        // The canvas's one WebGL context holds one picture's program and
        // textures at a time: a software decoder's of the stream before, of
        // wlshare's HEVC at 4:4:4, goes before this one is made.
        closePlanar();
        planesView.picture = options.makePlanesView();
      }
      planesView.picture.place(plane.index, frame, record.keyframe);
      if (!plane.ends || !planesView.picture.draw(record.w, record.h)) {
        return;
      }
    } catch (error) {
      hidePlanes();
      planesView.picture?.close();
      planesView.picture = null;
      planesView.broken = true;
      videoComplained = false;
      options.onVideoError(
        t("video.presentFailed", {
          why: describe(error),
          reconnect: reconnect(),
        }),
      );
      return;
    }
    if (!planar.shown) {
      planar.shown = true;
      options.onGraphicsShown?.(true);
    }
    painted();
  };

  // One of a software decoder's pictures, placed in the picture on the canvas
  // over the desktop's, which is drawn where the unit ends its frame: true when
  // it was drawn. A strip that is not its frame's last is placed and not drawn,
  // as one that would show the desktop between two frames. False too when the
  // GPU would not take it, which is said and ends the presenting.
  const presentPlanes = (
    planes: Parameters<PlanesPicture["place"]>[0],
    record: VideoMsg,
  ): boolean => {
    if (planar.broken || !options.makePlanesPicture) {
      return false;
    }
    try {
      if (!planar.picture) {
        // As in `presentPlane`: three planes' picture of the stream before goes
        // before this one is made on the same WebGL context.
        closePlanesView();
        planar.picture = options.makePlanesPicture();
      }
      planar.picture.place(planes);
      if (record.strip && !record.strip.ends) {
        return false;
      }
      if (!planar.picture.draw(record.w, record.h)) {
        return false;
      }
    } catch (error) {
      hidePlanes();
      planar.picture?.close();
      planar.picture = null;
      planar.broken = true;
      videoComplained = false;
      options.onVideoError(
        t("video.presentFailed", {
          why: describe(error),
          reconnect: reconnect(),
        }),
      );
      return false;
    }
    if (!planar.shown) {
      planar.shown = true;
      options.onGraphicsShown?.(true);
    }
    return true;
  };

  // The strips the browser's decoder has decoded of the frame still arriving, a
  // `VideoFrame` each, with the desktop they are strips of. A `VideoDecoder`
  // outputs each strip as a picture of its own, so the page places them, and all
  // at the frame's last strip: one drawn as it decoded would show the desktop
  // between two frames. The software decoder's strips are placed in its picture
  // as they decode (`presentPlanes`), and none of them come here.
  let strips: { frame: VideoFrame; index: number; w: number; h: number }[] = [];

  const releaseStrips = () => {
    for (const strip of strips) {
      strip.frame.close();
    }
    strips = [];
  };

  // The browser's decoder's pictures onto the desktop's canvas, each whole and at
  // its own size with its top row at `top`, under a clip of the desktop's w×h. A
  // picture can run past the desktop: a display's last strip runs past its last
  // row, holding nothing of the picture there. The clip is what cuts it, and not
  // a source rectangle, which WebKit's canvas does not read of a `VideoFrame`:
  // it draws the frame whole into the destination, so a last strip cut that way
  // came squeezed, with the rows past the display at the bottom of it.
  const place = (
    pictures: Iterable<{ image: CanvasImageSource; top: number }>,
    w: number,
    h: number,
  ) => {
    const context = options.context();
    if (!context) {
      return;
    }
    context.save();
    try {
      context.beginPath();
      context.rect(0, 0, w, h);
      context.clip();
      for (const { image, top } of pictures) {
        context.drawImage(image, 0, top);
      }
    } finally {
      context.restore();
    }
  };

  // The frame `record` is the last strip of, onto the desktop's canvas: every
  // strip held of a desktop of the record's size, each a strip's rows below the
  // one before. A strip of a desktop of another size is of a stream since
  // replaced, and is dropped.
  const paintStrips = (record: VideoMsg) => {
    const { w, h } = record;
    const pitch = stripRows(h);
    const pictures = strips
      .filter((strip) => strip.w === w && strip.h === h)
      .map((strip) => ({ image: strip.frame, top: strip.index * pitch }))
      .filter(({ top }) => top < h);
    try {
      place(pictures, w, h);
    } finally {
      // Whatever became of the drawing: a frame held is decoder memory.
      releaseStrips();
    }
    if (pictures.length > 0) {
      // The desktop's own canvas is the picture again.
      hidePlanes();
      painted();
    }
  };

  const paint = (record: VideoMsg, image: DecodedPicture) => {
    if (isSoftwarePlanes(image)) {
      if (!presentPlanes(image, record)) {
        return;
      }
    } else {
      place([{ image, top: 0 }], record.w, record.h);
      // The desktop's own canvas is the picture again.
      hidePlanes();
    }
    painted();
  };

  // A picture was painted, on the desktop's own canvas or the one over it.
  const painted = () => {
    if (videoComplained) {
      // Video is painting again, so whatever was said about it has stopped being
      // true. Said here rather than on a timer or behind a dismiss button: the
      // banner is a statement about the present, and this is the moment the
      // present changed.
      videoComplained = false;
      options.onVideoError(null);
    }
  };

  // One region's picture, drawn in its turn on the desktop's own canvas, where
  // the tiles are: null where its decoder gave none.
  const showRegion = (
    record: RegionMsg,
    image: DecodedPicture | null,
    born: number,
  ) => {
    if (!image) {
      return;
    }
    const context = options.context();
    if (generation !== born || !regions || !context) {
      // Of an attachment or a picture that has ended, or with nowhere to go.
      image.close();
      return;
    }
    if (regions.draw(context, record, image)) {
      // The desktop's own canvas is the picture again.
      hidePlanes();
      painted();
    }
  };

  // A format announced, of the desktop's stream or a region's, said of a refusal.
  const announce = (format: VideoFormat) => {
    if (refused !== null && format.decode !== refused) {
      // Not the configuration that was refused, so the refusal no longer stands —
      // but the banner stays until a frame paints, as any other complaint's does.
      refused = null;
      videoComplained = true;
    }
  };

  // A unit its decoder gave no picture for. Of a strip, the browser's decoder
  // gone, whose strips held are of a frame it will not finish; of a plane, one
  // the other planes drawn with its last picture would not match, until a
  // keyframe of all three.
  const noPicture = (record: VideoMsg) => {
    releaseStrips();
    if (record.plane) {
      planesView.picture?.forget();
    }
  };

  // The views put back together from a stream's first chroma view: the picture
  // made, and the luma view held for it placed first, as the picture there.
  const startAvc444 = async (picture: Avc444View) => {
    avc444.on = true;
    avc444.picture = picture;
    const held = avc444.held;
    avc444.held = null;
    if (!held) {
      return;
    }
    try {
      await picture.place(held, {
        chroma: false,
        rects: [[0, 0, held.displayWidth, held.displayHeight]],
      });
    } finally {
      held.close();
    }
  };

  // One view placed in `picture`, the one the views are put back together in,
  // and the picture drawn where `last`: throws where the browser will not. One
  // the attachment ended or replaced while it waited is left there.
  const combineAvc444 = async (
    picture: Avc444View,
    record: VideoMsg,
    image: VideoFrame,
    view: AvcView,
    last: boolean,
  ) => {
    if (!avc444.on) {
      await startAvc444(picture);
    }
    if (avc444.picture !== picture) {
      return;
    }
    await picture.place(image, view);
    if (
      avc444.picture !== picture ||
      !last ||
      !picture.draw(record.w, record.h)
    ) {
      return;
    }
    if (!planar.shown) {
      planar.shown = true;
      options.onGraphicsShown?.(true);
    }
    painted();
  };

  // The views of `picture`, or of none where it could not be made, could not
  // be put back together: said once in the console, and the luma views are painted alone from then on. A picture the
  // attachment ended or replaced meanwhile was given back by what ended it.
  const breakAvc444 = (picture: Avc444View | null, error: unknown) => {
    if (picture && avc444.picture !== picture) {
      return;
    }
    picture?.close();
    avc444.picture = null;
    avc444.broken = true;
    console.warn(
      `zdesk: the host's 4:4:4 picture is shown at 4:2:0, as its views could not be put back together: ${describe(error)}`,
    );
    // The desktop's own canvas is the picture again, from the next luma view.
    hidePlanes();
  };

  // One view of an RDP host's AVC444v2 picture, put back together with the
  // others where its stream has sent a chroma view, and drawn where `last`, the
  // batch's last unit, ends the host's frame: true where it was taken here, and
  // false where the views are not put together, for a luma view to be painted
  // as any picture. Where they cannot be, that is said once in the console, and
  // the luma views are painted from then on.
  const showAvc444 = async (
    record: VideoMsg,
    image: VideoFrame,
    view: AvcView,
    last: boolean,
  ): Promise<boolean> => {
    const make = avc444.broken ? undefined : options.makeAvc444View;
    if (!avc444.on && !view.chroma) {
      avc444.held?.close();
      avc444.held = make ? image.clone() : null;
      return false;
    }
    if (!make) {
      // A chroma view, which is no picture to show alone; or a luma view, once
      // the views were put together, which is.
      return view.chroma;
    }
    // Made by the first chroma view, and the same through every wait: a
    // `clear()` meanwhile gives it back, and what follows is no longer its.
    let picture = avc444.picture;
    try {
      picture ??= make();
      await combineAvc444(picture, record, image, view, last);
    } catch (error) {
      breakAvc444(picture, error);
    }
    return true;
  };

  // A unit's picture, of the whole desktop or a strip of it, painted or held.
  const showPicture = (record: VideoMsg, image: DecodedPicture) => {
    const { strip } = record;
    if (strip && !isSoftwarePlanes(image)) {
      // The browser's decoder's picture of a strip is held for its frame.
      strips.push({
        frame: image,
        index: strip.index,
        w: record.w,
        h: record.h,
      });
      if (strip.ends) {
        paintStrips(record);
      }
      return;
    }
    if (!strip) {
      // A whole picture: strips still held are of a stream it replaced.
      releaseStrips();
    }
    try {
      paint(record, image);
    } finally {
      // Whatever became of it: the software decoder waits on this.
      image.close();
    }
  };

  // One unit's picture, shown or held: null where its decoder gave none. `last`
  // says it is its batch's last record.
  const show = async (
    record: VideoMsg,
    image: DecodedPicture | null,
    born: number,
    last: boolean,
  ) => {
    if (generation !== born) {
      // `clear()` ran while this decode was in flight: the previous desktop must
      // not show through on the next attachment's canvas.
      image?.close();
      return;
    }
    if (!image) {
      noPicture(record);
      return;
    }
    if (record.plane) {
      showPlane(record, image);
      return;
    }
    if (
      record.avc &&
      !isSoftwarePlanes(image) &&
      (await showAvc444(record, image, record.avc, last))
    ) {
      image.close();
      return;
    }
    showPicture(record, image);
  };

  // One record drawn in its turn, out of the decode or the image its batch
  // started for it.
  const drawRecord = async (
    record: BatchRecord,
    decoding: Promise<DecodedPicture | null>,
    image: Promise<ImageBitmap> | null,
    born: number,
    lossless: LosslessOf,
    last: boolean,
  ) => {
    switch (record.kind) {
      case "graphics":
        await compose(record, born);
        return;
      case "standard":
        await paintStandard(record, born);
        return;
      case "tile":
        if (isModuleTile(record)) {
          await paintModuleTile(record, born, lossless);
        } else {
          await paintTile(record, image, born);
        }
        return;
      case "copy":
        paintCopy(record, born);
        return;
      case "cache":
        paintCache(record, born);
        return;
      case "region":
        showRegion(record, await decoding, born);
        return;
      case "video":
        await show(record, await decoding, born, last);
        return;
    }
  };

  return {
    async draw(frame: ArrayBuffer) {
      const records = decodeBatchFrame(frame);
      if (!records) {
        dropMalformed();
        return;
      }
      const born = generation;
      // All decodes start at once — `decode` queues units on the decoder in wire
      // order — and each is drawn in wire order as it lands, so a picture is released
      // the moment it is drawn instead of the whole batch's worth staying alive until
      // the slowest.
      const decodes = records.map(decode);
      const images = records.map(tileImage);
      const lossless = losslessOf(records);
      for (let i = 0; i < records.length; i += 1) {
        await drawRecord(
          records[i],
          decodes[i],
          images[i],
          born,
          lossless,
          i === records.length - 1,
        );
      }
    },
    clear() {
      generation += 1;
      releaseVideo();
      releaseCache();
      releaseTileDecoder();
      tileDecoderBroken = false;
      // The next attachment names its own part, ahead of any run, and its own
      // size, ahead of any picture.
      graphicsPart = null;
      framebuffer = null;
    },
    startGraphics() {
      releaseVideo();
      const starting: Pipeline = {
        compositor: null,
        picture: null,
        video: null,
        shown: false,
        broken: false,
        ready: Promise.resolve(),
      };
      // The second display's end, reading the picture of whichever pipeline is
      // current when an update goes out. A channel that cannot be opened leaves
      // the tab unpainted, and this page's picture as it is.
      if (!source) {
        try {
          // The framebuffer whole, what the GPU shows read back into it.
          source = createRelaySource(makeRelay(), () => {
            const current = pipeline;
            if (!current?.compositor || !current.picture || current.broken) {
              return null;
            }
            const { compositor, picture } = current;
            try {
              restoreFromGpu(compositor, picture, compositor.gpuAreas());
            } catch (error) {
              endPipeline(current, describe(error));
              return null;
            }
            return compositor.picture();
          });
        } catch (error) {
          console.warn("the second display's channel did not open:", error);
        }
      }
      starting.ready = loadCompositor()
        .then((make) => {
          // Replaced or cleared while the module loaded: nothing to make one for.
          if (!starting.broken) {
            starting.compositor = make();
            starting.picture = makePicture();
            starting.picture.window(graphicsPart);
          }
        })
        .catch((error: unknown) => {
          if (!starting.broken) {
            finish(starting);
            options.onVideoError(
              t("video.compositorFailed", { why: describe(error) }),
            );
          }
        });
      pipeline = starting;
    },
    startStandard() {
      releaseVideo();
      const starting: Standard = {
        picture: null,
        broken: false,
        ready: Promise.resolve(),
      };
      starting.ready = loadStandardPicture()
        .then((make) => {
          // Replaced or cleared while the module loaded: nothing to make one for.
          if (!starting.broken) {
            starting.picture = make();
            if (framebuffer) {
              starting.picture.resize(framebuffer.w, framebuffer.h);
            }
          }
        })
        .catch((error: unknown) => {
          if (!starting.broken) {
            endStandard(
              starting,
              `its decoder did not load: ${describe(error)}`,
            );
          }
        });
      standard = starting;
    },
    startTiles() {
      releaseVideo();
      tiles = true;
      releaseTileDecoder();
      tileDecoderBroken = false;
      regions = createRegionStreams({
        handlers: {
          onError: complainAboutVideo,
          onNeedsKeyframe: (reason) => options.onVideoNeedsKeyframe(reason),
        },
        retireMs: options.regionRetireMs,
      });
    },
    setRegionFormat(stream, format) {
      if (!regions) {
        // Of a picture of tiles that has ended, or of none.
        return;
      }
      announce(format);
      regions.setFormat(stream, format);
    },
    endRegion(stream) {
      regions?.end(stream);
    },
    setGraphicsView(part) {
      graphicsPart = part;
      const current = pipeline;
      if (!current?.picture || current.broken) {
        return;
      }
      try {
        current.picture.window(part);
      } catch (error) {
        endPipeline(current, describe(error));
      }
    },
    mirrorGraphics(display, part) {
      if (!mirror) {
        // A tab holds no pipeline and no stream: the picture is the whole of
        // what it shows.
        releaseVideo();
        let picture: GraphicsPicture;
        try {
          picture = makePicture();
        } catch (error) {
          options.onVideoError(
            t("video.displayFailed", { display, why: describe(error) }),
          );
          return;
        }
        // Shown from its first painted update, and not before: until then the
        // picture's canvas holds nothing of the display's.
        const made: Mirror = {
          picture,
          shown: false,
          sink: createRelaySink(
            makeRelay(),
            picture,
            () => {
              if (mirror === made && !made.shown) {
                made.shown = true;
                options.onGraphicsShown?.(true);
              }
            },
            (why) => {
              if (mirror === made) {
                releaseMirror();
                videoComplained = false;
                options.onVideoError(
                  t("video.displayEnded", {
                    display,
                    why,
                    reconnect: reconnect(),
                  }),
                );
              }
            },
          ),
        };
        mirror = made;
      }
      mirror.sink.show(display, part);
    },
    blank(w, h) {
      hidePlanes();
      // A Mac's own picture's framebuffer starts over at the new size, black as
      // the canvas is, and the Mac repaints it.
      framebuffer = { w, h };
      if (standard?.picture && !standard.broken) {
        standard.picture.resize(w, h);
      }
      if (mirror) {
        try {
          mirror.picture.blank(w, h);
        } catch (error) {
          const why = describe(error);
          releaseMirror();
          options.onVideoError(
            t("video.mirrorEnded", { why, reconnect: reconnect() }),
          );
        }
        return;
      }
      const current = pipeline;
      if (!current?.picture || current.broken) {
        return;
      }
      try {
        current.picture.blank(w, h);
      } catch (error) {
        endPipeline(current, describe(error));
      }
    },
    setVideoFormat(format) {
      // A stream takes the picture from whatever else was painted: tiles and
      // their moving regions, a pipeline, the Mac's own picture, or in a tab the
      // mirror of the session page's picture, which shows the display no more.
      tiles = false;
      releaseRegions();
      releasePipeline();
      releaseStandard();
      releaseMirror();
      announce(format);
      // A stream announced starts at a keyframe: strips held are the one before's.
      releaseStrips();
      announced = format;
      desktopVideo().setFormat(format);
      for (const decoder of chroma) {
        decoder.setFormat(format);
      }
    },
  };
}
