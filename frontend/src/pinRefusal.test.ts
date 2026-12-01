// The PIN form's refusals, read from the control plane's kinds
// (src/worker/access.rs, `Refusal::to_json`).

import assert from "node:assert/strict";
import { test } from "node:test";
import { setLanguage } from "./i18n/index.ts";
import { refusalText } from "./pinRefusal.ts";

test("each kind is a sentence, its count in it", () => {
  assert.equal(refusalText({ kind: "six_digits" }), "A PIN is six digits.");
  assert.match(
    refusalText({ kind: "wrong", left: 1 }) ?? "",
    /1 more wrong entry /,
  );
  assert.match(
    refusalText({ kind: "wrong", left: 3 }) ?? "",
    /3 more wrong entries /,
  );
  assert.match(
    refusalText({ kind: "used" }) ?? "",
    /already logged a browser in/,
  );
  assert.match(
    refusalText({ kind: "withdrawn", after: 5 }) ?? "",
    /after 5 wrong/,
  );
  assert.match(refusalText({ kind: "expired" }) ?? "", /has expired/);
});

test("anything else says nothing", () => {
  for (const unknown of [
    null,
    undefined,
    "The PIN has expired.",
    {},
    { kind: "x" },
  ]) {
    assert.equal(refusalText(unknown), null);
  }
});

test("the sentence is in the page's language", () => {
  try {
    setLanguage("zh-TW");
    assert.match(
      refusalText({ kind: "wrong", left: 2 }) ?? "",
      /再輸入錯誤 2 次/,
    );
  } finally {
    setLanguage("en");
  }
});
