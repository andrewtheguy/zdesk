// An RDP host's H.264 full screen at 4:4:4 (AVC444v2), put back together on the
// GPU.
//
// A Windows host encoding H.264 on its GPU packs each full-chroma picture into two
// 4:2:0 pictures of one stream, decoded in order by the desktop's one
// `VideoDecoder` (MS-RDPEGFX 2.2.4.5): the luma view, a picture of its own at half
// chroma, and the chroma view, which holds the rest of its chroma. Each comes as a
// unit of its own with the rectangles its metablock shows (`AvcView` in
// protocol.ts). Where a luma view's rectangles fall the picture is that view
// alone, at half chroma, until a chroma view's cover them again, which put it
// back together with the latest luma view there (MS-RDPEGFX 3.3.8.3.3).
//
// Unlike wlshare's planes (wlsharePlanes.ts), the views cannot be read off the
// browser's RGB: the chroma view keeps chroma samples in its luma plane and its
// chroma planes alike, which a conversion to RGB would resample and clip. So each
// picture's samples are copied out of the decoder (`VideoFrame.copyTo`), I420 or
// NV12 as it gives them, and uploaded as they are, as the compositor keeps them
// (crates/zdesk-rdp-graphics/src/avc.rs): a luma view's planes only inside its
// rectangles, so each rectangle holds the last luma view that carried it, and a
// chroma view's whole, since it packs a rectangle's chroma in other columns. Each
// view is then drawn into a picture kept on the GPU, inside its rectangles only:
// a luma view alone, a chroma view put back together with the luma views kept,
// as `combine` does it, the chroma view's samples where it carries them, each
// 2x2's top-left recovered from the luma view's average past the cutoff, and
// full-range BT.709 to RGB in the compositor's own integer steps, so the two give
// the same pixels. What is outside a view's rectangles stays as it was. The
// canvas over the desktop's (glPicture.ts) shows that picture.
import { openPictureCanvas } from "./glPicture.ts";
import type { AvcView } from "./protocol.ts";
import { limitedSamples } from "./rdpH264.ts";

export interface Avc444View {
  /**
   * Copy `frame`'s samples and draw them into the picture as `view`, inside its
   * rectangles. The frame stays the caller's to close. Throws where the decoder
   * gives samples in a layout not read here, where the GPU will not take them,
   * and once the browser has taken the GPU away. A picture closed while the
   * samples were copied places nothing.
   */
  place(frame: VideoFrame, view: AvcView): Promise<void>;
  /**
   * Show the picture as the desktop's, `w` by `h`. False, and nothing drawn,
   * while no luma view has been placed at the pictures' size. Throws once the
   * browser has taken the GPU away.
   */
  draw(w: number, h: number): boolean;
  /**
   * Give the GPU its memory back, and leave the canvas black: what it shows next
   * is another session's.
   */
  close(): void;
}

/** A rectangle, left, top, right and bottom, right and bottom exclusive. */
type Rect = [number, number, number, number];

/** `rects` clipped to a `w` by `h` picture, the empty ones left out. */
export function clipped(rects: readonly Rect[], w: number, h: number): Rect[] {
  const out: Rect[] = [];
  for (const [left, top, right, bottom] of rects) {
    const rect: Rect = [
      Math.min(left, w),
      Math.min(top, h),
      Math.min(right, w),
      Math.min(bottom, h),
    ];
    if (rect[2] > rect[0] && rect[3] > rect[1]) {
      out.push(rect);
    }
  }
  return out;
}

/**
 * `rect` widened to whole 16-pixel macroblocks within a `w` by `h` picture: what
 * a chroma view is put back together over, as the compositor does it
 * (`Area::aligned` in crates/zdesk-rdp-graphics/src/avc.rs), since the filter
 * reads across every 2x2, one on the rectangle's edge included.
 */
export function macroblocks(rect: Rect, w: number, h: number): Rect {
  const [left, top, right, bottom] = rect;
  return [
    Math.floor(left / 16) * 16,
    Math.floor(top / 16) * 16,
    Math.min(Math.ceil(right / 16) * 16, w),
    Math.min(Math.ceil(bottom / 16) * 16, h),
  ];
}

/**
 * What the views placed so far allow: a picture is shown once a luma view has
 * been placed at the size the pictures are, and a picture of another size is of
 * a stream since replaced, which starts the kept picture and planes again.
 */
