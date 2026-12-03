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
// NV12 as it gives them, and uploaded as they are: the latest luma view's planes,
// the latest chroma view's, and a mask of where the picture is put back together.
// One draw on the WebGL canvas over the desktop's (glPicture.ts) does what the
// compositor does in `combine` (crates/zdesk-rdp-graphics/src/avc.rs): the
// chroma view's samples where it carries them, each 2x2's top-left recovered from
// the luma view's average past the cutoff, and full-range BT.709 to RGB in the
// compositor's own integer steps, so the two give the same pixels.
import { openPictureCanvas } from "./glPicture.ts";
import type { AvcView } from "./protocol.ts";

export interface Avc444View {
  /**
   * Copy `frame`'s samples and place them as `view`'s picture, with its
   * rectangles. The frame stays the caller's to close. Throws where the decoder
   * gives samples in a layout not read here, where the GPU will not take them,
   * and once the browser has taken the GPU away.
   */
  place(frame: VideoFrame, view: AvcView): Promise<void>;
  /**
   * Draw the picture placed as the desktop's, `w` by `h`. False, and nothing
   * drawn, while no luma view has been placed at the pictures' size. Throws once
   * the browser has taken the GPU away.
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
 * What the views placed so far allow: a picture is drawn once a luma view has
 * been placed at the size the pictures are, and a picture of another size is of
 * a stream since replaced, which starts the mask again with nothing put back
 * together.
 */
export class Avc444Placed {
  private extent = "";
  private main = false;

