import assert from "node:assert/strict";
import { test } from "node:test";
import { together } from "../src/names.ts";

test("many names become a number", () => {
  assert.equal(together(["Ana"]), "Ana");
  assert.equal(together(["Ana", "Bo", "Cy"]), "Ana, Bo and Cy");
  assert.equal(together(["Ana", "Bo", "Cy", "Di", "Ed"]), "Ana, Bo and 3 others");
});
