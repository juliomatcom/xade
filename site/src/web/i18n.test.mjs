// Every language of the phone page has every key, with the same bold markers and placeholders
// as English, and its own `<head>` text.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const load = (l) => JSON.parse(readFileSync(new URL(`../i18n/locales/${l}.json`, import.meta.url), "utf8"));
const en = load("en");
const holes = (s) => [...s.matchAll(/\{\{(\w+)\}\}/g)].map((m) => m[1]).sort().join();
const bolds = (s) => s.split("**").length - 1;

for (const lang of ["es", "pl", "zh-TW"]) {
  test(`${lang} mirrors English`, () => {
    const dict = load(lang);
    assert.deepEqual(Object.keys(dict.web).sort(), Object.keys(en.web).sort());
    for (const key of Object.keys(en.web)) {
      assert.ok(dict.web[key].trim().length > 0, `${lang}.web.${key} is empty`);
      assert.equal(holes(dict.web[key]), holes(en.web[key]), `${lang}.web.${key} placeholders`);
      assert.equal(bolds(dict.web[key]), bolds(en.web[key]), `${lang}.web.${key} bold markers`);
    }
    assert.deepEqual(Object.keys(dict.meta.web).sort(), Object.keys(en.meta.web).sort());
    assert.notEqual(dict.web.send, en.web.send);
    assert.notEqual(dict.meta.web.title, en.meta.web.title);
  });
}
