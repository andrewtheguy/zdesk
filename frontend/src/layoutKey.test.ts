// Run with `bun test src/layoutKey.test.ts` from frontend/.
import assert from "node:assert/strict";
import { test } from "node:test";
import { layoutKey } from "./layoutKey.ts";

const event = (code: string, key: string, altKey = false) => ({
  code,
  key,
  altKey,
});

test("off a Mac, what the layout typed goes out as the browser reports it", () => {
  // A QWERTZ keyboard's Z, Czech ě, and Windows' AltGr and the € typed under it.
  assert.equal(layoutKey(event("KeyY", "z"), false), "z");
  assert.equal(layoutKey(event("Digit2", "ě"), false), "ě");
  assert.equal(
    layoutKey(event("AltRight", "AltGraph", true), false),
    "AltGraph",
  );
  assert.equal(layoutKey(event("KeyE", "€", true), false), "€");
  // Alt does not change the character there, so Alt-F is reported as f.
  assert.equal(layoutKey(event("KeyF", "f", true), false), "f");
});

test("on a Mac, Option is the layout's level key", () => {
  assert.equal(layoutKey(event("AltLeft", "Alt", true), true), "AltGraph");
  assert.equal(layoutKey(event("AltRight", "Alt", true), true), "AltGraph");
});

test("on a Mac, an ASCII character typed with Option is reported", () => {
  // A German Mac's @ is Option-L.
  assert.equal(layoutKey(event("KeyL", "@", true), true), "@");
});

test("on a Mac, any other key typed with Option is reported as no character", () => {
  // A US Mac's Option-F, Option-Space and the dead key of Option-E.
  assert.equal(layoutKey(event("KeyF", "ƒ", true), true), "");
  assert.equal(layoutKey(event("Space", " ", true), true), "");
  assert.equal(layoutKey(event("KeyE", "Dead", true), true), "");
  assert.equal(layoutKey(event("ArrowLeft", "ArrowLeft", true), true), "");
});

test("on a Mac without Option, what the layout typed goes out", () => {
  assert.equal(layoutKey(event("KeyY", "z"), true), "z");
  assert.equal(layoutKey(event("Quote", "ä"), true), "ä");
});
