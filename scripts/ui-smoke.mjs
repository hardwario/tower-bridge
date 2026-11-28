#!/usr/bin/env node
// Smoke test of the whole UI in the browser preview (preview.html, mocked
// backend): every view and device state, in several languages and both
// themes, with a few interactions. Fails on page errors, console errors and
// visible "undefined", "NaN" or unfilled "{placeholder}" text.
//
//   npm run test:ui            in Chrome (Windows renders the app with Chromium)
//   npm run test:ui:webkit     in WebKit (macOS and Linux render the app with it)
//
// Chrome is the installed one (CHROME_PATH=/path/to/chrome overrides it);
// WebKit is Playwright's build: npx playwright-core install webkit.

import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { chromium, webkit } from "playwright-core";
import { createServer } from "vite";

const ROOT = join(dirname(fileURLToPath(import.meta.url)), "..");

/**
 * [query, steps]; a step is ["click" | "hover", selector], ["tab", name],
 * ["drawn", canvas selector] (waits until the canvas shows more than a few colours),
 * ["expect", selector] (waits until it is shown), ["expect", selector, attribute, value]
 * (waits until the attribute has the value; "" for a bare one such as disabled) or
 * ["gone", selector] (waits until nothing matches).
 */
const CASES = [];
for (const lang of ["en", "cs", "de"]) {
  for (const theme of ["light", "dark"]) {
    const base = `lang=${lang}&theme=${theme}&relay=true`;
    CASES.push([
      base,
      [
        ["hover", "article.metric .u-over"],
        ["click", "article.metric button.maximize"],
        ["click", "article.metric button.maximize"],
        ["click", ".legend .toggle.min"],
        // Hide a line from the legend; the other stays.
        ["click", ".legend button.name"],
        ["click", ".pulse-btn"],
        ["click", ".card.device button.btn:nth-of-type(2)"],
        ["tab", "data"],
        ["click", ".filters button:has-text('1')"],
        // The custom range, with its date fields.
        ["click", ".filters .seg button:last-child"],
        ["tab", "alerts"],
        ["tab", "settings"],
        ["tab", "manual"],
        ["click", ".toc a[href='#mqtt']"],
        ["click", ".screenshot img"],
      ],
    ]);
  }
}
for (const state of ["not_found", "no_module", "permission"]) {
  CASES.push([
    `lang=en&state=${state}`,
    [
      ["tab", "data"],
      ["tab", "settings"],
    ],
  ]);
}
CASES.push(["lang=de&collision=1", [["tab", "data"]]]);
CASES.push([
  "lang=sk&tags=0&relay=unknown",
  [
    ["hover", "article.metric .u-over"],
    ["tab", "data"],
  ],
]);
CASES.push(["lang=pl&gap=2", [["tab", "data"]]]);
// GitHub issue #2: a Humidity Tag and a Temperature Tag next to the Climate
// Module on channel 0, each with lines of their own.
for (const theme of ["light", "dark"]) {
  CASES.push([
    `lang=cs&theme=${theme}&sensors=1`,
    [
      ["hover", "article.metric .u-over"],
      ["click", ".legend button.name"],
      ["tab", "data"],
      ["tab", "alerts"],
      ["tab", "settings"],
    ],
  ]);
}
// The sidebar folded to its icons, and every tab reached that way.
CASES.push([
  "lang=de&theme=dark&relay=true",
  [["click", ".fold"], ["tab", "data"], ["tab", "alerts"], ["tab", "settings"], ["tab", "manual"], ["click", ".fold"]],
]);
CASES.push(["lang=cs&bridges=2", []]);
// Notifications turned off in macOS: "Send test" says so and offers the settings.
CASES.push([
  "tab=alerts&lang=cs&notify=blocked",
  [
    ["click", "button.btn:has-text('Odeslat')"],
    ["click", "button.btn:has-text('Otevřít nastavení')"],
  ],
]);
// The third-party notices from the manual's About chapter, a license text unfolded, and back.
CASES.push([
  "tab=manual&lang=sk&theme=dark",
  [
    ["click", ".prose a[href='#notices']"],
    ["click", ".notices summary"],
    ["click", ".page-head .btn"],
  ],
]);
CASES.push([
  "lang=de&decimal=point",
  [
    ["tab", "data"],
    ["tab", "settings"],
  ],
]);
CASES.push(["lang=en&nfc=empty", [["click", ".card.nfc input"]]]);
CASES.push([
  "lang=en&co2=1&gps=fix",
  [
    ["drawn", ".card.gps canvas"],
    // Zoom out on the GPS map.
    ["click", ".card.gps .tools button:nth-child(2)"],
    ["hover", "article.metric .u-over"],
    ["tab", "data"],
    ["tab", "alerts"],
    ["tab", "settings"],
  ],
]);
CASES.push([
  "lang=de&gps=fix&tags=0&theme=dark",
  [
    ["drawn", ".card.gps canvas"],
    ["click", ".card.gps .tools button"],
  ],
]);
CASES.push(["lang=cs&co2=1&gps=nofix&theme=dark", [["tab", "data"]]]);
CASES.push(["lang=cs&nfc=url&theme=dark", []]);
CASES.push(["lang=pl&nfc=unformatted", []]);
for (const mqtt of ["off", "connecting", "no_host"]) CASES.push([`lang=de&mqtt=${mqtt}`, [["tab", "settings"]]]);
// A newer version: the Dashboard banner's Download, About with Check now, and the banner closed.
CASES.push([
  "lang=pl&theme=dark&update=available",
  [
    ["click", ".banner .actions .btn.primary"],
    ["tab", "settings"],
    ["click", "button:has-text('Sprawdź teraz')"],
    ["tab", "overview"],
    ["click", ".banner .actions .close"],
  ],
]);
for (const update of ["checking", "failed", "unchecked"]) CASES.push([`lang=de&update=${update}`, [["tab", "settings"]]]);

