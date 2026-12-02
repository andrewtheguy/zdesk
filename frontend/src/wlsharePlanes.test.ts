// When wlshare's three planes make a picture to draw: once every plane has been
// uploaded since the keyframe it starts from, Y's keyframe starting them again.
//
// Run with `bun test src/wlsharePlanes.test.ts` from frontend/.
import assert from "node:assert/strict";
import { test } from "node:test";
import { placedAfter } from "./wlsharePlanes.ts";

test("a picture is every plane uploaded since its keyframe", () => {
  // A keyframe: Y starts the planes again, U and V join them.
  let placed = placedAfter(0b111, 0, true);
  assert.equal(placed, 0b001);
  placed = placedAfter(placed, 1, true);
  placed = placedAfter(placed, 2, true);
  assert.equal(placed, 0b111);
  // A frame of Y alone, or of Y and V, keeps the planes held.
  assert.equal(placedAfter(placed, 0, false), 0b111);
  assert.equal(placedAfter(placedAfter(placed, 0, false), 2, false), 0b111);
  // A plane with none before it is no picture yet.
  assert.equal(placedAfter(0, 0, false), 0b001);
  assert.equal(placedAfter(0b001, 2, false), 0b101);
});
