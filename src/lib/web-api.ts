export class HttpError extends Error {
  constructor(readonly status: number) {
    super(`HTTP ${status}`);
  }
}

async function get(path: string, token: string | null, signal?: AbortSignal): Promise<Response> {
  const r = await fetch(path, { headers: token ? { Authorization: `Bearer ${token}` } : {}, signal });
  if (!r.ok) throw new HttpError(r.status);
  return r;
}

export async function getJson<T>(path: string, token: string | null, signal?: AbortSignal): Promise<T> {
  return (await get(path, token, signal)).json();
}

/** Reads `/api/v1/events` until the stream ends; throws when nothing arrived for 35 s (the server comments every 15 s). */
export async function streamEvents(
  token: string | null,
  onEvent: (event: string, data: unknown) => void,
  signal: AbortSignal,
): Promise<void> {
  const r = await get("/api/v1/events", token, signal);
  const reader = r.body!.getReader();
  const decoder = new TextDecoder();
  let stalled = false;
  let timer = 0;
  const watch = () => {
    clearTimeout(timer);
    timer = window.setTimeout(() => {
      stalled = true;
      reader.cancel();
    }, 35_000);
  };
  let buffer = "";
  let event = "";
  let data = "";
  try {
    for (watch(); ; watch()) {
      const { done, value } = await reader.read();
      if (done) break;
      buffer += decoder.decode(value, { stream: true });
      const lines = buffer.split("\n");
      buffer = lines.pop() ?? "";
      for (const line of lines) {
        if (line === "") {
          if (event && data) onEvent(event, JSON.parse(data));
          event = data = "";
        } else if (line.startsWith("event:")) event = line.slice(6).trim();
        else if (line.startsWith("data:")) data += line.slice(5);
      }
    }
  } finally {
    clearTimeout(timer);
  }
  if (stalled) throw new Error("stalled");
}
