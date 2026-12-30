import { useCallback, useEffect, useRef, useState } from "react";

type Device = { id: string; code: string; name: string; approved: boolean; voice_enabled: boolean };
type Enrolled = Device & { token: string };
type Reply = { transcript: string; answer: string; audio_base64: string; audio_mime: string };
type Phase = "idle" | "permission" | "recording" | "processing" | "playing";
const STORAGE_KEY = "hubone-kiosk-token";
const MAX_BYTES = 2 * 1024 * 1024;

class ApiError extends Error {
  constructor(message: string, readonly status: number) { super(message); }
}

async function api<T>(path: string, options: RequestInit = {}): Promise<T> {
  const response = await fetch(path, { ...options, cache: "no-store" });
  const data = await response.json().catch(() => null) as (T & { error?: string }) | null;
  if (!response.ok || !data) throw new ApiError(data?.error ?? "Le serveur n’a pas pu traiter la demande.", response.status);
  return data;
}

function savedToken() {
  try { return window.localStorage.getItem(STORAGE_KEY) ?? ""; } catch { return ""; }
}

export function KioskVoice() {
  const [token, setToken] = useState(savedToken);
  const [device, setDevice] = useState<Device | null>(null);
  const [name, setName] = useState("Kiosque");
  const [phase, setPhase] = useState<Phase>("idle");
  const phaseRef = useRef<Phase>("idle");
  phaseRef.current = phase;
  const [enrolling, setEnrolling] = useState(false);
  const [error, setError] = useState("");
  const [note, setNote] = useState("");
  const [reply, setReply] = useState<Reply | null>(null);
  const [audioUrl, setAudioUrl] = useState("");
  const recorder = useRef<MediaRecorder | null>(null);
  const stream = useRef<MediaStream | null>(null);
  const audio = useRef<HTMLAudioElement>(null);
  const objectUrl = useRef("");
  const timer = useRef<number | null>(null);
  const request = useRef<AbortController | null>(null);
  const generation = useRef(0);
  const secure = window.isSecureContext;

  const releaseMicrophone = useCallback(() => {
    if (timer.current !== null) window.clearTimeout(timer.current);
    timer.current = null;
    stream.current?.getTracks().forEach((track) => track.stop());
    stream.current = null;
  }, []);

  const dispose = useCallback(() => {
    generation.current += 1;
    request.current?.abort();
    if (recorder.current) {
      recorder.current.onstop = null;
      recorder.current.ondataavailable = null;
      if (recorder.current.state !== "inactive") recorder.current.stop();
    }
    recorder.current = null;
    releaseMicrophone();
    audio.current?.pause();
    if (objectUrl.current) URL.revokeObjectURL(objectUrl.current);
    objectUrl.current = "";
  }, [releaseMicrophone]);

  useEffect(() => {
    const background = () => {
      if (document.hidden && ["permission", "recording"].includes(phaseRef.current)) {
        dispose(); setPhase("idle"); setAudioUrl("");
        setNote("Écoute annulée : le kiosque est passé en arrière-plan.");
      }
    };
    document.addEventListener("visibilitychange", background);
    return () => { document.removeEventListener("visibilitychange", background); dispose(); };
  }, [dispose]);

  useEffect(() => {
    if (!token || !secure) return;
    const controller = new AbortController();
    const refresh = async () => {
      try {
        const next = await api<Device>("/api/kiosk/device", {
          headers: { Authorization: `Bearer ${token}` }, signal: controller.signal,
        });
        if (!controller.signal.aborted) setDevice(next);
      } catch (reason) {
        if (controller.signal.aborted) return;
        if (reason instanceof ApiError && reason.status === 401) {
          dispose();
          try { window.localStorage.removeItem(STORAGE_KEY); } catch { /* Storage can be unavailable. */ }
          setToken(""); setDevice(null); setPhase("idle");
          setAudioUrl(""); setReply(null);
        }
        setError(reason instanceof Error ? reason.message : "Serveur injoignable.");
      }
    };
    void refresh();
    const interval = window.setInterval(() => void refresh(), 5000);
    return () => { controller.abort(); window.clearInterval(interval); };
  }, [token, secure, dispose]);

  const enroll = async () => {
    setEnrolling(true); setError("");
    const controller = new AbortController();
    request.current = controller;
    try {
      const next = await api<Enrolled>("/api/kiosk/enroll", {
        method: "POST", headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ name }), signal: controller.signal,
      });
      if (controller.signal.aborted) return;
      window.localStorage.setItem(STORAGE_KEY, next.token);
      setToken(next.token); setDevice(next);
    } catch (reason) {
      if (!controller.signal.aborted) setError(reason instanceof Error ? reason.message : "Association impossible.");
    } finally { if (!controller.signal.aborted) setEnrolling(false); }
  };

  const start = async () => {
    if (!device?.approved || !device.voice_enabled) return;
    if (!navigator.mediaDevices?.getUserMedia || typeof MediaRecorder === "undefined") {
      setError("Ce navigateur ne permet pas l’enregistrement vocal. Utilise un navigateur récent en HTTPS.");
      return;
    }
    dispose();
    setAudioUrl(""); setReply(null); setError(""); setNote(""); setPhase("permission");
    const current = generation.current;
    try {
      const microphone = await navigator.mediaDevices.getUserMedia({
        audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: true }, video: false,
      });
      if (current !== generation.current) { microphone.getTracks().forEach((track) => track.stop()); return; }
      stream.current = microphone;
      const mimeType = ["audio/webm;codecs=opus", "audio/mp4", "audio/webm", "audio/ogg;codecs=opus"]
        .find((type) => MediaRecorder.isTypeSupported(type));
      if (!mimeType) throw new Error("Aucun format audio compatible n’est disponible dans ce navigateur.");
      const capture = new MediaRecorder(microphone, { mimeType });
      recorder.current = capture;
      const chunks: Blob[] = [];
      let size = 0;
      let oversized = false;
      capture.ondataavailable = (event) => {
        if (current !== generation.current) return;
        size += event.data.size;
        if (size > MAX_BYTES) {
          oversized = true;
          if (capture.state !== "inactive") capture.stop();
        } else if (event.data.size) chunks.push(event.data);
      };
      capture.onerror = () => {
        dispose(); setPhase("idle"); setError("L’enregistrement a été interrompu. Réessaie.");
      };
      capture.onstop = () => {
        releaseMicrophone(); recorder.current = null;
        if (current !== generation.current) return;
        if (oversized || size < 64) {
          setPhase("idle"); setError(oversized ? "L’enregistrement est trop volumineux. Fais une question plus courte." : "Enregistrement trop court. Réessaie.");
          return;
        }
        setPhase("processing");
        const controller = new AbortController();
        request.current = controller;
        void api<Reply>("/api/kiosk/voice", {
          method: "POST", headers: { Authorization: `Bearer ${token}`, "Content-Type": mimeType },
          body: new Blob(chunks, { type: mimeType }), signal: controller.signal,
        }).then(async (result) => {
          if (current !== generation.current || controller.signal.aborted) return;
          setReply(result);
          const bytes = Uint8Array.from(atob(result.audio_base64), (character) => character.charCodeAt(0));
          const url = URL.createObjectURL(new Blob([bytes], { type: result.audio_mime }));
          objectUrl.current = url; setAudioUrl(url); setPhase("idle");
          if (audio.current) {
            audio.current.src = url;
            try { await audio.current.play(); }
            catch { if (current === generation.current) setNote("Appuie sur Lecture ci-dessous pour entendre la réponse sur cet appareil."); }
          }
        }).catch((reason: unknown) => {
          if (current !== generation.current || controller.signal.aborted) return;
          setPhase("idle"); setError(reason instanceof Error ? reason.message : "La conversation a échoué.");
        });
      };
      capture.start(250);
      setPhase("recording");
      timer.current = window.setTimeout(() => {
        if (capture.state === "recording") capture.stop();
      }, 30_000);
    } catch (reason) {
      if (current !== generation.current) return;
      releaseMicrophone(); setPhase("idle");
      setError(reason instanceof DOMException && reason.name === "NotAllowedError"
        ? "Le micro est refusé. Autorise-le dans les réglages de ce site, puis réessaie."
        : reason instanceof Error ? reason.message : "Micro indisponible.");
    }
  };

  const status = phase === "recording" ? "Micro actif sur cet appareil · 30 secondes maximum"
    : phase === "permission" ? "Autorise le micro de cet appareil…"
    : phase === "processing" ? "Morwintar prépare sa réponse…"
    : phase === "playing" ? "Morwintar te répond sur cet appareil."
    : "Le micro s’active uniquement quand tu appuies sur le bouton.";

  return <section className="kiosk-voice" aria-label="Conversation vocale avec Morwintar">
    {!secure ? <p role="alert">Ouvre ce kiosque en HTTPS et approuve son certificat pour utiliser le micro.</p>
      : !token ? <><label>Nom de cet appareil<input value={name} maxLength={48} onChange={(event) => setName(event.target.value)} /></label>
        <button className="voice-button" disabled={enrolling || !name.trim()} onClick={() => void enroll()}>{enrolling ? "Association…" : "Relier ce kiosque"}</button>
        <p>L’admin doit approuver cet appareil avant sa première conversation vocale.</p></>
      : !device ? <p>Vérification de ce kiosque…</p>
      : !device.approved ? <><strong>Approbation en attente</strong><p>Dans Conseil → Connexions, approuve « {device.name} » avec ce code :</p><code className="kiosk-pair-code">{device.code}</code><small>Demande valable 15 minutes.</small></>
      : !device.voice_enabled ? <p>Ce kiosque est approuvé. Les services vocaux restent à configurer sur le serveur.</p>
      : <><button className={`voice-button ${phase === "recording" ? "recording" : ""}`}
          aria-pressed={phase === "recording"} disabled={phase === "permission" || phase === "processing"}
          onClick={() => { if (phase === "recording") recorder.current?.stop(); else void start(); }}>
          <svg aria-hidden="true" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8"><rect x="9" y="2" width="6" height="12" rx="3"/><path d="M5 10v2a7 7 0 0 0 14 0v-2M12 19v3M8 22h8"/></svg>
          {phase === "recording" ? "Arrêter et envoyer" : phase === "processing" ? "Morwintar réfléchit…" : "Parler à Morwintar"}
        </button><p role="status" aria-live="polite">{status}</p>
        {phase !== "idle" && <button className="quiet-button" onClick={() => { dispose(); setPhase("idle"); setAudioUrl(""); }}>Annuler</button>}
        <small>Micro de cet appareil → HubOne → services vocaux locaux. Réponse lue ici.</small></>}
    {error && <p className="voice-error" role="alert">{error}</p>}
    {reply && <div className="voice-reply"><p><b>Toi</b> {reply.transcript}</p><p><b>Morwintar</b> {reply.answer}</p></div>}
    {note && <p>{note}</p>}
    <audio ref={audio} controls hidden={!audioUrl} onPlay={() => setPhase("playing")}
      onEnded={() => setPhase("idle")} onPause={() => setPhase((value) => value === "playing" ? "idle" : value)}
      aria-label="Réponse vocale de Morwintar" />
  </section>;
}