// The Sensor Module card: its controls, and what each of them says about itself.
const IO = ".card.io";
const SWITCH_VDD = `${IO} [role=switch][aria-label=VDD]`;
const SWITCH_C = `${IO} .read [role=switch]`;
/** The n-th choice (1 off, 2 4.7 kΩ, 3 56 Ω) of the A or B control. */
const pull = (terminal, n) => `${IO} [role=radiogroup][aria-label=${terminal}] [role=radio]:nth-child(${n})`;
const checked = (selector, on) => ["expect", selector, "aria-checked", String(on)];
// A Sensor Module R1.1: a click on a choice or a switch shows at once and stays once the module has answered.
CASES.push([
  "lang=en&theme=light&io=r1_1",
  [
    ["click", pull("A", 3)],
    checked(pull("A", 3), true),
    checked(pull("A", 1), false),
    // B starts at 56 Ω; a choice replaces the one before it.
    checked(pull("B", 3), true),
    ["click", pull("B", 2)],
    checked(pull("B", 2), true),
    checked(pull("B", 3), false),
    ["click", SWITCH_VDD],
    checked(SWITCH_VDD, true),
    ["click", SWITCH_VDD],
    checked(SWITCH_VDD, false),
    // Terminal C is off at first; turning it on shows its level, turning it off takes the level away.
    checked(SWITCH_C, false),
    ["gone", `${IO} .level`],
    ["click", SWITCH_C],
    checked(SWITCH_C, true),
    ["expect", `${IO} .level`],
    ["click", SWITCH_C],
    checked(SWITCH_C, false),
    ["gone", `${IO} .level`],
    ["tab", "settings"],
  ],
]);
// R1.0 has no VDD switch and no terminal C; A and B work as on R1.1.
CASES.push([
  "lang=cs&theme=dark&io=r1_0",
  [
    ["expect", SWITCH_VDD, "disabled", ""],
    ["expect", SWITCH_C, "disabled", ""],
    ["click", pull("A", 2)],
    checked(pull("A", 2), true),
    ["tab", "settings"],
  ],
]);
// Terminal C on a backend that cannot read it: the switch is on, and says why there is no level.
CASES.push([
  "lang=en&theme=light&io=r1_1&ioc=unsupported",
  [
    checked(SWITCH_C, true),
    ["expect", `${IO} .note:has-text("hid_ft260")`],
    ["gone", `${IO} .level`],
    ["click", SWITCH_C],
    checked(SWITCH_C, false),
    ["expect", `${IO} .note:has-text("R21")`],
    ["click", SWITCH_VDD],
    checked(SWITCH_VDD, true),
  ],
]);
// Terminal C read as low.
CASES.push([
  "lang=pl&theme=dark&io=r1_1&ioc=low&tags=0",
  [checked(SWITCH_C, true), ["expect", `${IO} .level`], ["click", SWITCH_C], ["gone", `${IO} .level`]],
]);

const server = await createServer({
  root: ROOT,
  logLevel: "error",
  server: { port: 1431, strictPort: false },
});
await server.listen();
const url = server.resolvedUrls?.local[0] ?? "http://localhost:1431/";
const engine = process.argv.includes("--webkit") ? "webkit" : "chrome";
const browser =
  engine === "webkit"
    ? await webkit.launch()
    : await chromium.launch(
        process.env.CHROME_PATH ? { executablePath: process.env.CHROME_PATH } : { channel: "chrome" },
      );
