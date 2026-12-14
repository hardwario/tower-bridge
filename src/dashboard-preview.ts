// npm run dev, open /dashboard.html#t=preview (#t=invalid: a replaced link); preview.html's state, tags and co2 apply.

import { LINES, device, history, reading } from "./preview-data";

const encoder = new TextEncoder();
const sse = (event: string, data: unknown) => encoder.encode(`event: ${event}\ndata: ${JSON.stringify(data)}\n\n`);
const readings = () => (device.status === "ready" ? LINES.map((l) => reading(Date.now(), l.channel, l.sensorId)) : []);

function events(signal?: AbortSignal | null): ReadableStream<Uint8Array> {
  let timer = 0;
  return new ReadableStream({
    start(c) {
      c.enqueue(sse("snapshot", { device, readings: readings(), active_alerts: [], temperature_unit: "celsius" }));
      timer = window.setInterval(() => readings().forEach((r) => c.enqueue(sse("reading", r))), 20_000);
      signal?.addEventListener("abort", () => {
        clearInterval(timer);
        c.error(new DOMException("aborted", "AbortError"));
      });
    },
    cancel: () => clearInterval(timer),
  });
}

const realFetch = window.fetch;
window.fetch = async (input, init) => {
  const url = new URL(String(input), location.href);
  if (!url.pathname.startsWith("/api/")) return realFetch(input, init);
  if (new Headers(init?.headers).get("Authorization") === "Bearer invalid") return new Response(null, { status: 401 });
  const q = (k: string) => Number(url.searchParams.get(k));
  switch (url.pathname) {
    case "/api/v1/alerts":
      return Response.json({ rules: {}, active: [] });
    case "/api/v1/readings":
      return Response.json(history(q("from"), q("to"), q("max_points")));
    case "/api/v1/events":
      return new Response(events(init?.signal), { headers: { "Content-Type": "text/event-stream" } });
  }
  return new Response(null, { status: 404 });
};
