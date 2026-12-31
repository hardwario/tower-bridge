import { describe, expect, it } from "vitest";
import { isDue } from "./time";

describe("refreshing", () => {
  it("is due after the interval, and at once when the clock was set back", () => {
    expect(isDue(1000, 500, 1400)).toBe(false);
    expect(isDue(1000, 500, 1500)).toBe(true);
    expect(isDue(1000, 500, 900)).toBe(true);
  });
});
