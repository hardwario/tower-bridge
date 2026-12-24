import { describe, expect, it } from "vitest";
import { mqttTopics, sanitizePrefix } from "./mqtt";
import type { SensorSource } from "./types";

const src = (metric: SensorSource["metric"], channel: number): SensorSource => ({
  metric,
  channel,
  module: "lux_meter_tag",
  sensor: "X",
  address: 0,
});

describe("MQTT topics", () => {
  it("cleans the prefix like the broker", () => {
    expect(sanitizePrefix(" /home//office/ tower #1/ ")).toBe("home/office/tower--1");
    expect(sanitizePrefix("  ")).toBe("tower");
    expect(sanitizePrefix("a/+/b")).toBe("a/-/b");
  });

  it("lists only what is measured, altitude only with pressure", () => {
    const topics = mqttTopics("tower ", [src("temperature", 0), src("pressure", 0), src("illuminance", 1)], {
      channel: 0,
      address: 0x3b,
      state: null,
      pulse_until: null,
    });
    expect(topics.map(([t]) => t)).toEqual([
      "tower/temperature/0",
      "tower/pressure/0",
      "tower/altitude/0",
      "tower/illuminance/1",
      "tower/relay/0",
      "tower/status",
    ]);
    expect(topics[0][1]).toBe("°C");
  });

  it("numbers further sensors per quantity, altitude with its pressure", () => {
    const further = (metric: SensorSource["metric"], sensor_id: string) => ({ ...src(metric, 0), sensor_id });
    const topics = mqttTopics(
      "tower",
      [
        src("temperature", 0),
        further("temperature", "tmp112-48"),
        further("temperature", "sht20-40"),
        src("humidity", 0),
        further("humidity", "sht20-40"),
        further("pressure", "mpl3115a2-60"),
      ],
      null,
    );
    expect(topics.map(([t]) => t)).toEqual([
      "tower/temperature/0",
      "tower/humidity/0",
      "tower/temperature/0/1",
      "tower/temperature/0/2",
      "tower/humidity/0/1",
      "tower/pressure/0/1",
      "tower/altitude/0/1",
      "tower/status",
    ]);
  });

  it("is empty without sensors or relay", () => {
    expect(mqttTopics("tower", [], null)).toEqual([]);
  });
});
