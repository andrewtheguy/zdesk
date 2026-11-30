import assert from "node:assert/strict";
import { test } from "node:test";
import { gatewayPath, gatewayScoped } from "./gateway.ts";

test("a page's gateway path is its path with the base path taken off", () => {
  assert.equal(gatewayPath("/display/2", ""), "/display/2");
  assert.equal(gatewayPath("/", ""), "/");
  assert.equal(gatewayPath("/zdesk/display/2", "/zdesk"), "/display/2");
  assert.equal(gatewayPath("/zdesk/", "/zdesk"), "/");
  assert.equal(gatewayPath("/zdesk", "/zdesk"), "/");
});

test("a path outside the base path is none of the gateway's", () => {
  assert.equal(gatewayPath("/display/2", "/zdesk"), null);
  assert.equal(gatewayPath("/zdeskx/display/2", "/zdesk"), null);
});

test("a name shared across the browser is the gateway's own", () => {
  assert.equal(gatewayScoped("zdesk.targetChoices", ""), "zdesk.targetChoices");
  assert.equal(
    gatewayScoped("zdesk.targetChoices", "/zdesk"),
    "zdesk.targetChoices/zdesk",
  );
  assert.notEqual(
    gatewayScoped("zdesk-display-relay", "/home"),
    gatewayScoped("zdesk-display-relay", "/office"),
  );
});
