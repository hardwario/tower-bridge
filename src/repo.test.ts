/// <reference types="node" />
import { execSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

/** Files in the repository: tracked plus new ones that are not ignored. */
function repoFiles(): string[] {
  try {
    return execSync("git ls-files --cached --others --exclude-standard", {
      encoding: "utf8",
    })
      .split("\n")
      .filter(Boolean);
  } catch {
    return [];
  }
}

const TEXT = /\.(rs|ts|js|mjs|svelte|html|css|md|json|toml|ya?ml|svg|sh|rules|plist)$/;

describe("repository", () => {
  // Long dashes read as machine written; use a comma, a semicolon, a colon or two sentences.
  it("has no em or en dashes", () => {
    const offenders: string[] = [];
    // The notices quote third-party license texts verbatim.
    const exempt = (f: string) => f.endsWith("package-lock.json") || f === "THIRD-PARTY-NOTICES.md";
    for (const file of repoFiles().filter((f) => TEXT.test(f) && !exempt(f))) {
      let text: string;
      try {
        text = readFileSync(file, "utf8");
      } catch {
        continue; // deleted but not yet staged
      }
      text.split("\n").forEach((line, i) => {
        if (/[\u2013\u2014]/.test(line)) offenders.push(`${file}:${i + 1}: ${line.trim()}`);
      });
    }
    expect(offenders).toEqual([]);
  });

  // A permission the dashboard lacks fails quietly: the rejected call leaves nothing in the log, only a
  // rejected promise in the page. This test keeps the grant and the frontend's imports in step, so a
  // new import fails here before a user sees a dashboard that cannot reach the app.
  it("grants the dashboard only what the frontend calls", () => {
    const capability = JSON.parse(readFileSync("src-tauri/capabilities/default.json", "utf8"));
    expect([...capability.permissions].sort()).toEqual(["core:event:allow-listen", "core:event:allow-unlisten"]);

    const used = new Set<string>();
    const files = repoFiles().filter(
      (f) => f.startsWith("src/") && /\.(ts|svelte)$/.test(f) && f !== "src/preview.ts" && !/\.test\.ts$/.test(f),
    );
    for (const file of files) {
      for (const m of readFileSync(file, "utf8").matchAll(/["']@tauri-apps\/api\/([\w-]+)["']/g)) used.add(m[1]);
    }
    // `invoke` (app commands need no permission) and `listen` with `unlisten`.
    expect([...used].sort()).toEqual(["core", "event"]);
  });
});
