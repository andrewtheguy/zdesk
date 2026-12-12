// A notice over the desktop holds input back: while the gateway's `resizing`,
// `screenUnavailable` or `hostSilent` is true the page sends the remote no key,
// and a key held when the notice went up is released. So does a link to the
// gateway that has stopped answering the page's pings, which is the page's own
// finding and says so under the same cover.
//
// The gateway's word is the test's own. The session socket is passed through this
// file, which keeps the gateway's word on each notice from the page and says them
// itself, so when the notice is up is decided here and not by a Mac's display
// settling or a host's heartbeat. That makes it run against whatever target the
// run is configured for: the page follows the word and never asks which engine
// said it. The link stops the same way: this file keeps the gateway's pongs from
// the page, and answers its pings itself when the link is to be back.
//
// Everything asserted is a system decision: the `key` frames the page sent, parsed
// by this file, and whether the notice is in the DOM. The order of the frames is
// the proof, never how long anything took.
import { expect, type Page, test, type WebSocketRoute } from "@playwright/test";

import { gatewayUrl, leaveSession, logInAndConnect } from "./support";

type Notice = "resizing" | "screenUnavailable" | "hostSilent";
const NOTICES: Record<Notice, string> = {
  resizing: "Resizing…",
  screenUnavailable: "Screen not available",
  hostSilent: "The remote is not responding",
};
const LINK_STOPPED = "The gateway is not responding";

interface Key {
  code: string;
  pressed: boolean;
}

const down = (code: string): Key => ({ code, pressed: true });
const up = (code: string): Key => ({ code, pressed: false });

interface Session {
  /// Every `key` frame the page sent on the session socket, in order.
  keys: Key[];
  /// Say `notice` to the page as the gateway would.
  say: (notice: Notice, active: boolean) => void;
  /// The numbers of the pings the page sent, in order, and of the pongs the
  /// gateway answered them with.
  pings: number[];
  pongs: number[];
  /// Stop the link as the page sees it, the gateway's pongs kept from it, or
  /// bring it back, every ping it sent answered.
  stop: (stopped: boolean) => void;
}

/// Pass the session socket through, recording the keys the page sends and
/// replacing the gateway's word on both notices with this spec's. Registered
/// before navigation so nothing is missed.
async function holdSession(page: Page): Promise<Session> {
  const keys: Key[] = [];
  const pings: number[] = [];
  const pongs: number[] = [];
  let stopped = false;
  let toPage: WebSocketRoute | null = null;
  const page_ = (): WebSocketRoute => {
    if (!toPage) {
      throw new Error("the page has opened no session socket");
    }
    return toPage;
  };
  await page.routeWebSocket(
    (url) => gatewayUrl(url.href).pathname === "/ws",
    (ws) => {
      const server = ws.connectToServer();
      toPage = ws;
      ws.onMessage((payload) => {
        if (typeof payload === "string") {
          const message: Record<string, unknown> = JSON.parse(payload);
          if (message.type === "key") {
            keys.push({
              code: message.code as string,
              pressed: message.pressed as boolean,
            });
          }
          if (message.type === "ping") {
            pings.push(message.n as number);
          }
        }
        server.send(payload);
      });
      // Whether the gateway's word is kept from the page: a notice's always,
      // and its pong while the link is stopped.
      const kept = (payload: string): boolean => {
        const message: Record<string, unknown> = JSON.parse(payload);
        if (message.type === "pong") {
          pongs.push(message.n as number);
          return stopped;
        }
        return typeof message.type === "string" && message.type in NOTICES;
      };
      server.onMessage((payload) => {
        if (typeof payload !== "string" || !kept(payload)) {
          ws.send(payload);
        }
      });
    },
  );
  return {
    keys,
    say: (notice, active) => {
      page_().send(JSON.stringify({ type: notice, active }));
    },
    pings,
    pongs,
    stop: (stop) => {
      stopped = stop;
      if (!stop) {
        page_().send(JSON.stringify({ type: "pong", n: pings.at(-1) ?? 0 }));
      }
    },
  };
}

