// The page's check on its own link, over a hand-cranked clock: when a link is
// said to have stopped, when it is said to be back, and what is asked meanwhile.
//
// Run with `bun test src/linkWatch.test.ts` from frontend/.
import assert from "node:assert/strict";
import { test } from "node:test";
import { UNANSWERED_MS, watchLink } from "./linkWatch.ts";

/// A watch whose clock and ticks are the test's, with what it sent and said.
function watched(opts: { open?: () => boolean; hidden?: () => boolean } = {}) {
  let clock = 0;
  let tick = () => {};
  let cancelled = false;
  const pings: number[] = [];
  const said: boolean[] = [];
  const watch = watchLink({
    send(msg) {
      if (opts.open && !opts.open()) {
        return false;
      }
      assert.equal(msg.type, "ping");
      pings.push((msg as { n: number }).n);
      return true;
    },
    onChange: (stopped) => said.push(stopped),
    hidden: opts.hidden ?? (() => false),
    now: () => clock,
    schedule(run) {
      tick = run;
      return () => {
        cancelled = true;
      };
    },
  });
  return {
    watch,
    pings,
    said,
    cancelled: () => cancelled,
    /// A second passes, and the watch looks.
    second() {
      clock += 1000;
      tick();
    },
  };
}

test("a link that answers is never said to have stopped", () => {
  const w = watched();
  for (let i = 0; i < 30; i += 1) {
    w.second();
    w.watch.pong(w.pings.at(-1) as number);
  }
  assert.equal(w.pings.length, 30);
  assert.deepEqual(w.said, []);
});

test("an unanswered ping stops the link at the limit, and it is still asked", () => {
  const w = watched();
  const seconds = UNANSWERED_MS / 1000;
  for (let i = 0; i < seconds; i += 1) {
    w.second();
  }
  assert.deepEqual(w.said, [], "the oldest ping is not yet at the limit");
  w.second();
  assert.deepEqual(w.said, [true]);
  const asked = w.pings.length;
  for (let i = 0; i < 60; i += 1) {
    w.second();
  }
  assert.equal(w.pings.length, asked + 60, "a ping a second all the while");
  assert.deepEqual(w.said, [true], "and it is said once");
});

test("the link is back when the pings of the wait are answered together", () => {
  const w = watched();
  for (let i = 0; i < 20; i += 1) {
    w.second();
  }
  assert.deepEqual(w.said, [true]);
  // The first pong answers a ping twenty seconds old, which is no news.
  w.watch.pong(w.pings[0]);
  assert.deepEqual(w.said, [true]);
  // The newest was sent this second.
  w.watch.pong(w.pings.at(-1) as number);
  assert.deepEqual(w.said, [true, false]);
  for (let i = 0; i < 30; i += 1) {
    w.second();
    w.watch.pong(w.pings.at(-1) as number);
  }
  assert.deepEqual(w.said, [true, false]);
});

// Each pong is its own ping's, `behind` seconds after it was sent.
for (const behind of [5, 6, 9]) {
  test(`a link that answers each ping ${behind} seconds late stays stopped`, () => {
    const w = watched();
    for (let i = 0; i < 60; i += 1) {
      w.second();
      const answered = w.pings.length - 1 - behind;
      if (answered >= 0) {
        w.watch.pong(w.pings[answered]);
      }
    }
    assert.deepEqual(w.said, [true]);
  });
}

test("a link that answers each ping four seconds late is never stopped", () => {
  const w = watched();
  for (let i = 0; i < 60; i += 1) {
    w.second();
    const answered = w.pings.length - 1 - 4;
    if (answered >= 0) {
      w.watch.pong(w.pings[answered]);
    }
  }
  assert.deepEqual(w.said, []);
});

test("a hidden page asks nothing and concludes nothing", () => {
  let hidden = false;
  const w = watched({ hidden: () => hidden });
  w.second();
  hidden = true;
  for (let i = 0; i < 60; i += 1) {
    w.second();
  }
  assert.equal(w.pings.length, 1);
  assert.deepEqual(w.said, []);
  // Shown again with that ping still out, which by now says the link stopped.
  hidden = false;
  w.second();
  assert.deepEqual(w.said, [true]);
});

test("a socket that takes no ping starts the watch over", () => {
  let open = true;
  const w = watched({ open: () => open });
  w.second();
  w.second();
  open = false;
  for (let i = 0; i < 60; i += 1) {
    w.second();
  }
  assert.deepEqual(w.said, [], "the pings out went with the socket");
});

test("stopping the watch takes back what it said", () => {
  const w = watched();
  for (let i = 0; i <= UNANSWERED_MS / 1000; i += 1) {
    w.second();
  }
  assert.deepEqual(w.said, [true]);
  w.watch.stop();
  assert.deepEqual(w.said, [true, false]);
  assert.ok(w.cancelled());
});