export function KioskManagement({ session, onExpired }: { session: string | null; onExpired: () => void }) {
  const [devices, setDevices] = useState<Device[]>([]);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState("");
  useEffect(() => {
    if (!session) { setDevices([]); return; }
    const controller = new AbortController();
    const refresh = async () => {
      try {
        const next = await api<Device[]>("/api/admin/kiosks", {
          headers: { Authorization: `Bearer ${session}` }, signal: controller.signal,
        });
        if (!controller.signal.aborted) { setDevices(next); setError(""); }
      } catch (reason) {
        if (controller.signal.aborted) return;
        if (reason instanceof ApiError && reason.status === 401) onExpired();
        setError(reason instanceof Error ? reason.message : "Chargement des kiosques impossible.");
      }
    };
    void refresh();
    const interval = window.setInterval(() => void refresh(), 5000);
    return () => { controller.abort(); window.clearInterval(interval); };
  }, [session, onExpired]);

  const act = async (device: Device, action: "approve" | "revoke") => {
    if (!session) return;
    setBusy(device.id); setError("");
    try {
      await api(`/api/admin/kiosks/${encodeURIComponent(device.id)}/${action}`, {
        method: "POST", headers: { Authorization: `Bearer ${session}` },
      });
      setDevices((value) => action === "revoke" ? value.filter((item) => item.id !== device.id)
        : value.map((item) => item.id === device.id ? { ...item, approved: true } : item));
    } catch (reason) {
      if (reason instanceof ApiError && reason.status === 401) onExpired();
      setError(reason instanceof Error ? reason.message : "Modification impossible.");
    } finally { setBusy(""); }
  };

  return <section className="integration-panel kiosk-management"><div className="integration-heading"><span className="provider-symbol">◉</span><div><strong>Kiosques et microphones</strong><small>Autorise les appareils qui peuvent parler à Morwintar.</small></div></div>
    {!session ? <p>Connecte-toi ci-dessus pour approuver ou révoquer un kiosque.</p>
      : devices.length === 0 ? <p>Aucun kiosque relié. Sur l’appareil à connecter, ouvre le kiosque puis choisis « Relier ce kiosque ».</p>
      : <ul className="kiosk-device-list">{devices.map((device) => <li key={device.id}><div><strong>{device.name}</strong><span>{device.approved ? "Approuvé" : "En attente"} · <code>{device.code}</code></span></div><div className="kiosk-device-actions">
        {!device.approved && <button className="gold-button" disabled={!!busy} onClick={() => void act(device, "approve")}>Approuver</button>}
        <button className="quiet-button" disabled={!!busy} onClick={() => void act(device, "revoke")}>{device.approved ? "Révoquer" : "Refuser"}</button>
      </div></li>)}</ul>}
    <p>Vérifie le code affiché sur l’appareil avant de l’approuver. Révoquer bloque ses prochaines demandes vocales.</p>
    {error && <p className="voice-error" role="alert">{error}</p>}
  </section>;
}
