import { METRICS, type Metric } from "./types";

/**
 * Panels on the overview, in the order the user arranged them. The TOWER
 * Bridge Module card is not one of them: it always comes last.
 */
export type PanelId = Metric | "relay" | "io" | "nfc" | "gps";

/**
 * The Sensor Module's card comes right after the relay's, its neighbour in
 * function. It has no storage key of its own: `mergeOrder` places it in
 * orders saved without it.
 */
const DEFAULT_ORDER: PanelId[] = ["relay", "io", ...METRICS, "gps", "nfc"];
/** v2: the relay moved to the top; earlier saved orders start over once. */
const KEY_V2 = "tower-bridge.overview.layout.v2";
/** v3: the NFC card comes after the GPS card (the user, 2026-10-18). */
const KEY = "tower-bridge.overview.layout.v3";

/** A v2 order with the NFC card moved after the GPS card; the rest stays. */
export function upgradeV2(order: readonly PanelId[]): PanelId[] {
  const nfc = order.indexOf("nfc");
  const gps = order.indexOf("gps");
  if (nfc < 0 || gps < 0 || nfc > gps) return [...order];
  const out: PanelId[] = order.filter((id) => id !== "nfc");
  out.splice(out.indexOf("gps") + 1, 0, "nfc");
  return out;
}

/**
 * The saved order with the panels it does not know yet (such as one added in
 * a newer version) at their default place: before the next default panel
 * that is there, so a new card lands next to its neighbours, not at the end.
 */
export function mergeOrder(saved: readonly PanelId[], defaults: readonly PanelId[] = DEFAULT_ORDER): PanelId[] {
  const order = [...new Set(saved.filter((id) => defaults.includes(id)))];
  defaults.forEach((id, i) => {
    if (order.includes(id)) return;
    const next = defaults.slice(i + 1).find((d) => order.includes(d));
    order.splice(next === undefined ? order.length : order.indexOf(next), 0, id);
  });
  return order;
}

function load(): { order: PanelId[]; maximized: Metric | null } {
  let saved: { order?: unknown; maximized?: unknown } = {};
  try {
    const v3 = localStorage.getItem(KEY);
    saved = JSON.parse(v3 ?? localStorage.getItem(KEY_V2) ?? "{}");
    if (v3 === null && Array.isArray(saved.order)) saved.order = upgradeV2(saved.order as PanelId[]);
  } catch {
    /* storage unavailable or corrupt */
  }
  const order = mergeOrder(Array.isArray(saved.order) ? (saved.order as PanelId[]) : []);
  const maximized = METRICS.includes(saved.maximized as Metric) ? (saved.maximized as Metric) : null;
  return { order, maximized };
}

class OverviewLayout {
  order = $state<PanelId[]>([]);
  maximized = $state<Metric | null>(null);
  /** Panel being dragged. */
  dragging = $state<PanelId | null>(null);

  constructor() {
    const l = load();
    this.order = l.order;
    this.maximized = l.maximized;
  }

  private save() {
    try {
      localStorage.setItem(KEY, JSON.stringify({ order: this.order, maximized: this.maximized }));
    } catch {
      /* storage unavailable */
    }
  }

  /** Move `id` to where `target` is (after it when moving down, before it when moving up). */
  move(id: PanelId, target: PanelId) {
    const from = this.order.indexOf(id);
    const to = this.order.indexOf(target);
    if (from < 0 || to < 0 || from === to) return;
    const next = this.order.filter((p) => p !== id);
    next.splice(to, 0, id);
    this.order = next;
  }

  toggleMaximize(m: Metric) {
    this.maximized = this.maximized === m ? null : m;
    this.save();
  }

  /**
   * Drag a panel by its handle: the panel follows the pointer, a placeholder
   * shows where it will land and the others move aside; on release it settles
   * into the placeholder.
   */
  startDrag(e: PointerEvent, id: PanelId) {
    if (e.button !== 0) return;
    const panel = (e.target as Element).closest<HTMLElement>("[data-panel]");
    const lift = panel?.querySelector<HTMLElement>(":scope > .lift");
    if (!panel || !lift) return;
    e.preventDefault();
    const start = lift.getBoundingClientRect();
    const grab = { x: e.clientX - start.left, y: e.clientY - start.top };
    let pointer = { x: e.clientX, y: e.clientY };
    /** Panel last swapped with; ignored until the pointer leaves it (no ping-pong). */
    let lastTarget: PanelId | null = null;
    const scroller = panel.closest<HTMLElement>("main") ?? document.documentElement;
    this.dragging = id;
    document.body.classList.add("dragging-panel");

    let frame = 0;
    const follow = () => {
      const home = panel.getBoundingClientRect();
      lift.style.transform = `translate(${pointer.x - grab.x - home.left}px, ${pointer.y - grab.y - home.top}px)`;
      // Scroll when the pointer nears the top or bottom edge.
      const box = scroller.getBoundingClientRect();
      if (pointer.y < box.top + 48) scroller.scrollBy(0, -12);
      else if (pointer.y > box.bottom - 48) scroller.scrollBy(0, 12);
      frame = requestAnimationFrame(follow);
    };
    frame = requestAnimationFrame(follow);

    const move = (ev: PointerEvent) => {
      pointer = { x: ev.clientX, y: ev.clientY };
      const over = document.elementFromPoint(ev.clientX, ev.clientY)?.closest<HTMLElement>("[data-panel]");
      const target = over?.dataset.panel as PanelId | undefined;
      if (!target || target === id) {
        lastTarget = null;
      } else if (target !== lastTarget) {
        lastTarget = target;
        this.move(id, target);
      }
    };
    const end = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", end);
      window.removeEventListener("pointercancel", end);
      cancelAnimationFrame(frame);
      document.body.classList.remove("dragging-panel");
      this.save();
      // Settle into the placeholder.
      const from = lift.style.transform;
      lift.style.transform = "";
      const settle = lift.animate([{ transform: from }, { transform: "none" }], {
        duration: 180,
        easing: "cubic-bezier(0.2, 0.8, 0.2, 1)",
      });
      settle.finished.catch(() => {}).finally(() => (this.dragging = null));
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", end);
    window.addEventListener("pointercancel", end);
  }
}

export const layout = new OverviewLayout();
