// Display labels and details, worded by the page from what the gateway sends
// (src/protocol.rs, `DisplayLabel` and `DisplayDetail`).

import assert from "node:assert/strict";
import { test } from "node:test";
import { displayDetail, displayLabel } from "./displayLabel.ts";
import { setLanguage } from "./i18n/index.ts";

test("each label kind is named", () => {
  assert.equal(
    displayLabel({ label: { kind: "number", number: 2 } }),
    "Display 2",
  );
  assert.equal(displayLabel({ label: { kind: "virtual" } }), "Virtual display");
  assert.equal(
    displayLabel({ label: { kind: "output", name: "DP-2" } }),
    "DP-2",
  );
  assert.equal(displayLabel({ label: { kind: "all" } }), "All Displays");
});

test("a size states its scale only when sent one", () => {
  const size = (scale: number | null) =>
    displayDetail({
      detail: { kind: "size", width: 1600, height: 900, scale },
    });
  assert.equal(size(null), "1600×900");
  assert.equal(size(2), "1600×900 at 2x");
  assert.equal(size(1.5), "1600×900 at 1.5x");
  assert.equal(
    displayDetail({ detail: { kind: "tabs" } }),
    "One browser tab each",
  );
  assert.equal(displayDetail({ detail: { kind: "none" } }), "");
});

test("the words are the page's language, an output's name the remote's", () => {
  try {
    setLanguage("zh-CN");
    assert.equal(
      displayLabel({ label: { kind: "number", number: 2 } }),
      "显示器 2",
    );
    assert.equal(displayLabel({ label: { kind: "all" } }), "所有显示器");
    assert.equal(
      displayLabel({ label: { kind: "output", name: "DP-2" } }),
      "DP-2",
    );
  } finally {
    setLanguage("en");
  }
});
