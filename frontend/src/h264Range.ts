// An RDP host's H.264 handed to a decoder as limited range, where the decoder
// would otherwise convert it.
//
// The host's stream says it is full range (`video_full_range_flag` in its
// sequence parameter set's VUI). VideoToolbox decodes it exactly, into full-range
// NV12, and Chrome on a Mac asks VideoToolbox for video-range NV12 whatever the
// stream is, so VideoToolbox converts each picture after decoding it. That
// conversion does more than squeeze the range: it moves the chroma a quarter of a
// sample down, each sample three quarters itself and a quarter the one below it.
// Measured on an M4, macOS 27.2, 2026-12-10, on a host's recorded stream
// (tests/avc444) against FFmpeg's decode: the filter accounts for every wrong
// sample, in Chrome 159 and in a VideoToolbox session of our own asked for the
// same format, and the same session asked for full-range NV12, as Safari asks,
// is exact. An AVC444 picture is put back together from samples at their exact
// places (avc444View.ts), so the shift shows as dotted coloured text; at 4:2:0
// it is a faint vertical blur of colour.
//
// A stream that says limited range has nothing to convert: VideoToolbox hands
// Chrome its samples as decoded, every one exact. So where the page found its
// decoder converting (`convertsToLimited` in rdpH264.ts), each sequence
// parameter set goes to the decoder with the flag cleared, and the pictures,
// labelled limited range, hold the stream's own full-range samples, which is how
// the page reads every picture of this stream anyway.

/** The profiles whose sequence parameter set names a chroma format (H.264 7.3.2.1.1). */
const WITH_CHROMA_FORMAT = new Set([
  100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135,
]);

/** An SPS's bits, read from its payload with the emulation prevention taken out. */
class Bits {
  at = 0;
  private readonly bytes: Uint8Array;

  constructor(bytes: Uint8Array) {
    this.bytes = bytes;
  }

  bit(): number {
    const byte = this.bytes[this.at >> 3];
    if (byte === undefined) {
      throw new RangeError("the parameter set ends early");
    }
    const bit = (byte >> (7 - (this.at & 7))) & 1;
    this.at += 1;
    return bit;
  }

  bits(count: number): number {
    let value = 0;
    for (let n = 0; n < count; n += 1) {
      value = value * 2 + this.bit();
    }
    return value;
  }

  /** An unsigned Exp-Golomb number, `ue(v)`. */
  unsigned(): number {
    let zeros = 0;
    while (this.bit() === 0) {
      zeros += 1;
      if (zeros > 32) {
        throw new RangeError("not an Exp-Golomb number");
      }
    }
    return 2 ** zeros - 1 + this.bits(zeros);
  }

  /** A signed Exp-Golomb number, `se(v)`. */
  signed(): number {
    const coded = this.unsigned();
    return coded % 2 === 1 ? (coded + 1) / 2 : -coded / 2;
  }
}

/** Step over a scaling list of `size` entries (H.264 7.3.2.1.1.1). */
function skipScalingList(bits: Bits, size: number): void {
  let last = 8;
  let next = 8;
  for (let n = 0; n < size; n += 1) {
    if (next !== 0) {
      next = (last + bits.signed() + 256) % 256;
    }
    last = next === 0 ? last : next;
  }
}

/** Step over what a High profile's set says of its chroma and scaling lists. */
function skipChromaFormat(bits: Bits): void {
  const chromaFormat = bits.unsigned();
  if (chromaFormat === 3) {
    bits.bit();
  }
  bits.unsigned();
  bits.unsigned();
  bits.bit();
  if (bits.bit() === 0) {
    return;
  }
  const lists = chromaFormat === 3 ? 12 : 8;
  for (let list = 0; list < lists; list += 1) {
    if (bits.bit() === 1) {
      skipScalingList(bits, list < 6 ? 16 : 64);
    }
  }
}

/** Step over how the set counts picture order. */
function skipOrderCount(bits: Bits): void {
  const kind = bits.unsigned();
  if (kind === 0) {
    bits.unsigned();
  } else if (kind === 1) {
    bits.bit();
    bits.signed();
    bits.signed();
    const cycle = bits.unsigned();
    for (let n = 0; n < cycle; n += 1) {
      bits.signed();
    }
  }
}

/** Step over the reference frames, the picture's size and its cropping. */
function skipFrames(bits: Bits): void {
  bits.unsigned();
  bits.bit();
  bits.unsigned();
  bits.unsigned();
  if (bits.bit() === 0) {
    bits.bit();
  }
  bits.bit();
  if (bits.bit() === 1) {
    for (let n = 0; n < 4; n += 1) {
      bits.unsigned();
    }
  }
}

