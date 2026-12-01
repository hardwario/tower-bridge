/// <reference types="node" />
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const read = (file: string) => readFileSync(file, "utf8");

/** The cross targets of `Cross.toml` (every `[target.*]` section), with the image each builds in, if it names one. */
function crossTargets(): { target: string; image: string }[] {
  const out: { target: string; image: string }[] = [];
  for (const line of read("Cross.toml").split("\n")) {
    const section = line.match(/^\[target\.([\w-]+)\]/);
    if (section) out.push({ target: section[1], image: "" });
    const image = line.match(/^image\s*=\s*"([^"]*)"/);
    if (image && out.length) out[out.length - 1].image = image[1];
  }
  return out;
}

describe("the Linux CLI builds", () => {
  const targets = crossTargets();
  const cross = read(".github/workflows/cross.yml");
  const release = read(".github/workflows/release.yml");

  it("are three, each in an image pinned by digest", () => {
    expect(targets.map((t) => t.target).sort()).toEqual([
      "aarch64-unknown-linux-gnu",
      "armv7-unknown-linux-gnueabihf",
      "x86_64-unknown-linux-gnu",
    ]);
    for (const { target, image } of targets) {
      expect(image, target).toMatch(new RegExp(`^ghcr\\.io/cross-rs/${target}@sha256:[0-9a-f]{64}$`));
    }
  });

  // A target missing from one of these places builds but never ships, or ships unchecked.
  it("names every Linux CLI target in every place that lists it", () => {
    const notices = read("scripts/notices.mjs");
    const cli = read("docs/cli.md");
    for (const { target } of targets) {
      expect(cross, `cross.yml matrix: ${target}`).toMatch(new RegExp(`target: \\[[^\\]]*\\b${target}\\b`));
      expect(release, `release.yml cli matrix: ${target}`).toMatch(new RegExp(`^\\s*- target: ${target}$`, "m"));
      // The publish job and the file check both download the artifact.
      const downloads = release.match(new RegExp(`name: cli-${target}$`, "gm")) ?? [];
      expect(downloads.length, `release.yml downloads of cli-${target}`).toBeGreaterThanOrEqual(2);
      expect(release, `publish pattern: ${target}`).toContain(`tower-bridge-cli-*-${target}.tar.gz`);
      expect(release, `file check name: ${target}`).toContain(`tower-bridge-cli-$v-${target}.tar.gz`);
      expect(notices, `notices PLATFORMS: ${target}`).toMatch(new RegExp(`"${target}"`));
      expect(cli, `docs/cli.md platform table: ${target}`).toMatch(new RegExp(`^\\| \`${target}\` \\|`, "m"));
    }
  });

  it("use one version of cross in both workflows", () => {
    const versions = (text: string) => [...text.matchAll(/cargo install cross --version (\S+)/g)].map((m) => m[1]);
    expect(versions(cross).length).toBeGreaterThan(0);
    expect(versions(release).length).toBeGreaterThan(0);
    expect(new Set([...versions(cross), ...versions(release)]).size).toBe(1);
  });
});
