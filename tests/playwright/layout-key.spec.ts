// What the browser's own keyboard layout typed, read off the session socket: that
// each `key` frame the page sends carries the event's `KeyboardEvent.key` beside
// its `code`, so a wlshare target can be sent the character a QWERTZ or a Czech
// keyboard typed rather than the one a US keyboard types at that place.
//
// The events are Chromium's own, dispatched through the DevTools protocol with a
// `key` and a `code` no US keyboard pairs, which is what a layout this machine
// does not have looks like to the page. Everything asserted is a system decision:
// the frames the page sent, parsed by this file. It runs against whatever target
// the run is configured for: what the gateway sends the remote for them is the
// gateway's unit tests' (src/vnc_layout.rs), and the Mac's rule for Option is
// layoutKey.test.ts's, since this runs on no Mac.
import { type CDPSession, expect, type Page, test } from "@playwright/test";

import { gatewayUrl, leaveSession, logInAndConnect } from "./support";

interface Frame {
  code: string;
  pressed: boolean;
  key: string;
}

/// Every `key` frame the page sends on the session socket, in order. Registered
/// before navigation so nothing is missed.
function watchKeys(page: Page): Frame[] {
  const frames: Frame[] = [];
  page.on("websocket", (ws) => {
    if (gatewayUrl(ws.url()).pathname !== "/ws") {
      return;
    }
    ws.on("framesent", ({ payload }) => {
      if (typeof payload !== "string") {
        return;
      }
      const message: Record<string, unknown> = JSON.parse(payload);
      if (message.type === "key") {
        frames.push({
          code: message.code as string,
          pressed: message.pressed as boolean,
          key: message.key as string,
        });
      }
    });
  });
  return frames;
}

/// One key as a layout this machine does not have types it: down, then up.
async function typeOnLayout(
  cdp: CDPSession,
  code: string,
  key: string,
): Promise<void> {
  const text = [...key].length === 1 ? key : undefined;
  await cdp.send("Input.dispatchKeyEvent", {
    type: text === undefined ? "rawKeyDown" : "keyDown",
    code,
    key,
    text,
  });
  await cdp.send("Input.dispatchKeyEvent", { type: "keyUp", code, key });
}

const press = (frames: Frame[], code: string) =>
  frames.find((frame) => frame.code === code && frame.pressed);

test.describe("the layout's own key", () => {
  test.skip(
    ({ browserName }) => browserName !== "chromium",
    "the DevTools protocol dispatches the events",
  );

  test.afterEach(async ({ page }) => {
    await leaveSession(page);
  });

  test("a key goes out with what the layout typed beside its place", async ({
    page,
  }) => {
    const frames = watchKeys(page);
    await logInAndConnect(page);
    const cdp = await page.context().newCDPSession(page);

    // The desktop takes the keyboard in an effect, which a key typed the moment
    // it is on screen can beat: a QWERTZ keyboard's Z, where a US one has Y.
    await expect(async () => {
      await typeOnLayout(cdp, "KeyY", "z");
      expect(press(frames, "KeyY")).toEqual({
        code: "KeyY",
        pressed: true,
        key: "z",
      });
    }).toPass();

    // Czech ě, on the key a US keyboard types 2 with.
    await typeOnLayout(cdp, "Digit2", "ě");
    // A dead key, which types nothing of its own.
    await typeOnLayout(cdp, "Equal", "Dead");
    // A key with no character.
    await typeOnLayout(cdp, "Enter", "Enter");

    await expect.poll(() => press(frames, "Digit2")?.key).toBe("ě");
    await expect.poll(() => press(frames, "Equal")?.key).toBe("Dead");
    await expect.poll(() => press(frames, "Enter")?.key).toBe("Enter");
  });
});
