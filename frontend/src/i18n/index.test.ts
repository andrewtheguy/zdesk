// The three tables held together: the same keys, the same placeholders in each
// key's text, and `t` filling them in the language the gateway chose.

import assert from "node:assert/strict";
import { afterEach, test } from "node:test";

import { en } from "./en.ts";
import {
  fill,
  isLanguage,
  LANGUAGES,
  language,
  type MessageKey,
  setLanguage,
  t,
  textsOf,
} from "./index.ts";
import { zhCN } from "./zh-CN.ts";
import { zhTW } from "./zh-TW.ts";

const KEYS = Object.keys(en) as MessageKey[];

function placeholders(text: string): string[] {
  return [...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();
}

afterEach(() => setLanguage("en"));

test("every table has exactly the English keys", () => {
  // The types already say so; this says it of the objects the page loads.
  for (const [name, table] of [
    ["zh-CN", zhCN],
    ["zh-TW", zhTW],
  ] as const) {
    assert.deepEqual(Object.keys(table).sort(), [...KEYS].sort(), name);
  }
});

test("every key's placeholders are the same in every language", () => {
  for (const key of KEYS) {
    const texts = textsOf(key);
    const want = placeholders(texts.en);
    for (const lang of LANGUAGES) {
      assert.deepEqual(placeholders(texts[lang]), want, `${lang} ${key}`);
    }
  }
});

test("every text is written in every language", () => {
  // The separator between greyed reasons is the one text that may be nothing:
  // Chinese sentences end in their own full stop and want no space between them.
  const mayBeEmpty = new Set<MessageKey>(["choice.noteSeparator"]);
  for (const key of KEYS) {
    for (const lang of LANGUAGES) {
      if (!mayBeEmpty.has(key)) {
        assert.notEqual(textsOf(key)[lang].trim(), "", `${lang} ${key}`);
      }
    }
  }
});

test("a key that varies by count in English has both its forms", () => {
  for (const key of KEYS) {
    if (key.endsWith("_one")) {
      assert.ok(`${key.slice(0, -4)}_other` in en, key);
    }
    if (key.endsWith("_other")) {
      assert.ok(`${key.slice(0, -6)}_one` in en, key);
    }
  }
});

test("the page speaks English until the gateway says otherwise", () => {
  assert.equal(language(), "en");
  assert.equal(t("menu.endSession"), "End session");
});

test("t fills each placeholder, in the chosen language", () => {
  assert.equal(
    t("menu.window.sizeTo", { w: 1920, h: 1080 }),
    "Size to 1920×1080",
  );
  setLanguage("zh-CN");
  assert.equal(language(), "zh-CN");
  assert.equal(
    t("menu.window.sizeTo", { w: 1920, h: 1080 }),
    "调整为 1920×1080",
  );
  assert.equal(t("menu.endSession"), "结束会话");
  setLanguage("zh-TW");
  assert.equal(
    t("menu.window.sizeTo", { w: 1920, h: 1080 }),
    "調整為 1920×1080",
  );
  assert.equal(t("menu.endSession"), "結束工作階段");
});

test("a placeholder with no value stays as written, and a value is used every time", () => {
  assert.equal(fill("{a} and {b}", { a: 1 }), "1 and {b}");
  assert.equal(fill("{a}, {a}", { a: "x" }), "x, x");
  assert.equal(fill("no placeholders"), "no placeholders");
});

test("only the three languages are languages", () => {
  for (const lang of ["en", "zh-CN", "zh-TW"]) {
    assert.ok(isLanguage(lang), lang);
  }
  for (const other of ["fr", "zh", "zh-cn", "EN", "", null, 1, "toString"]) {
    assert.ok(!isLanguage(other), String(other));
  }
});
