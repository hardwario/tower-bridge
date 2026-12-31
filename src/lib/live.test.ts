import { describe, expect, it } from "vitest";
import { mergeReading, pruneLatest } from "./live.svelte";
import type { Reading, SensorSource } from "./types";

const reading = (channel: number): Reading => ({
  ts: 1,
  device: "SN",
  channel,
  temperature: 20,
  humidity: null,
  illuminance: null,
  pressure: null,
  altitude: null,
  co2: null,
  voc: null,
  eco2: null,
});

describe("live state", () => {
  it("drops the readings of a channel whose sensors are gone", () => {
    const sources: SensorSource[] = [
      {
        metric: "temperature",
        channel: 0,
        module: "climate_module_r1",
        sensor: "TMP112",
        address: 0x48,
      },
    ];
    expect(pruneLatest([reading(0), reading(1)], sources).map((r) => r.channel)).toEqual([0]);
    expect(pruneLatest([reading(1)], [])).toEqual([]);
  });

  it("takes readings in the order they come, also when the clock was set back", () => {
    const at = (ts: number, temperature: number): Reading => ({ ...reading(0), ts, temperature });
    const shown = [at(100, 20)];
    expect(mergeReading(shown, at(50, 25))[0].temperature).toBe(25);
    expect(mergeReading(shown, at(50, 25), true), "the start snapshot is older").toBe(shown);
    expect(mergeReading(shown, at(150, 25), true)[0].temperature).toBe(25);
  });
});
