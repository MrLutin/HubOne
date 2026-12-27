// Both views follow the same signal. The first value is the baseline for this
// document, including when a new connection replays the last server event.
export function followReloads() {
  let baseline: string | undefined;
  let stream: EventSource | undefined;
  let pending: AbortController | undefined;
  let stopped = false;

  function observe(value: string) {
    if (stopped || !/^\S+\/\d+$/.test(value)) return;
    baseline ??= value;
    if (value === baseline) return;
    stop();
    window.location.reload();
  }

  function connect() {
    if (!window.EventSource || (stream && stream.readyState !== EventSource.CLOSED)) return;
    stream = new EventSource("/api/kiosk/events");
    stream.onmessage = (event) => observe(event.data);
  }

  // A sleeping tablet or a proxy can silently lose an event stream. Check
  // the same version and sequence independently, even if the stream looks open.
  async function check() {
    if (stopped || pending) return;
    const request = new AbortController();
    pending = request;
    const timeout = window.setTimeout(() => request.abort(), 5000);
    try {
      const response = await fetch("/api/health", {
        signal: request.signal,
        cache: "no-store",
      });
      if (!response.ok) return;
      const { version, refresh } = await response.json();
      if (typeof version === "string" && Number.isSafeInteger(refresh)) {
        observe(`${version}/${refresh}`);
      }
    } catch {
      // Keep the current document while the service or network is unavailable.
    } finally {
      window.clearTimeout(timeout);
      pending = undefined;
    }
  }

  function resume() {
    if (stopped || document.hidden) return;
    connect();
    void check();
  }

  function stop() {
    stopped = true;
    stream?.close();
    pending?.abort();
    window.clearInterval(timer);
    window.removeEventListener("online", resume);
    window.removeEventListener("pageshow", resume);
    document.removeEventListener("visibilitychange", resume);
  }

  const timer = window.setInterval(resume, 10_000);
  window.addEventListener("online", resume);
  window.addEventListener("pageshow", resume);
  document.addEventListener("visibilitychange", resume);
  connect();
  void check();
  return stop;
}