console.log(`UI smoke test in ${engine}`);

const failures = [];
try {
  for (const [query, steps] of CASES) {
    const page = await browser.newPage({
      viewport: { width: 1200, height: 900 },
    });
    const problems = [];
    page.on("pageerror", (e) => problems.push(`page error: ${e.message}`));
    page.on("console", (m) => {
      if (m.type() === "error") problems.push(`console: ${m.text()}`);
    });
    await page.goto(`${url}preview.html?${query}`);
    await page.waitForSelector("nav button[data-tab]");
    await page.waitForTimeout(600);
    const check = async (where) => {
      // Layout: nothing wider than the window, and no squeezed status dots
      // (WebKit once shrank one to a thin bar next to a long label).
      const layout = await page.evaluate(() => {
        const out = [];
        const main = document.querySelector("main");
        if (main && main.scrollWidth > main.clientWidth + 1)
          out.push(`main overflows by ${main.scrollWidth - main.clientWidth}px`);
        for (const dot of document.querySelectorAll(".dot")) {
          const r = dot.getBoundingClientRect();
          if (r.height > 0 && r.width > 0 && (r.width < 5 || Math.abs(r.width - r.height) > 1)) {
            out.push(`a dot is ${r.width.toFixed(1)}×${r.height.toFixed(1)}px`);
          }
        }
        return out;
      });
      for (const l of layout) problems.push(`${where}: ${l}`);
      const text = await page.evaluate(() => document.querySelector("main")?.innerText ?? "");
      for (const bad of [/\bundefined\b/, /\bNaN\b/, /\{[a-z_]+\}/]) {
        const m = text.match(bad);
        // Code blocks in the manual may show placeholders on purpose.
        if (m && !(m[0].startsWith("{") && query.includes("manual"))) problems.push(`${where}: shows "${m[0]}"`);
      }
    };
    await check("start");
    // Several lines in a panel: each colour picker says which line it sets.
    const unnamed = await page.evaluate(
      () =>
        [...document.querySelectorAll(".legend")].filter((legend) => {
          const names = [...legend.querySelectorAll("button[aria-haspopup]")].map((b) => b.getAttribute("aria-label"));
          return new Set(names).size < names.length;
        }).length,
    );
    if (unnamed) problems.push(`${unnamed} legend(s) with colour pickers of the same name`);
    for (const [kind, target, attribute, value] of steps) {
      try {
        if (kind === "tab") await page.click(`nav button[data-tab="${target}"]`);
        else if (kind === "click") await page.locator(target).first().click({ timeout: 2000 });
        else if (kind === "expect" && attribute === undefined)
          await page.locator(target).first().waitFor({ state: "visible", timeout: 2000 });
        else if (kind === "expect") {
          const deadline = Date.now() + 2000;
          let seen = null;
          for (;;) {
            seen = await page
              .locator(target)
              .first()
              .getAttribute(attribute, { timeout: 500 })
              .catch(() => null);
            if (seen === value) break;
            if (Date.now() > deadline)
              throw new Error(`${attribute} is ${JSON.stringify(seen)}, not ${JSON.stringify(value)}`);
            await page.waitForTimeout(50);
          }
        } else if (kind === "gone") await page.locator(target).first().waitFor({ state: "detached", timeout: 2000 });
        else if (kind === "drawn") {
          await page.waitForFunction(
            (sel) => {
              const c = document.querySelector(sel);
              const d = c?.width ? c.getContext("2d").getImageData(0, 0, c.width, c.height).data : [];
              const colours = new Set();
              for (let i = 0; i < d.length; i += 4 * 97) colours.add((d[i] << 16) | (d[i + 1] << 8) | d[i + 2]);
              return colours.size > 4;
            },
            target,
            { timeout: 10000 },
          );
        } else if (kind === "hover") {
          const box = await page.locator(target).first().boundingBox({ timeout: 2000 });
          if (box) await page.mouse.move(box.x + box.width * 0.6, box.y + box.height / 2);
        }
        await page.waitForTimeout(350);
        if (kind === "click" && target.includes("screenshot")) await page.keyboard.press("Escape");
        await check(`${kind} ${target}`);
      } catch (e) {
        problems.push(`${kind} ${target}: ${e.message.split("\n")[0]}`);
      }
    }
    await page.close();
    if (problems.length) failures.push(`${query}\n  ${[...new Set(problems)].join("\n  ")}`);
    else console.log(`ok  ${query}`);
  }
} finally {
  await browser.close();
  await server.close();
}

if (failures.length) {
  console.error(`\n${failures.length} case(s) failed:\n${failures.join("\n")}`);
  process.exit(1);
}
