// Run: node --test tools/notices/
import { test } from "node:test";
import assert from "node:assert/strict";
import { rustRows, npmRows, table } from "./generate.mjs";

test("rust crates are listed once with all their licenses, sorted", () => {
  const listing = {
    "zeta 1.0.0 registry+https://github.com/rust-lang/crates.io-index": { licenses: ["MIT"] },
    "alpha 0.2.0 registry+https://github.com/rust-lang/crates.io-index": { licenses: ["MIT", "Apache-2.0"] },
    "vsplit-core 0.1.0 path+file:///repo/crates/core": { licenses: ["MIT"] },
  };
  assert.deepEqual(rustRows([listing, listing]), [
    ["alpha", "0.2.0", "MIT, Apache-2.0"],
    ["zeta", "1.0.0", "MIT"],
  ]);
});

test("npm rows skip dev dependencies and the root package", () => {
  const lock = {
    packages: {
      "": { name: "vsplit-ui", license: "MIT" },
      "node_modules/react": { version: "19.0.0", license: "MIT" },
      "node_modules/vitest": { version: "3.0.0", license: "MIT", dev: true },
      "node_modules/@scope/pkg": { version: "1.0.0" },
    },
  };
  assert.deepEqual(npmRows(lock), [
    ["@scope/pkg", "1.0.0", "UNKNOWN"],
    ["react", "19.0.0", "MIT"],
  ]);
});

test("table renders a markdown table", () => {
  assert.equal(
    table([["a", "1", "MIT"]]),
    "| Package | Version | Licenses |\n| --- | --- | --- |\n| a | 1 | MIT |\n",
  );
});
