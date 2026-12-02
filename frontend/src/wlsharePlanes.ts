// wlshare's video at 4:4:4 in three planes (`wlshare-planes`), put back together
// on the GPU.
//
// wlshare sends the picture's three planes, Y, U and V, each as an H.264 stream at
// 4:2:0 of its own: a grey picture whose luma is the plane, decoded by a
// `VideoDecoder` of its own (framePainter.ts). The browser's decoder hands each
// picture over already converted to RGB, and grey is grey under any matrix, so
// each plane's sample is read back off its converted pixel: the pixel's luma,
// BT.601's, which is what the stream states and what the plane's chroma, 128 as
// it was coded and a level or two off it as a hardware encoder's decodes, has no
// part in. The three samples, a pixel's, are its colour by wlshare's own matrix
// (`wlshare_proto::video`), which one draw on the WebGL canvas over the desktop's
// (glPicture.ts) works out.
//
// Each plane's latest picture is kept in a texture of its own, uploaded from the
// `VideoFrame` the decoder gave, with nothing of the browser's colour management
// applied to it: what a plane's sample is depends on the decoder's YCbCr
// conversion alone. A frame is the planes that changed, Y's always, and the
// picture is the three textures as each was last uploaded; it is drawn once every
// plane has been uploaded since the keyframe it starts from, and not before. A
// plane its decoder gave no picture for leaves its texture behind the others, so
// nothing is drawn after it until a keyframe's three planes are uploaded.
import { openPictureCanvas } from "./glPicture.ts";

export interface PlanesView {
  /**
   * Upload plane `index`'s picture (0 for Y, 1 for U, 2 for V), a keyframe's
   * where `keyframe`. The frame stays the caller's to close. Throws where the GPU
   * will not take it, and once the browser has taken the GPU away.
   */
  place(index: number, frame: VideoFrame, keyframe: boolean): void;
  /**
   * Draw the picture placed as the desktop's, `w` by `h`. False, and nothing
   * drawn, while a plane has not come since its keyframe. Throws once the
   * browser has taken the GPU away.
   */
  draw(w: number, h: number): boolean;
  /**
   * A plane of the frame was not decoded: draw nothing until every plane of a
   * keyframe has been uploaded.
   */
  forget(): void;
  /**
   * Give the GPU its memory back, and leave the canvas black: what it shows next
   * is another session's.
   */
  close(): void;
}

// Whether this browser puts the planes together: on a WebGL 2 canvas off the
// page, as the paint worker's is. Asked once.
let presents: boolean | null = null;

/**
 * Whether this browser can show wlshare's video in three planes, beside a
 * `VideoDecoder` that takes its H.264 (videoCodecs.ts): a WebGL 2 canvas off the
 * page to put them together on.
 */
export function presentsPlanesView(): boolean {
  if (presents === null) {
    try {
      const gl = new OffscreenCanvas(1, 1).getContext("webgl2");
      presents = gl !== null && !gl.isContextLost();
      gl?.getExtension("WEBGL_lose_context")?.loseContext();
    } catch {
      presents = false;
    }
  }
  return presents;
}

/** Every plane of a picture, a bit each. */
const EVERY = 0b111;

/**
 * Beside the planes' bits, that a plane was not decoded: none placed counts
 * until a keyframe's Y starts them again.
 */
export const FORGOTTEN = 0b1000;

/**
 * The planes uploaded since the keyframe once plane `index` is, a bit each, from
 * those uploaded before: a keyframe's plane starts them again, and nothing else
 * does once they are `FORGOTTEN`.
 */
export function placedAfter(
  placed: number,
  index: number,
  keyframe: boolean,
): number {
  if (keyframe && index === 0) {
    return 1;
  }
  return placed & FORGOTTEN ? placed : placed | (1 << index);
}

// The plane's sample, 16 to 235, from its converted pixel: BT.601's luma of it,
// rounded to the level the stream coded. Then the pixel from its three samples,
// wlshare's matrix: Y at studio swing, U and V at 107 either side of 128.
// Coordinates at full precision, as a wide desktop needs (egfxPicture.ts).
const FRAGMENT = `#version 300 es
precision highp float;
uniform sampler2D luma;
uniform sampler2D blue;
uniform sampler2D red;
uniform float top;
uniform vec2 extent;
out vec4 color;
const vec3 BT601 = vec3(0.299, 0.587, 0.114);
float level(sampler2D plane, vec2 at) {
  return round(16.0 + 219.0 * dot(texture(plane, at).rgb, BT601));
}
void main() {
  vec2 at = vec2(gl_FragCoord.x, top - gl_FragCoord.y) / extent;
  float y = (level(luma, at) - 16.0) / 219.0;
  float u = (level(blue, at) - 128.0) / 214.0;
  float v = (level(red, at) - 128.0) / 214.0;
  vec3 rgb = vec3(
    y + 1.402 * v,
    y - 0.344136 * u - 0.714136 * v,
    y + 1.772 * u);
  color = vec4(clamp(rgb, 0.0, 1.0), 1.0);
}`;

/** wlshare's planes put together on `canvas`, the one the page shows them on. */
export function createPlanesView(canvas: OffscreenCanvas): PlanesView {
  const surface = openPictureCanvas(canvas, FRAGMENT);
  const { gl, program } = surface;
  const uniform = (name: string) => gl.getUniformLocation(program, name);
  const textures: WebGLTexture[] = ["luma", "blue", "red"].map((name, unit) => {
    gl.uniform1i(uniform(name), unit);
    const texture = gl.createTexture();
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D, texture);
    // A pixel reads its own texel, as the canvas is the picture's size.
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.NEAREST);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    return texture;
  });
  // The decoder's conversion and nothing after it: no colour management, which
  // would move a grey sample by the transfer it took the stream to have.
  gl.pixelStorei(gl.UNPACK_COLORSPACE_CONVERSION_WEBGL, gl.NONE);
  gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
  gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
  // The planes uploaded since their keyframe (`placedAfter`), and the size they
  // are of: a plane of another size is of a stream since replaced.
  let placed = 0;
  let extent = "";
  // What the canvas was last made for.
  let size = "";

  return {
    place(index, frame, keyframe) {
      surface.usable();
      const w = frame.displayWidth;
      const h = frame.displayHeight;
      if (`${w}x${h}` !== extent) {
        placed = 0;
        extent = `${w}x${h}`;
        gl.uniform2f(uniform("extent"), w, h);
      }
      gl.activeTexture(gl.TEXTURE0 + index);
      gl.texImage2D(
        gl.TEXTURE_2D,
        0,
        gl.RGBA8,
        gl.RGBA,
        gl.UNSIGNED_BYTE,
        frame,
      );
      // WebGL reports a refused upload as an error flag, not an exception, and
      // a draw from a texture it did not fill is black: so it is checked here.
      const error = gl.getError();
      if (error !== gl.NO_ERROR) {
        placed = 0;
        throw new Error(
          `the GPU refused a ${w}x${h} picture (WebGL error 0x${error.toString(16)})`,
        );
      }
      placed = placedAfter(placed, index, keyframe);
    },
    draw(w, h) {
      surface.usable();
      if (placed !== EVERY) {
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
    forget() {
      placed = FORGOTTEN;
    },
    close() {
      for (const texture of textures) {
        gl.deleteTexture(texture);
      }
      // What this picture set that the next one expects to find as it was.
      gl.pixelStorei(
        gl.UNPACK_COLORSPACE_CONVERSION_WEBGL,
        gl.BROWSER_DEFAULT_WEBGL,
      );
      surface.close();
    },
  };
}