  /**
   * A view placed of a `w` by `h` picture: true where the size is new, and the
   * mask is to start again.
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

// Each output pixel at its own place in the pictures, read whole with
// `texelFetch`. A plane's sample is 0 to 255 as decoded. NV12's chroma is one
// texture of two channels, U then V; I420's two of one each.
const FRAGMENT = `#version 300 es
precision highp float;
precision highp int;
uniform highp sampler2D mainY;
uniform highp sampler2D mainU;
uniform highp sampler2D mainV;
uniform highp sampler2D auxY;
uniform highp sampler2D auxU;
uniform highp sampler2D auxV;
uniform highp sampler2D mask;
uniform bool mainNv12;
uniform bool auxNv12;
uniform float top;
uniform ivec2 extent;
out vec4 color;

const int CUTOFF = 30;

int level(float sample) {
  return int(round(sample * 255.0));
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
    return ivec2(level(u.r), level(u.g));
  }
  return ivec2(level(u.r), level(texelFetch(mainV, c, 0).r));
}

// A sample of the chroma view's luma plane, -1 past it.
int auxLuma(ivec2 at) {
  return inside(auxY, at) ? level(texelFetch(auxY, at, 0).r) : -1;
}

// A sample of the chroma view's U (0) or V (1) plane, -1 past it.
int auxChroma(int plane, ivec2 at) {
  if (!inside(auxU, at)) {
    return -1;
  }
  vec4 u = texelFetch(auxU, at, 0);
  if (auxNv12) {
    return level(plane == 0 ? u.r : u.g);
  }
  return level(plane == 0 ? u.r : texelFetch(auxV, at, 0).r);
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

// The compositor's \`rgbx\`: full-range BT.709 in eighths of eight bits.
int channel(int sum) {
  return clamp(int(floor(float(sum) / 256.0)), 0, 255);
}

void main() {
  ivec2 at = ivec2(int(gl_FragCoord.x), int(top - gl_FragCoord.y));
  int y = level(texelFetch(mainY, at, 0).r);
  ivec2 uv;
  if (texelFetch(mask, at, 0).r < 0.5) {
    uv = averaged(at);
  } else if (((at.x | at.y) & 1) == 1) {
    uv = carried(at);
  } else {
    uv = averaged(at);
    if (at.x + 1 < extent.x && at.y + 1 < extent.y) {
      ivec2 right = carried(at + ivec2(1, 0));
      ivec2 below = carried(at + ivec2(0, 1));
      ivec2 diagonal = carried(at + ivec2(1, 1));
      uv = ivec2(
        unfilter(uv.x, right.x, below.x, diagonal.x),
        unfilter(uv.y, right.y, below.y, diagonal.y));
    }
  }
  int u = uv.x - 128;
  int v = uv.y - 128;
  int luma = y * 256;
  color = vec4(
    float(channel(luma + 403 * v)),
    float(channel(luma - 48 * u - 120 * v)),
    float(channel(luma + 475 * u)),
    255.0) / 255.0;
}`;

/** A view's planes, as `copyTo` laid them out. */
interface Planes {
  nv12: boolean;
  w: number;
  h: number;
  samples: Uint8Array;
  layout: PlaneLayout[];
}

/** An RDP host's AVC444v2 views put together on `canvas`, the one the page shows them on. */
export function createAvc444View(canvas: OffscreenCanvas): Avc444View {
  const surface = openPictureCanvas(canvas, FRAGMENT);
  const { gl, program } = surface;
  const uniform = (name: string) => gl.getUniformLocation(program, name);
  const names = ["mainY", "mainU", "mainV", "auxY", "auxU", "auxV", "mask"];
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
  const MASK = 6;
  gl.pixelStorei(gl.UNPACK_ALIGNMENT, 1);
  const placed = new Avc444Placed();
  // Where each picture's samples are copied to, kept from one to the next.
  let room = new Uint8Array(0);
  // Filled with the mask's two values, as large as the largest rectangle yet.
  let marks = { clear: new Uint8Array(0), set: new Uint8Array(0) };
  // What the canvas was last made for.
  let size = "";

  const upload = (
    unit: number,
    format: number,
    internal: number,
    w: number,
    h: number,
    samples: Uint8Array,
    plane: PlaneLayout,
    perSample: number,
  ) => {
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.pixelStorei(gl.UNPACK_ROW_LENGTH, plane.stride / perSample);
    gl.texImage2D(
      gl.TEXTURE_2D,
      0,
      internal,
      w,
      h,
      0,
      format,
      gl.UNSIGNED_BYTE,
      samples,
      plane.offset,
    );
  };

  const uploadPlanes = (first: number, planes: Planes) => {
    const { w, h, samples, layout, nv12 } = planes;
    const [cw, ch] = [Math.ceil(w / 2), Math.ceil(h / 2)];
    upload(first, gl.RED, gl.R8, w, h, samples, layout[0], 1);
    if (nv12) {
      upload(first + 1, gl.RG, gl.RG8, cw, ch, samples, layout[1], 2);
    } else {
      upload(first + 1, gl.RED, gl.R8, cw, ch, samples, layout[1], 1);
      upload(first + 2, gl.RED, gl.R8, cw, ch, samples, layout[2], 1);
    }
    gl.pixelStorei(gl.UNPACK_ROW_LENGTH, 0);
    gl.uniform1i(uniform(first === 0 ? "mainNv12" : "auxNv12"), nv12 ? 1 : 0);
  };

  const mark = (rects: Rect[], set: boolean) => {
    gl.activeTexture(gl.TEXTURE0 + MASK);
    for (const [left, top, right, bottom] of rects) {
      const area = (right - left) * (bottom - top);
      if (marks.clear.byteLength < area) {
        marks = { clear: new Uint8Array(area), set: new Uint8Array(area) };
        marks.set.fill(255);
      }
      gl.texSubImage2D(
        gl.TEXTURE_2D,
        0,
        left,
        top,
        right - left,
        bottom - top,
        gl.RED,
        gl.UNSIGNED_BYTE,
        set ? marks.set : marks.clear,
      );
    }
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
      surface.usable();
      const { width: w, height: h } = visible;
      if (placed.place(w, h, view.chroma)) {
        // A mask of nothing put back together.
        gl.activeTexture(gl.TEXTURE0 + MASK);
        gl.texImage2D(
          gl.TEXTURE_2D,
          0,
          gl.R8,
          w,
          h,
          0,
          gl.RED,
          gl.UNSIGNED_BYTE,
          new Uint8Array(w * h),
        );
        gl.uniform2i(uniform("extent"), w, h);
      }
      uploadPlanes(view.chroma ? 3 : 0, {
        nv12: format === "NV12",
        w,
        h,
        samples: room,
        layout,
      });
      mark(clipped(view.rects, w, h), view.chroma);
      // WebGL reports a refused upload as an error flag, not an exception, and
      // a draw from a texture it did not fill is black: so it is checked here.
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
      // Whole, every time: the canvas's drawing buffer is not kept from one frame
      // the browser shows to the next.
      surface.draw();
      return true;
    },
    close() {
      for (const texture of textures) {
        gl.deleteTexture(texture);
      }
      surface.close();
    },
  };
}