export class Avc444Placed {
  private extent = "";
  private main = false;

  /**
   * A view placed of a `w` by `h` picture: true where the size is new, and the
   * kept picture and planes are to start again.
   */
  place(w: number, h: number, chroma: boolean): boolean {
    const extent = `${w}x${h}`;
    const fresh = extent !== this.extent;
    if (fresh) {
      this.extent = extent;
      this.main = false;
    }
    this.main ||= !chroma;
    return fresh;
  }

  /** Whether a picture can be drawn. */
  drawable(): boolean {
    return this.main;
  }
}

// Three draws in one program, by `mode`. Into the kept picture, each pixel at its
// own place in the planes, read whole with `texelFetch`: 0, a luma view alone; 1,
// a chroma view put back together with the luma views kept, over `block`, the
// rectangle drawn widened to whole macroblocks. 2, the kept picture onto the canvas, its top row at the top.
// A plane's sample is 0 to 255 as decoded, and taken back to the full range the
// host coded it at where the decoder gave it at limited range (`mainLimited`,
// `auxLimited`), each by the plane it came in: a chroma view's luma plane carries
// chroma, but a decoder converts it as luma. NV12's chroma is one texture of two
// channels, U then V; I420's two of one each.
const FRAGMENT = `#version 300 es
precision highp float;
precision highp int;
uniform highp sampler2D mainY;
uniform highp sampler2D mainU;
uniform highp sampler2D mainV;
uniform highp sampler2D auxY;
uniform highp sampler2D auxU;
uniform highp sampler2D auxV;
uniform highp sampler2D picture;
uniform bool mainNv12;
uniform bool auxNv12;
uniform bool mainLimited;
uniform bool auxLimited;
uniform int mode;
uniform ivec4 block;
uniform float top;
out vec4 color;

const int CUTOFF = 30;

int level(float value) {
  return int(round(value * 255.0));
}

// A sample of span steps either side of zero back at the full range,
// rounded half away from zero in whole numbers, as the compositor's tables are.
int widened(int coded, int zero, int full, int span) {
  int d = coded - zero;
  int scaled = (abs(d) * 510 + span) / (span * 2);
  return clamp(full + (d < 0 ? -scaled : scaled), 0, 255);
}

// A sample of a luma plane, and of a chroma plane, from a view of that range.
int lumaPlane(float value, bool limited) {
  int coded = level(value);
  return limited ? widened(coded, 16, 0, 219) : coded;
}

int chromaPlane(float value, bool limited) {
  int coded = level(value);
  return limited ? widened(coded, 128, 128, 224) : coded;
}

bool inside(highp sampler2D plane, ivec2 at) {
  ivec2 size = textureSize(plane, 0);
  return at.x >= 0 && at.y >= 0 && at.x < size.x && at.y < size.y;
}

// The luma view's chroma sample over its 2x2, 128 where its planes end.
ivec2 averaged(ivec2 at) {
  ivec2 c = at >> 1;
  if (!inside(mainU, c)) {
    return ivec2(128);
  }
  vec4 u = texelFetch(mainU, c, 0);
  if (mainNv12) {
    return ivec2(chromaPlane(u.r, mainLimited), chromaPlane(u.g, mainLimited));
  }
  return ivec2(
    chromaPlane(u.r, mainLimited),
    chromaPlane(texelFetch(mainV, c, 0).r, mainLimited));
}

// A sample of the chroma view's luma plane, -1 past it.
int auxLuma(ivec2 at) {
  return inside(auxY, at) ? lumaPlane(texelFetch(auxY, at, 0).r, auxLimited) : -1;
}

// A sample of the chroma view's U (0) or V (1) plane, -1 past it.
int auxChroma(int plane, ivec2 at) {
  if (!inside(auxU, at)) {
    return -1;
  }
  vec4 u = texelFetch(auxU, at, 0);
  if (auxNv12) {
    return chromaPlane(plane == 0 ? u.r : u.g, auxLimited);
  }
  return chromaPlane(plane == 0 ? u.r : texelFetch(auxV, at, 0).r, auxLimited);
}

// The sample the chroma view carries at a place that is not an even row's even
// column (MS-RDPEGFX 3.3.8.3.3), or the average where it holds none there.
ivec2 carried(ivec2 at) {
  int w = textureSize(auxY, 0).x;
  int half_ = w / 2;
  int quarter = w / 4;
  ivec2 uv = ivec2(-1);
  if ((at.x & 1) == 1) {
    // B4 and B5: the odd columns, every row, in the left and right halves of
    // its luma plane.
    uv = ivec2(auxLuma(ivec2(at.x >> 1, at.y)), auxLuma(ivec2(half_ + (at.x >> 1), at.y)));
  } else if ((at.y & 1) == 1) {
    // B6 to B9: the odd rows of the even columns, columns 4n in its U plane and
    // 4n+2 in its V plane, U's samples in each plane's left half and V's in its
    // right.
    int plane = (at.x & 2) == 0 ? 0 : 1;
    ivec2 c = ivec2(at.x >> 2, at.y >> 1);
    uv = ivec2(auxChroma(plane, c), auxChroma(plane, ivec2(quarter + c.x, c.y)));
  }
  return uv.x < 0 || uv.y < 0 ? averaged(at) : uv;
}

// The 2x2's top-left sample back from the average of the four and the other
// three, where it differs from the average by the cutoff or more.
int unfilter(int average, int right, int below, int diagonal) {
  int reversed = average * 4 - right - below - diagonal;
  return abs(average - reversed) >= CUTOFF ? clamp(reversed, 0, 255) : average;
}

// The compositor's rgbx: full-range BT.709 in 256ths.
int channel(int sum) {
  return clamp(int(floor(float(sum) / 256.0)), 0, 255);
}

// A chroma view's sample put back together at a place in the rectangle drawn,
// read across the macroblocks it falls in as the compositor reads them: a 2x2's
// top-left on their last row or column stays the average.
ivec2 combined(ivec2 at) {
  if (((at.x | at.y) & 1) == 1) {
    return carried(at);
  }
  ivec2 uv = averaged(at);
  if (at.x + 1 < block.z && at.y + 1 < block.w) {
    ivec2 right = carried(at + ivec2(1, 0));
    ivec2 below = carried(at + ivec2(0, 1));
    ivec2 diagonal = carried(at + ivec2(1, 1));
    uv = ivec2(
      unfilter(uv.x, right.x, below.x, diagonal.x),
      unfilter(uv.y, right.y, below.y, diagonal.y));
  }
  return uv;
}

void main() {
  if (mode == 2) {
    color = texelFetch(picture, ivec2(int(gl_FragCoord.x), int(top - gl_FragCoord.y)), 0);
    return;
  }
  ivec2 at = ivec2(gl_FragCoord.xy);
  int y = lumaPlane(texelFetch(mainY, at, 0).r, mainLimited);
  ivec2 uv = mode == 1 ? combined(at) : averaged(at);
  int u = uv.x - 128;
  int v = uv.y - 128;
  int luma = y * 256;
  color = vec4(
    float(channel(luma + 403 * v)),
    float(channel(luma - 48 * u - 120 * v)),
    float(channel(luma + 475 * u)),
    255.0) / 255.0;
}`;

