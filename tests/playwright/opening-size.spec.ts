// The size an RDP session that follows the window opens at: the size the page
// goes on to ask for, so the host is never asked for a second one straight after
// the logon. A Windows host shrinks windows to fit a desktop it is only passing
// through, and can leave them that small.
//
// Everything asserted is what the two ends said: the size the `connect` named, the
// size the page's `viewport` states once the session is up, and every size the
// gateway announced the desktop at. The browser's screen is larger than its window
// in each case, so a session opened at the screen shows as one.
//
// It needs a gateway whose local config names a live RDP host with the pipeline on
// and no `size`, as `egfx-passthrough.spec.ts` does, under the same opt-in:
//
//     ZDESK_PLAYWRIGHT_EGFX_TARGET=win \
//     bunx playwright test '/opening-size\.spec\.ts$'
import { type Browser, expect, test } from "@playwright/test";

import {
  gatewayUrl,
  leaveSession,
  logIn,
  returnToPicker,
  startTarget,
} from "./support";

const EGFX_TARGET = process.env.ZDESK_PLAYWRIGHT_EGFX_TARGET;

interface Size {
  w: number;
  h: number;
}

/// What the two ends said about the desktop's size.
interface Said {
  /** What the `connect` named. */
  connect: (Size & { scale: number })[];
  /** Every `viewport` the page sent. */
  viewports: Size[];
  /** Every size the desktop was announced at, in its pixels. */
  resizes: (Size & { scale: number })[];
}

const CLIENTS = [
  {
    // An odd width, which no RDP layout has: the desktop is the even one inside it.
    name: "a window on a 1x screen",
    viewport: { width: 1281, height: 860 },
    screen: { width: 1600, height: 1000 },
    density: 1,
    tablet: false,
    asks: { w: 1281, h: 860 },
  },
  {
    name: "a window on a Retina screen",
    viewport: { width: 1280, height: 860 },
    screen: { width: 1600, height: 1000 },
    density: 2,
    tablet: false,
    asks: { w: 1280, h: 860 },
  },
  {
    // Held in portrait, under a 24-point status bar: its screen in landscape,
    // less the bar.
    name: "a tablet",
    viewport: { width: 1032, height: 1352 },
    screen: { width: 1032, height: 1376 },
    density: 2,
    tablet: true,
    asks: { w: 1376, h: 1008 },
  },
];

async function open(browser: Browser, client: (typeof CLIENTS)[number]) {
  const context = await browser.newContext({
    viewport: client.viewport,
    screen: client.screen,
    deviceScaleFactor: client.density,
    hasTouch: client.tablet,
  });
  if (client.tablet) {
    // Playwright's touch screen has one touch point, and the page takes two for a
    // client that pinches.
    await context.addInitScript(() => {
      Object.defineProperty(navigator, "maxTouchPoints", { get: () => 5 });
    });
  }
  return context;
}

test.describe("the size a session opens at", () => {
  test.skip(
    !EGFX_TARGET,
    "set ZDESK_PLAYWRIGHT_EGFX_TARGET to a live RDP target with the pipeline on",
  );
  test.setTimeout(90_000);

  for (const client of CLIENTS) {
    test(`${client.name} opens the desktop at the size it asks for`, async ({
      browser,
    }) => {
      const context = await open(browser, client);
      const page = await context.newPage();
      try {
        const said: Said = { connect: [], viewports: [], resizes: [] };
        page.on("websocket", (socket) => {
          const path = gatewayUrl(socket.url()).pathname;
          if (path !== "/ws" && path !== "/ws/display") {
            return;
          }
          socket.on("framesent", ({ payload }) => {
            if (typeof payload !== "string") {
              return;
            }
            const msg = JSON.parse(payload);
            if (msg.type === "connect") {
              said.connect.push(msg.display);
            } else if (msg.type === "viewport") {
              said.viewports.push({ w: msg.w, h: msg.h });
            }
          });
          socket.on("framereceived", ({ payload }) => {
            if (typeof payload !== "string") {
              return;
            }
            const msg = JSON.parse(payload);
            if (msg.type === "resize") {
              said.resizes.push({ w: msg.w, h: msg.h, scale: msg.scale });
            }
          });
        });

        await logIn(page);
        if (
          !(await page
            .getByRole("heading", { name: "Pick a target" })
            .isVisible())
        ) {
          await returnToPicker(page);
        }
        said.connect.length = 0;
        said.viewports.length = 0;
        said.resizes.length = 0;
        await startTarget(page, EGFX_TARGET as string, {
          resize: !client.tablet,
        });

        // The host's own announcement of the desktop it opened, behind the
        // gateway's of the size it connected at.
        await expect
          .poll(() => said.resizes.length, { timeout: 45_000 })
          .toBeGreaterThanOrEqual(2);
        await expect.poll(() => said.viewports.length).toBeGreaterThan(0);

        const { asks, density } = client;
        expect(said.connect).toEqual([{ ...asks, scale: density * 100 }]);
        expect(said.viewports).toEqual([asks]);
        const pixels = {
          w: (asks.w * density) & ~1,
          h: asks.h * density,
          scale: density,
        };
        for (const resize of said.resizes) {
          expect(resize).toEqual(pixels);
        }

        if (client === CLIENTS[0]) {
          // Simulate entry and exit when fullscreenchange is the only signal.
          // Set the measured dimensions without triggering a window resize.
          const fullscreen = { w: 1600, h: 1000 };
          await page.evaluate(({ w, h }) => {
            Object.defineProperties(document.documentElement, {
              clientWidth: { configurable: true, value: w },
              clientHeight: { configurable: true, value: h },
            });
            document.dispatchEvent(new Event("fullscreenchange"));
          }, fullscreen);
          await expect.poll(() => said.viewports).toEqual([asks, fullscreen]);

          await page.evaluate(() => {
            Reflect.deleteProperty(document.documentElement, "clientWidth");
            Reflect.deleteProperty(document.documentElement, "clientHeight");
            document.dispatchEvent(new Event("fullscreenchange"));
          });
          await expect
            .poll(() => said.viewports)
            .toEqual([asks, fullscreen, asks]);
        }
      } finally {
        // Left whatever failed, so the next spec starts from the picker.
        try {
          await leaveSession(page);
        } finally {
          await context.close();
        }
      }
    });
  }
});
