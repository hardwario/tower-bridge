import { describe, expect, it } from "vitest";
import { mqttTopics, sanitizePrefix } from "./mqtt";
import type { SensorModuleInfo, SensorSource } from "./types";

const src = (metric: SensorSource["metric"], channel: number): SensorSource => ({
  metric,
  channel,
  module: "lux_meter_tag",
  sensor: "X",
  address: 0,
  id: "",
  primary: true,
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

  it("lists every sensor's own topics too (GitHub issue #2)", () => {
    const sensor = (metric: SensorSource["metric"], id: string, primary: boolean): SensorSource => ({
      ...src(metric, 0),
      id,
      primary,
    });
    const topics = mqttTopics(
      "tower",
      [sensor("humidity", "sht30-45", true), sensor("humidity", "sht20-40", false)],
      null,
    );
    expect(topics.map(([t]) => t)).toEqual([
      "tower/humidity/0",
      "tower/humidity/0/sht20-40",
      "tower/humidity/0/sht30-45",
      "tower/status",
    ]);
  });

  it("lists the Sensor Module's outputs, and its input C while it is read", () => {
    const io = (over: Partial<SensorModuleInfo> = {}): SensorModuleInfo => ({
      channel: 1,
      address: 0x3e,
      revision: "r1_1",
      vdd: false,
      a: "off",
      b: "56r",
      c: null,
      c_status: "disabled",
      ...over,
    });
    const relay = { channel: 0, address: 0x3b, state: null, pulse_until: null };
    const names = (list: [string, string][]) => list.map(([t]) => t);
    // R1.1 with input C off (the default): the outputs only, after the relay.
    const outputs = mqttTopics("tower", [src("temperature", 0)], relay, null, io());
    expect(names(outputs)).toEqual([
      "tower/temperature/0",
      "tower/relay/0",
      "tower/io/1/vdd",
      "tower/io/1/a",
      "tower/io/1/b",
      "tower/status",
    ]);
    expect(outputs.slice(3, 5).map(([, v]) => v)).toEqual(["off | 4k7 | 56r", "off | 4k7 | 56r"]);
    expect(outputs[2][1]).toBe("true | false");
    // Input C is published (and listed) only once it reads a level.
    const withC = mqttTopics("tower", [], null, null, io({ c: true, c_status: "ok" }));
    expect(names(withC)).toEqual(["tower/io/1/vdd", "tower/io/1/a", "tower/io/1/b", "tower/io/1/c", "tower/status"]);
    expect(withC[3][1]).toBe("true | false");
    for (const c_status of ["unsupported", "disabled"] as const)
      expect(names(mqttTopics("tower", [], null, null, io({ c_status })))).not.toContain("tower/io/1/c");
    // R1.0 has no VDD switch and no terminal C.
    const r10 = io({ revision: "r1_0", vdd: null, c_status: "not_available" });
    expect(names(mqttTopics("tower", [], null, null, r10))).toEqual(["tower/io/1/a", "tower/io/1/b", "tower/status"]);
    // A custom prefix is cleaned like the others; the GPS topics come after the Sensor Module's.
    const gps = {
      channel: 0,
      fix: false,
      satellites: 0,
      latitude: null,
      longitude: null,
      altitude: null,
      accuracy: null,
      time: null,
    };
    expect(names(mqttTopics(" home/ x", [], null, gps, io())).slice(0, 5)).toEqual([
      "home/x/io/1/vdd",
      "home/x/io/1/a",
      "home/x/io/1/b",
      "home/x/gps/0/latitude",
      "home/x/gps/0/longitude",
    ]);
  });

  it("is empty without sensors or relay", () => {
    expect(mqttTopics("tower", [], null)).toEqual([]);
  });
});