/**
 * Where `video_full_range_flag` is in a sequence parameter set (H.264 7.3.2.1.1
 * and its VUI, E.1.1), in bits from the start of `rbsp`, which begins at the NAL
 * header; null where the set has no such flag. Throws where the set ends before
 * it.
 */
function fullRangeFlag(rbsp: Uint8Array): number | null {
  const bits = new Bits(rbsp);
  bits.bits(8);
  const profile = bits.bits(8);
  bits.bits(16);
  bits.unsigned();
  if (WITH_CHROMA_FORMAT.has(profile)) {
    skipChromaFormat(bits);
  }
  bits.unsigned();
  skipOrderCount(bits);
  skipFrames(bits);
  // The VUI: the aspect ratio, the overscan, then the signal type.
  if (bits.bit() === 0) {
    return null;
  }
  if (bits.bit() === 1 && bits.bits(8) === 255) {
    bits.bits(32);
  }
  if (bits.bit() === 1) {
    bits.bit();
  }
  if (bits.bit() === 0) {
    return null;
  }
  bits.bits(3);
  return bits.at;
}

/** A NAL unit's payload with its emulation prevention bytes taken out. */
function unescaped(nal: Uint8Array): Uint8Array {
  const out = new Uint8Array(nal.length);
  let length = 0;
  let zeros = 0;
  for (const byte of nal) {
    if (zeros >= 2 && byte === 3) {
      zeros = 0;
      continue;
    }
    out[length] = byte;
    length += 1;
    zeros = byte === 0 ? zeros + 1 : 0;
  }
  return out.subarray(0, length);
}

/** A payload with emulation prevention bytes put in (H.264 7.4.1). */
function escaped(rbsp: Uint8Array): Uint8Array {
  const out = new Uint8Array(rbsp.length + (rbsp.length >> 1) + 1);
  let length = 0;
  let zeros = 0;
  for (const byte of rbsp) {
    if (zeros >= 2 && byte <= 3) {
      out[length] = 3;
      length += 1;
      zeros = 0;
    }
    out[length] = byte;
    length += 1;
    zeros = byte === 0 ? zeros + 1 : 0;
  }
  return out.subarray(0, length);
}

/**
 * A sequence parameter set saying limited range where `nal` says full; null
 * where it does not say full range, or cannot be read, and is left as it is.
 */
function sayingLimited(nal: Uint8Array): Uint8Array | null {
  const rbsp = unescaped(nal);
  try {
    const at = fullRangeFlag(rbsp);
    if (at === null) {
      return null;
    }
    const mask = 1 << (7 - (at & 7));
    const byte = rbsp[at >> 3];
    if (byte === undefined || (byte & mask) === 0) {
      return null;
    }
    rbsp[at >> 3] = byte & ~mask;
    return escaped(rbsp);
  } catch {
    return null;
  }
}

/** Where the next start code's `00 00 01` begins at or after `from`, or -1. */
function startCode(unit: Uint8Array, from: number): number {
  for (let at = from; at + 2 < unit.length; at += 1) {
    if (unit[at] === 0 && unit[at + 1] === 0 && unit[at + 2] === 1) {
      return at;
    }
  }
  return -1;
}

/**
 * `unit` with the sequence parameter set at `start`, whose next start code is at
 * `next`, saying limited range; null where the set is left as it is.
 */
function withSetLimited(
  unit: Uint8Array,
  start: number,
  next: number,
): { unit: Uint8Array; end: number } | null {
  // Zero bytes before a start code are its own, not the parameter set's.
  let end = next < 0 ? unit.length : next;
  while (end > start && unit[end - 1] === 0) {
    end -= 1;
  }
  const limited = sayingLimited(unit.subarray(start, end));
  if (!limited) {
    return null;
  }
  const rewritten = new Uint8Array(
    unit.length - (end - start) + limited.length,
  );
  rewritten.set(unit.subarray(0, start));
  rewritten.set(limited, start);
  rewritten.set(unit.subarray(end), start + limited.length);
  return { unit: rewritten, end: start + limited.length };
}

/**
 * An Annex B access unit with each sequence parameter set saying limited range:
 * `video_full_range_flag` cleared, and nothing else of the stream touched.
 * `unit` itself where it has none that says full range, which is every unit but
 * a keyframe. Parameter sets come before an access unit's slices, so the walk
 * ends at the first slice and costs a delta unit only its first few bytes.
 */
export function sayingLimitedRange(unit: Uint8Array): Uint8Array {
  let out = unit;
  let at = startCode(out, 0);
  while (at >= 0 && at + 3 < out.length) {
    const start = at + 3;
    const kind = out[start] & 0x1f;
    if (kind >= 1 && kind <= 5) {
      break;
    }
    at = startCode(out, start);
    const limited = kind === 7 ? withSetLimited(out, start, at) : null;
    if (limited) {
      out = limited.unit;
      at = startCode(out, limited.end);
    }
  }
  return out;
}
