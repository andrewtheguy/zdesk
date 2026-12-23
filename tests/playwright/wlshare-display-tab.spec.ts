// A `wlshare` session over two outputs, the second shown in a browser tab of its
// own (`/display/2`), opened from the session's page.
//
// Everything asserted is decided by the system and not by a machine's timing:
// where the drawer's link and the tab are, under the gateway's base path when it
// has one; that the tab's display socket names the second display and is sent
// its own picture, from wlshare's second connection; that the link finds the tab
// already open by its name rather than opening another; that another tab
// asking for the display is told it is in use; and that the tab is told, and
// says, when the session's page has gone and when it is back. Nothing here looks
// at a pixel.
//
// It needs a gateway whose local config names a live wlshare target asked for
// two outputs (`virtual_displays = 2`, wlshare on sway), served at the root or
// under a base path (tests/base-path-proxy):
//
//     ZDESK_PLAYWRIGHT_BASE_URL=http://127.0.0.1:6123/zdesk/ \
//     ZDESK_PLAYWRIGHT_USERNAME=admin \
//     ZDESK_PLAYWRIGHT_PASSWORD=… \
//     ZDESK_PLAYWRIGHT_WLSHARE_DISPLAYS_TARGET=sway2 \
//     bunx playwright test '/wlshare-display-tab\.spec\.ts$'
import { expect, type Page, test } from "@playwright/test";

import {
  BASE_URL,
  gatewayUrl,
  leaveSession,
  logInAndConnectTo,
} from "./support";

/// The opt-in, and the target name in one.
const TARGET = process.env.ZDESK_PLAYWRIGHT_WLSHARE_DISPLAYS_TARGET;

/// Everything a page's display sockets carried, by the display each one named.
interface Displays {
  /** Every control message's `type`, in arrival order, by display. */
  controlTypes: Map<number, string[]>;
  /** How many binary frames each display's sockets carried. */
  binary: Map<number, number>;
  /** Each `pageAway` a display's sockets carried, in arrival order. */
  pageAway: boolean[];
}

/// Watch every display socket a page opens. Registered before navigation.
function watchDisplays(page: Page): Displays {
  const seen: Displays = {
    controlTypes: new Map(),
    binary: new Map(),
    pageAway: [],
  };
  page.on("websocket", (ws) => {
    const url = gatewayUrl(ws.url());
    if (url.pathname !== "/ws/display") {
      return;
    }
    const display = Number(url.searchParams.get("display"));
    const types = seen.controlTypes.get(display) ?? [];
    seen.controlTypes.set(display, types);
    ws.on("framereceived", ({ payload }) => {
      if (typeof payload !== "string") {
        seen.binary.set(display, (seen.binary.get(display) ?? 0) + 1);
        return;
      }
      const message = JSON.parse(payload);
      if (typeof message.type === "string") {
        types.push(message.type);
      }
      if (message.type === "pageAway") {
        seen.pageAway.push(message.active);
      }
    });
  });
  return seen;
}

test.describe("a wlshare target over two outputs", () => {
  test.skip(
    !TARGET,
    "set ZDESK_PLAYWRIGHT_WLSHARE_DISPLAYS_TARGET=<target> against a gateway with a live wlshare target asked for two outputs",
  );

  test.afterEach(async ({ page }) => {
    await leaveSession(page);
  });

  test("shows the second output in a tab of its own, found again by its name", async ({
    page,
    context,
  }) => {
    test.setTimeout(90_000);
    await logInAndConnectTo(page, TARGET ?? "");
    const tabUrl = new URL("display/2", BASE_URL).toString();

    // All Displays is what two outputs start on, once wlshare lists the second
    // it was asked for: the first is here and the second is a tab's, which the
    // drawer links to, under the gateway's path.
    await page.getByRole("button", { name: "Open menu" }).click();
    // Named for the output, as wlshare names it (`Open HEADLESS-2 ↗`).
    const link = page.getByRole("link", { name: /^Open .+ ↗$/ });
    await expect(link).toHaveAttribute("href", tabUrl, { timeout: 20_000 });

    const opening = context.waitForEvent("page");
    await link.click();
    const tab = await opening;
    const seen = watchDisplays(tab);
    await tab.waitForURL(tabUrl);
    // The tab knows itself as the second display's: its socket names it, and
    // is sent that output's own size and picture.
    await expect
      .poll(() => seen.controlTypes.get(2) ?? [], { timeout: 20_000 })
      .toContain("resize");
    await expect
      .poll(() => seen.binary.get(2) ?? 0, { timeout: 20_000 })
      .toBeGreaterThan(0);
    expect([...seen.controlTypes.keys()]).toEqual([2]);
    await expect(tab.getByRole("alert")).toHaveCount(0);

    // The link again shows that tab: no other is opened, and it is not loaded
    // again.
    const loaded = await tab.evaluate(() => performance.timeOrigin);
    await link.click();
    await page.getByRole("button", { name: "Close menu" }).click();
    expect(context.pages()).toHaveLength(2);
    expect(await tab.evaluate(() => performance.timeOrigin)).toBe(loaded);

    // Another tab at the same address asks rather than takes.
    const other = await context.newPage();
    await other.goto(tabUrl);
    await expect(other.getByText("Display in use")).toBeVisible({
      timeout: 10_000,
    });
    await other.close();

    // The session's page goes, as a tab closed or a link dropped takes it: the
    // gateway keeps the session for it and the tab's display with it, and tells
    // the tab, which says so. The page comes back with the token it kept, and
    // the notice comes down.
    expect(seen.pageAway).toEqual([]);
    await page.goto("about:blank");
    await expect(tab.getByRole("alert")).toContainText(
      "The session's tab is closed or disconnected",
      { timeout: 10_000 },
    );
    expect(seen.pageAway).toEqual([true]);
    await page.goto(BASE_URL);
    await expect(tab.getByRole("alert")).toHaveCount(0, { timeout: 20_000 });
    expect(seen.pageAway).toEqual([true, false]);
    await expect(page.getByRole("button", { name: "Open menu" })).toBeVisible({
      timeout: 20_000,
    });
    await tab.close();
  });
});