/** The draws of the program, by its `mode`. */
const ALONE = 0;
const COMBINED = 1;
const PRESENT = 2;

/** An RDP host's AVC444v2 views put together on `canvas`, the one the page shows them on. */
export function createAvc444View(canvas: OffscreenCanvas): Avc444View {
  const surface = openPictureCanvas(canvas, FRAGMENT);
  const { gl, program } = surface;
  const uniform = (name: string) => gl.getUniformLocation(program, name);
  const names = ["mainY", "mainU", "mainV", "auxY", "auxU", "auxV", "picture"];
  const textures: WebGLTexture[] = names.map((name, unit) => {
    gl.uniform1i(uniform(name), unit);
    const texture = gl.createTexture();
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D, texture);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    return texture;
  });
  const PICTURE = 6;
  const kept = gl.createFramebuffer();
  gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
  const placed = new Avc444Placed();
  // Where each picture's samples are copied to, kept from one to the next.
  let room = new Uint8Array(0);
  // The layout each view's planes are kept in, luma's then chroma's: a picture
  // of another layout makes them again.
  const layouts = ["", ""];
  // The picture's size, and what the canvas was last made for.
  let extent = { w: 0, h: 0 };
  let size = "";
  // Given back: the context is the next picture's, which a copy that lands
  // after must leave alone.
  let closed = false;

  // A texture of `unit`, `w` by `h`, allocated with nothing in it.
  const allocate = (
    unit: number,
    internal: number,
    format: number,
    w: number,
    h: number,
  ) => {
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.texImage2D(
      gl.TEXTURE_2D,
      0,
      internal,
      w,
      h,
      0,
      format,
      gl.UNSIGNED_BYTE,
      null,
    );
  };

  // A plane's samples into texture `unit`, from `x`, `y`, `w` by `h` of it.
  const upload = (
    unit: number,
    format: number,
    plane: PlaneLayout,
    perSample: number,
    [x, y, w, h]: Rect,
  ) => {
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.pixelStorei(gl.UNPACK_ROW_LENGTH, plane.stride / perSample);
    gl.pixelStorei(gl.UNPACK_SKIP_PIXELS, x);
    gl.pixelStorei(gl.UNPACK_SKIP_ROWS, y);
    gl.texSubImage2D(
      gl.TEXTURE_2D,
      0,
      x,
      y,
      w,
      h,
      format,
      gl.UNSIGNED_BYTE,
      room,
      plane.offset,
    );
  };

  // A view's planes into its textures from `first`, inside `rects`: each as
  // `x, y, w, h` of the luma plane, and of the chroma planes the samples over it.
  const uploadPlanes = (
    first: number,
    nv12: boolean,
    limited: boolean,
    layout: PlaneLayout[],
    rects: Rect[],
  ) => {
    for (const [left, top, right, bottom] of rects) {
      upload(first, gl.RED, layout[0], 1, [
        left,
        top,
        right - left,
        bottom - top,
      ]);
      const chroma: Rect = [
        left >> 1,
        top >> 1,
        Math.ceil(right / 2) - (left >> 1),
        Math.ceil(bottom / 2) - (top >> 1),
      ];
      if (nv12) {
        upload(first + 1, gl.RG, layout[1], 2, chroma);
      } else {
        upload(first + 1, gl.RED, layout[1], 1, chroma);
        upload(first + 2, gl.RED, layout[2], 1, chroma);
      }
    }
    gl.pixelStorei(gl.UNPACK_ROW_LENGTH, 0);
    gl.pixelStorei(gl.UNPACK_SKIP_PIXELS, 0);
    gl.pixelStorei(gl.UNPACK_SKIP_ROWS, 0);
    gl.uniform1i(uniform(first === 0 ? "mainNv12" : "auxNv12"), nv12 ? 1 : 0);
    // The range is the view's latest, held for the samples kept from earlier
    // pictures too: a decoder labels its whole stream one way, and a Mac's change
    // from its hardware decoder to software changes NV12 for I420, which starts
    // the planes again (`viewInto`).
    gl.uniform1i(
      uniform(first === 0 ? "mainLimited" : "auxLimited"),
      limited ? 1 : 0,
    );
  };

  // A view's planes allocated, `w` by `h`, in its textures from `first`.
  const allocatePlanes = (
    first: number,
    nv12: boolean,
    w: number,
    h: number,
  ) => {
    const [cw, ch] = [Math.ceil(w / 2), Math.ceil(h / 2)];
    allocate(first, gl.R8, gl.RED, w, h);
    if (nv12) {
      allocate(first + 1, gl.RG8, gl.RG, cw, ch);
      allocate(first + 2, gl.R8, gl.RED, 1, 1);
    } else {
      allocate(first + 1, gl.R8, gl.RED, cw, ch);
      allocate(first + 2, gl.R8, gl.RED, cw, ch);
    }
  };

  // The kept picture started again, `w` by `h` and black, its planes with it.
  const startPicture = (w: number, h: number) => {
    extent = { w, h };
    layouts.fill("");
    // Not read while it is drawn into: a texture read and drawn at once is no
    // draw at all in WebGL.
    gl.activeTexture(gl.TEXTURE0 + PICTURE);
    gl.bindTexture(gl.TEXTURE_2D, textures[PICTURE]);
    gl.texImage2D(
      gl.TEXTURE_2D,
      0,
      gl.RGBA8,
      w,
      h,
      0,
      gl.RGBA,
      gl.UNSIGNED_BYTE,
      null,
    );
    gl.bindFramebuffer(gl.FRAMEBUFFER, kept);
    gl.framebufferTexture2D(
      gl.FRAMEBUFFER,
      gl.COLOR_ATTACHMENT0,
      gl.TEXTURE_2D,
      textures[PICTURE],
      0,
    );
    gl.clearColor(0, 0, 0, 1);
    gl.clear(gl.COLOR_BUFFER_BIT);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
  };

  // A view drawn into the kept picture inside `rects`, by `mode`.
  const drawInto = (mode: number, rects: Rect[]) => {
    gl.activeTexture(gl.TEXTURE0 + PICTURE);
    gl.bindTexture(gl.TEXTURE_2D, null);
    gl.bindFramebuffer(gl.FRAMEBUFFER, kept);
    gl.viewport(0, 0, extent.w, extent.h);
    gl.uniform1i(uniform("mode"), mode);
    gl.enable(gl.SCISSOR_TEST);
    for (const [left, top, right, bottom] of rects) {
      gl.uniform4i(
        uniform("block"),
        ...macroblocks([left, top, right, bottom], extent.w, extent.h),
      );
      gl.scissor(left, top, right - left, bottom - top);
      surface.draw();
    }
    gl.disable(gl.SCISSOR_TEST);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.bindTexture(gl.TEXTURE_2D, textures[PICTURE]);
  };

  // A view's planes uploaded and drawn into the kept picture inside its
  // rectangles: a luma view's planes there only, as the latest luma view of
  // each rectangle, and a chroma view's whole, since a rectangle's chroma is
  // packed in other columns of it.
  const viewInto = (
    view: AvcView,
    nv12: boolean,
    limited: boolean,
    layout: PlaneLayout[],
    w: number,
    h: number,
  ) => {
    const index = view.chroma ? 1 : 0;
    const first = index * 3;
    const format = nv12 ? "NV12" : "I420";
    if (layouts[index] !== format) {
      allocatePlanes(first, nv12, w, h);
      layouts[index] = format;
    }
    const rects = clipped(view.rects, w, h);
    uploadPlanes(
      first,
      nv12,
      limited,
      layout,
      view.chroma ? [[0, 0, w, h]] : rects,
    );
    drawInto(view.chroma ? COMBINED : ALONE, rects);
  };

  return {
    async place(frame, view) {
      surface.usable();
      const format = frame.format;
      const visible = frame.visibleRect;
      if ((format !== "I420" && format !== "NV12") || visible === null) {
        throw new Error(
          `the decoder gave its picture as ${format ?? "nothing readable"}`,
        );
      }
      const bytes = frame.allocationSize();
      if (room.byteLength < bytes) {
        room = new Uint8Array(bytes);
      }
      const layout = await frame.copyTo(room);
      if (closed) {
        return;
      }
      surface.usable();
      const { width: w, height: h } = visible;
      if (placed.place(w, h, view.chroma)) {
        startPicture(w, h);
      }
      // A decoder told the stream is full range may still give its samples at
      // limited range: Chrome's on a Mac (rdpH264.ts).
      viewInto(view, format === "NV12", limitedSamples(frame), layout, w, h);
      // WebGL reports a refused upload or draw as an error flag, not an
      // exception, and a texture it did not fill is black: so it is checked here.
      const error = gl.getError();
      if (error !== gl.NO_ERROR) {
        throw new Error(
          `the GPU refused a ${w}x${h} picture (WebGL error 0x${error.toString(16)})`,
        );
      }
    },
    draw(w, h) {
      surface.usable();
      if (!placed.drawable()) {
        return false;
      }
      if (`${w}x${h}` !== size) {
        surface.resize(w, h);
        gl.uniform1f(uniform("top"), h);
        size = `${w}x${h}`;
      }
      gl.viewport(0, 0, w, h);
      gl.uniform1i(uniform("mode"), PRESENT);
      // Whole, every time: the canvas's drawing buffer is not kept from one frame
      // the browser shows to the next.
      surface.draw();
      return true;
    },
    close() {
      closed = true;
      gl.deleteFramebuffer(kept);
      for (const texture of textures) {
        gl.deleteTexture(texture);
      }
      surface.close();
    },
  };
}
