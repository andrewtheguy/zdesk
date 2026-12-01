// The page speaks the language its gateway's config names, from the first screen:
// `/api/config` says it, the document's `lang` follows, and the login form is in
// it before anybody has logged in. The browser's own language plays no part.
//
// The expected words are written here rather than read from the page's tables, so
// a table that said the wrong thing would not agree with itself.
//
// It needs a gateway whose config sets `[server].language`, named to the spec:
//
//     # tmp/qa_language.toml: [server] language = "zh-TW", and one target
//     cargo run -- serve --config tmp/qa_language.toml
//     ZDESK_PLAYWRIGHT_LANGUAGE=zh-TW bunx playwright test '/language\.spec\.ts$'
import { expect, test } from "@playwright/test";

import { BASE_URL, leaveSession } from "./support";

const LANGUAGE = process.env.ZDESK_PLAYWRIGHT_LANGUAGE;

/// The login form's words in each language.
const LOGIN: Record<string, { username: string; password: string; submit: string }> =
  {
    en: { username: "Username", password: "Password", submit: "Log in" },
    "zh-CN": { username: "用户名", password: "密码", submit: "登录" },
    "zh-TW": { username: "使用者名稱", password: "密碼", submit: "登入" },
  };

test.beforeEach(() => {
  test.skip(
    LANGUAGE === undefined,
    "set ZDESK_PLAYWRIGHT_LANGUAGE=<en|zh-CN|zh-TW>: the gateway's [server].language",
  );
});

test.afterEach(async ({ page }) => {
  await leaveSession(page);
});

test("the gateway's language is the page's from the login screen", async ({
  page,
  request,
}) => {
  const words = LOGIN[LANGUAGE ?? ""];
  expect(words, `a language the page has: ${LANGUAGE}`).toBeDefined();

  const config = await request.get(new URL("api/config", BASE_URL).toString());
  expect(config.ok()).toBe(true);
  expect((await config.json()).language).toBe(LANGUAGE);

  // A browser that asks for another language changes nothing.
  await page.setExtraHTTPHeaders({ "Accept-Language": "fr-FR,fr;q=0.9" });
  await page.goto(BASE_URL);
  await expect(page.locator("html")).toHaveAttribute("lang", LANGUAGE ?? "");
  await expect(page.getByLabel(words.username)).toBeVisible();
  await expect(page.getByLabel(words.password)).toBeVisible();
  await expect(page.getByRole("button", { name: words.submit })).toBeVisible();
});
