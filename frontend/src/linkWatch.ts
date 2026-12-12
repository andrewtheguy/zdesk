import type { ClientMsg } from "./protocol.ts";

/// How often the page asks the gateway whether what it sends is arriving.
export const PING_EVERY_MS = 1000;

/// How long a ping may go unanswered before the link is said to have stopped.
/// Long enough that a link which hiccups says nothing, and short enough that the
/// second click at a desktop that did not answer the first is not sent after it.
export const UNANSWERED_MS = 5000;

export interface LinkWatch {
  /// The gateway's pong, which answers every ping up to `n`: the socket is
  /// ordered, and the gateway answers the newest it has.
  pong(n: number): void;
  /// Stop asking. What was asked is forgotten, and a link said to have stopped
  /// is said to be back: the page no longer has an opinion.
  stop(): void;
}

/// The page's own check on the socket its input leaves by.
///
/// A link that stops does not close its socket. The browser answers the gateway's
/// WebSocket pings below the page, where no script sees them, and a still desktop
/// sends nothing either, so the last picture stays up and looks alive while every
/// click goes nowhere. The page therefore asks for itself: a `ping` every
/// `PING_EVERY_MS`, and a link is `stopped` once the oldest one still unanswered
/// is older than `limit`.
///
/// It goes on asking while it waits, and the link is back when a ping is
/// answered inside `limit`: a pong that took longer says only that the link
/// carries something, as slowly as when it was said to have stopped, and input
/// let through on that would pile up the same. The pings of a long wait arrive
/// together when the link returns, and the newest of them is the one answered in
/// time. A hidden page asks nothing and concludes nothing: its timers are
/// throttled, and nobody is clicking at it.
///
/// The link is found stopped on a tick and not on a pong, so `limit` is good to
/// one interval: an answer that comes just past it, before the next tick, stops
/// nothing, and lifts nothing either.
///
/// `send` returns whether the socket took the ping. One that did not is closed or
/// closing, which the connection's own lifecycle reports, so the watch starts
/// over. `schedule` runs `tick` at each interval until the function it returns is
/// called, and is a test's to crank by hand.
export function watchLink(opts: {
  send: (msg: ClientMsg) => boolean;
  onChange: (stopped: boolean) => void;
  hidden?: () => boolean;
  now?: () => number;
  schedule?: (tick: () => void) => () => void;
  limit?: number;
}): LinkWatch {
  const {
    send,
    onChange,
    hidden = () => document.hidden,
    now = () => performance.now(),
    schedule = (tick) => {
      const timer = setInterval(tick, PING_EVERY_MS);
      return () => clearInterval(timer);
    },
    limit = UNANSWERED_MS,
  } = opts;
  let pending: { n: number; at: number }[] = [];
  let next = 1;
  let stopped = false;

  const say = (is: boolean) => {
    if (is !== stopped) {
      stopped = is;
      onChange(is);
    }
  };

  const tick = () => {
    if (hidden()) {
      return;
    }
    const oldest = pending[0];
    if (oldest !== undefined && now() - oldest.at >= limit) {
      say(true);
    }
    const n = next;
    if (send({ type: "ping", n })) {
      next += 1;
      pending.push({ n, at: now() });
    } else {
      pending = [];
      say(false);
    }
  };

  const cancel = schedule(tick);

  return {
    pong(n) {
      const newest = pending.filter((ping) => ping.n <= n).at(-1);
      pending = pending.filter((ping) => ping.n > n);
      if (newest !== undefined && now() - newest.at < limit) {
        say(false);
      }
    },
    stop() {
      cancel();
      pending = [];
      say(false);
    },
  };
}
