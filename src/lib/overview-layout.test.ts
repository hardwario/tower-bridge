import { describe, expect, it } from "vitest";
import { mergeOrder, type PanelId, upgradeV2 } from "./overview-layout.svelte";

describe("dashboard layout", () => {
  it("keeps the saved order and puts a new panel at its default place", () => {
    // Saved before the NFC Tag card existed, when the Bridge Module card was a
    // panel too: the new panels go to their default places, the card is dropped.
    const saved = ["temperature", "relay", "humidity", "illuminance", "pressure", "device", "nfc"] as never[];
    expect(mergeOrder(saved)).toEqual([
      "io",
      "temperature",
      "relay",
      "humidity",
      "illuminance",
      "pressure",
      "co2",
      "voc",
      "gps",
      "nfc",
    ]);
  });

  it("starts from the defaults and drops what it does not know", () => {
    expect(mergeOrder([])).toEqual([
      "relay",
      "io",
      "temperature",
      "humidity",
      "illuminance",
      "pressure",
      "co2",
      "voc",
      "gps",
      "nfc",
    ]);
    expect(mergeOrder(["device" as never, "bogus" as never, "relay", "relay"])).toEqual([
      "relay",
      "io",
      "temperature",
      "humidity",
      "illuminance",
      "pressure",
      "co2",
      "voc",
      "gps",
      "nfc",
    ]);
  });

  it("puts the inputs and outputs card right after the relay in an order saved without it", () => {
    // The default order of v3 (and v2), saved before the Sensor Module existed: no new storage key.
    const saved: PanelId[] = [
      "relay",
      "temperature",
      "humidity",
      "illuminance",
      "pressure",
      "co2",
      "voc",
      "gps",
      "nfc",
    ];
    expect(mergeOrder(saved)).toEqual([
      "relay",
      "io",
      "temperature",
      "humidity",
      "illuminance",
      "pressure",
      "co2",
      "voc",
      "gps",
      "nfc",
    ]);
    // Where the user put it stays.
    const moved: PanelId[] = [
      "relay",
      "temperature",
      "io",
      "humidity",
      "illuminance",
      "pressure",
      "co2",
      "voc",
      "gps",
      "nfc",
    ];
    expect(mergeOrder(moved)).toEqual(moved);
    // The relay moved down: the new card still sits before the first default panel that follows it.
    expect(
      mergeOrder(["temperature", "humidity", "relay", "illuminance", "pressure", "co2", "voc", "gps", "nfc"])[0],
    ).toBe("io");
  });

  it("moves the NFC card after the GPS card in a v2 order, once", () => {
    expect(upgradeV2(["relay", "temperature", "nfc", "humidity", "gps"])).toEqual([
      "relay",
      "temperature",
      "humidity",
      "gps",
      "nfc",
    ]);
    // Already after it, or one of them missing: unchanged.
    expect(upgradeV2(["gps", "relay", "nfc"])).toEqual(["gps", "relay", "nfc"]);
    expect(upgradeV2(["nfc", "relay"])).toEqual(["nfc", "relay"]);
  });
});
