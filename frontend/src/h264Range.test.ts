// An RDP host's H.264 handed over saying limited range: each sequence parameter
// set's full-range flag cleared, and nothing else of the unit touched. What a
// set reads as with the flag cleared is FFmpeg's answer, not this page's: each
// pair below is a set as its encoder wrote it and as FFmpeg's `h264_metadata`
// bitstream filter rewrote it with `video_full_range_flag=0`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { sayingLimitedRange } from "./h264Range.ts";

const SETS = [
  {
    name: "a Windows host's, Main profile, picture order count type 2",
    full: "274d00209590050065b0144804c4b4011e1a30046d0e1924",
    limited: "274d00209590050065b0140804c4b4011e1a30046d0e1924",
  },
  {
    name: "x264's High profile, picture order count type 0",
    full: "6764000aacd9447b016c80000003008000001e078912cb",
    limited: "6764000aacd9447b016880000003008000001e078912cb",
  },
  {
    name: "x264's High 4:4:4 Predictive",
    full: "67f4000a919b288f602d90000003001000000303c0f1225960",
    limited: "67f4000a919b288f602d10000003001000000303c0f1225960",
  },
  {
    name: "x264's Main profile, cropped, an aspect ratio written out",
    full: "674d400ad905279a23ff000700036c80000003008000001e07891324",
    limited: "674d400ad905279a23ff000700036880000003008000001e07891324",
  },
  {
    // x264's High profile set with scaling lists put into it, the first whole
    // and the seventh ending early.
    name: "High profile with scaling lists",
    full: "6764000aad90f14c761148c5881a0880cb6511ec05b2000003000200000300781e244b2c",
    limited:
      "6764000aad90f14c761148c5881a0880cb6511ec05a2000003000200000300781e244b2c",
  },
];

const bytes = (hex: string) =>
  Uint8Array.from(hex.match(/../g) ?? [], (pair) => Number.parseInt(pair, 16));

const hex = (data: Uint8Array) =>
  Array.from(data, (byte) => byte.toString(16).padStart(2, "0")).join("");

/** NAL units behind start codes of four bytes, as a host sends them. */
const unit = (...nals: Uint8Array[]) =>
  Uint8Array.from(nals.flatMap((nal) => [0, 0, 0, 1, ...nal]));

const DELIMITER = bytes("0910");
const PICTURE_SET = bytes("28ee3c80");
// A slice that holds what would read as a start code and a parameter set, were
// the walk to go on into it.
const KEY_SLICE = bytes(`6588840000016742${SETS[0].full}`);
const DELTA_SLICE = bytes("419a263f");

for (const set of SETS) {
  test(`a keyframe goes to the decoder saying limited range: ${set.name}`, () => {
    const key = unit(DELIMITER, bytes(set.full), PICTURE_SET, KEY_SLICE);
    assert.equal(
      hex(sayingLimitedRange(key)),
      hex(unit(DELIMITER, bytes(set.limited), PICTURE_SET, KEY_SLICE)),
    );
  });
}

test("a unit with nothing saying full range is handed over as it is", () => {
  for (const same of [
    unit(DELIMITER, DELTA_SLICE),
    unit(DELIMITER, bytes(SETS[0].limited), PICTURE_SET, KEY_SLICE),
    // A parameter set with no VUI: the host's, ended before it.
    unit(DELIMITER, bytes("274d0020959005006590"), PICTURE_SET, KEY_SLICE),
    // One that ends before its flag, and one that is no parameter set at all.
    unit(DELIMITER, bytes(SETS[0].full.slice(0, 20)), PICTURE_SET),
    unit(DELIMITER, bytes("67"), PICTURE_SET),
    new Uint8Array(0),
    bytes("000001"),
  ]) {
    assert.equal(sayingLimitedRange(same), same);
  }
});

test("every parameter set before the first slice is rewritten, behind start codes of either length", () => {
  const [first, second] = SETS;
  const key = Uint8Array.from([
    ...[0, 0, 1, ...bytes(first.full)],
    ...[0, 0, 0, 1, ...PICTURE_SET],
    ...[0, 0, 1, ...bytes(second.full)],
    ...[0, 0, 1, ...KEY_SLICE],
  ]);
  const before = hex(key);
  assert.equal(
    hex(sayingLimitedRange(key)),
    hex(
      Uint8Array.from([
        ...[0, 0, 1, ...bytes(first.limited)],
        ...[0, 0, 0, 1, ...PICTURE_SET],
        ...[0, 0, 1, ...bytes(second.limited)],
        ...[0, 0, 1, ...KEY_SLICE],
      ]),
    ),
  );
  assert.equal(hex(key), before, "the unit handed in is not written to");
});

test("a parameter set that ends the unit is rewritten too", () => {
  assert.equal(
    hex(sayingLimitedRange(unit(DELIMITER, bytes(SETS[0].full)))),
    hex(unit(DELIMITER, bytes(SETS[0].limited))),
  );
});
