// The automatic clipboard sync's memory, driven as the hook drives it: a remote
// push is `received` and, when written to this browser's clipboard, `written`, as
// the Clipboard panel's Copy is; a value read on focus is `read`, and goes out
// when that says so; the panel's Send is `sent`.
//
// Run with `bun test src/clipboardSync.test.ts` from frontend/.
import assert from "node:assert/strict";
import { test } from "node:test";
import { ClipboardSync } from "./clipboardSync.ts";

// A remote push that is written, as it is with the page focused in a browser
// that allows the write.
function pushWritten(sync: ClipboardSync, text: string): boolean {
  const write = sync.received(text);
  if (write) {
    sync.written(text);
  }
  return write;
}

test("a panel Send is not undone by the old clipboard on the next focus", () => {
  const sync = new ClipboardSync();
  assert.equal(pushWritten(sync, "X"), true);
  sync.sent("Y");
  // Nothing copied here since: this browser's clipboard still holds X.
  assert.equal(sync.read("X"), false);
});

test("a panel Copy, then a Send, is not undone by the copied text on the next focus", () => {
  const sync = new ClipboardSync();
  assert.equal(sync.read("A"), true);
  assert.equal(sync.received("X"), true); // the automatic write is refused
  sync.written("X"); // the panel's Copy puts X on this browser's clipboard
  sync.sent("Y"); // the panel's Send
  assert.equal(sync.read("X"), false);
});

test("a panel Send echoed back by the server is not written", () => {
  const sync = new ClipboardSync();
  sync.sent("Y");
  assert.equal(sync.received("Y"), false);
});

test("a remote copy is written, and not sent back on the next focus", () => {
  const sync = new ClipboardSync();
  assert.equal(pushWritten(sync, "X"), true);
  assert.equal(sync.read("X"), false);
});

test("a copy here goes out once, and not again while nothing new is copied", () => {
  const sync = new ClipboardSync();
  assert.equal(sync.read("A"), true);
  assert.equal(sync.read("A"), false);
});

test("a server echoing a value the sync sent is not written", () => {
  const sync = new ClipboardSync();
  assert.equal(sync.read("A"), true);
  assert.equal(sync.received("A"), false);
});

test("the same remote push twice is written once", () => {
  const sync = new ClipboardSync();
  assert.equal(pushWritten(sync, "X"), true);
  assert.equal(sync.received("X"), false);
});

test("the remote copying its old value again after a copy here went out is written", () => {
  const sync = new ClipboardSync();
  pushWritten(sync, "X");
  assert.equal(sync.read("Y"), true);
  assert.equal(pushWritten(sync, "X"), true);
  assert.equal(sync.read("X"), false);
});

test("text sent, then a remote copy written here, then that text copied here again goes out", () => {
  const sync = new ClipboardSync();
  assert.equal(sync.read("A"), true);
  assert.equal(pushWritten(sync, "B"), true);
  assert.equal(sync.read("A"), true);
});

test("after a remote copy this browser refused to write, the old value is held back", () => {
  // The browser may still hold A, which would overwrite the remote's newer B.
  const sync = new ClipboardSync();
  assert.equal(sync.read("A"), true);
  assert.equal(sync.received("B"), true); // the write is attempted and refused
  assert.equal(sync.read("A"), false);
  // Something else copied here still goes out.
  assert.equal(sync.read("C"), true);
});

test("text the remote already holds is not sent again", () => {
  const sync = new ClipboardSync();
  sync.received("X"); // refused, so this browser's clipboard is unknown
  assert.equal(sync.read("X"), false);
});

test("an empty clipboard seen between shows the old value was copied again", () => {
  const sync = new ClipboardSync();
  sync.written("A"); // the panel's Copy
  sync.sent("B"); // the panel's Send
  assert.equal(sync.read(""), false); // cleared, or an image copied
  assert.equal(sync.read("A"), true);
});

test("a value over the limit seen between shows the old value was copied again", () => {
  const sync = new ClipboardSync();
  sync.written("A");
  sync.sent("B");
  assert.equal(sync.read("huge", false), false);
  assert.equal(sync.read("huge", false), false);
  assert.equal(sync.read("A"), true);
});

test("an empty remote push between shows the old value was copied again", () => {
  const sync = new ClipboardSync();
  sync.sent("A"); // the panel's Send
  sync.written("B"); // the panel's Copy
  assert.equal(sync.received(""), false); // an oversized or non-text copy
  assert.equal(sync.received("A"), true);
});

test("an empty value is never written or sent", () => {
  const sync = new ClipboardSync();
  assert.equal(sync.received(""), false);
  assert.equal(sync.read(""), false);
});

test("reset forgets both clipboards", () => {
  const sync = new ClipboardSync();
  pushWritten(sync, "X");
  assert.equal(sync.read("A"), true);
  sync.reset();
  assert.equal(sync.read("A"), true);
  sync.reset();
  assert.equal(sync.received("X"), true);
});

test("a read that began before a remote copy was written is dropped, and a later copy here goes out", () => {
  const sync = new ClipboardSync();
  const ticket = sync.startRead(); // read starts; this browser still holds A
  pushWritten(sync, "B");
  assert.equal(sync.read("A", true, ticket), false);
  assert.equal(sync.read("A"), true); // A copied here afterwards
});

test("a read that began before a panel Send is dropped", () => {
  const sync = new ClipboardSync();
  const ticket = sync.startRead();
  sync.sent("B");
  assert.equal(sync.read("A", true, ticket), false);
  assert.equal(sync.read("A"), true);
});

test("a read that began before a reset is dropped", () => {
  const sync = new ClipboardSync();
  const ticket = sync.startRead();
  sync.reset();
  assert.equal(sync.read("A", true, ticket), false);
});

test("a read is kept when nothing changed while it waited, or the remote only echoed", () => {
  const sync = new ClipboardSync();
  pushWritten(sync, "X");
  const ticket = sync.startRead();
  assert.equal(sync.received("X"), false); // echo: no change
  assert.equal(sync.read("A", true, ticket), true);
});

test("of two overlapping reads finishing in reverse order, the older one is dropped", () => {
  const sync = new ClipboardSync();
  const first = sync.startRead(); // this browser holds A
  const second = sync.startRead(); // B copied here, read again
  assert.equal(sync.read("B", true, second), true);
  assert.equal(sync.read("A", true, first), false);
  assert.equal(sync.read("B"), false); // B stays the last known
});

test("of two overlapping reads finishing in order, the newer one is still taken", () => {
  const sync = new ClipboardSync();
  pushWritten(sync, "A");
  const first = sync.startRead(); // both clipboards hold A
  const second = sync.startRead(); // B copied here, read again
  assert.equal(sync.read("A", true, first), false); // unchanged
  assert.equal(sync.read("B", true, second), true);
});

test("of two overlapping reads finishing in order, both copies here go out", () => {
  const sync = new ClipboardSync();
  const first = sync.startRead(); // A copied here
  const second = sync.startRead(); // B copied here, read again
  assert.equal(sync.read("A", true, first), true);
  assert.equal(sync.read("B", true, second), true);
});

test("a write that succeeds within its connection is recorded", () => {
  const sync = new ClipboardSync();
  assert.equal(sync.received("A"), true);
  const written = sync.startWrite();
  written("A");
  assert.equal(sync.read("A"), false); // the page's own write, not a copy here
});

test("a write that succeeds after a reset is not recorded against the next connection", () => {
  const sync = new ClipboardSync();
  assert.equal(sync.received("A"), true);
  const written = sync.startWrite();
  sync.reset();
  written("A");
  assert.equal(sync.read("A"), true); // the next connection is given it
});
