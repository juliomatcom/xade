import assert from "node:assert/strict";
import test from "node:test";
import { compareVersions, versionGap } from "./version.ts";

test("versions compare numerically, not as text", () => {
  assert.equal(compareVersions("0.32.0", "0.31.4"), 1);
  assert.equal(compareVersions("0.9.0", "0.10.0"), -1);
  assert.equal(compareVersions("1.0", "1.0.0"), 0);
  assert.equal(compareVersions("0.32.0-beta.1", "0.32.0"), 0);
});

test("the older side is the one asked to update", () => {
  assert.equal(versionGap("0.32.0", "0.32.0"), "match");
  assert.equal(versionGap("0.32.0", "0.31.4"), "update_desktop");
  assert.equal(versionGap("0.31.4", "0.32.0"), "reload_page");
});