/// Press and release `key` until the page has sent it: the desktop takes the
/// keyboard in an effect, which a key typed the moment it is on screen can beat.
async function typeUntilSent(
  page: Page,
  keys: Key[],
  key: string,
  code: string,
): Promise<void> {
  await expect(async () => {
    await page.keyboard.press(key);
    expect(keys).toContainEqual(down(code));
  }).toPass();
}

/// Tap `name` on the soft keyboard, which the menu keeps in reach above a notice,
/// and put the keyboard away again.
async function tapSoftKey(page: Page, name: string): Promise<void> {
  await page.getByRole("button", { name: "Open menu" }).click();
  await page
    .getByRole("button", { name: "Soft keyboard", exact: true })
    .click();
  await page.getByRole("button", { name, exact: true }).click();
  await page.getByRole("button", { name: "Close soft keyboard" }).click();
}

test.describe("a notice over the desktop", () => {
  test.afterEach(async ({ page }) => {
    await leaveSession(page);
  });

  for (const notice of Object.keys(NOTICES) as Notice[]) {
    test(`${notice} releases what was held and sends no key until it lifts`, async ({
      page,
    }) => {
      const { keys, say } = await holdSession(page);
      await logInAndConnect(page);
      const shown = page.getByText(NOTICES[notice]);
      await expect(shown).toBeHidden();
      await typeUntilSent(page, keys, "a", "KeyA");

      // Held into the notice: the release is the page's, not the keyboard's.
      await page.keyboard.down("Shift");
      await expect.poll(() => keys).toContainEqual(down("ShiftLeft"));
      say(notice, true);
      await expect(shown).toBeVisible();
      await expect.poll(() => keys.at(-1)).toEqual(up("ShiftLeft"));
      const before = keys.length;

      // That release is the listeners coming off, so these go nowhere, and the
      // menu's keys with them.
      await page.keyboard.up("Shift");
      await page.keyboard.press("b");
      await tapSoftKey(page, "b");

      say(notice, false);
      await expect(shown).toBeHidden();
      await typeUntilSent(page, keys, "c", "KeyC");
      const after = keys.slice(before).map((key) => key.code);
      expect(after).not.toContain("KeyB");
      expect(after).not.toContain("ShiftLeft");
    });
  }

  test("a link that stops answering pings does the same, and is asked all the while", async ({
    page,
  }) => {
    const { keys, pings, pongs, stop } = await holdSession(page);
    await logInAndConnect(page);
    const shown = page.getByText(LINK_STOPPED);
    await typeUntilSent(page, keys, "a", "KeyA");
    // The page asks while a desktop is up, the gateway answers each ping by its
    // number, and an answered link says nothing.
    await expect.poll(() => pings.length).toBeGreaterThan(1);
    await expect.poll(() => pongs.length).toBeGreaterThan(1);
    expect(pings).toEqual(expect.arrayContaining(pongs));
    await expect(shown).toBeHidden();

    await page.keyboard.down("Shift");
    await expect.poll(() => keys).toContainEqual(down("ShiftLeft"));
    stop(true);
    await expect(shown).toBeVisible({ timeout: 15_000 });
    await expect.poll(() => keys.at(-1)).toEqual(up("ShiftLeft"));
    const before = keys.length;

    await page.keyboard.up("Shift");
    await page.keyboard.press("b");
    await tapSoftKey(page, "b");

    // It goes on asking: a ping answered in time is what says the link is back.
    const asked = pings.length;
    await expect.poll(() => pings.length).toBeGreaterThan(asked);
    stop(false);
    await expect(shown).toBeHidden();
    await typeUntilSent(page, keys, "c", "KeyC");
    const after = keys.slice(before).map((key) => key.code);
    expect(after).not.toContain("KeyB");
    expect(after).not.toContain("ShiftLeft");
  });
});
