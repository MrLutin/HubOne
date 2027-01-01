import { CodexConnection } from "./CodexConnection";
import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import { followReloads } from "./liveReload";
import { KioskManagement, KioskVoice } from "./KioskVoice";

type Project = {
  name: string;
  description: string;
  progress: number;
  status: "En cours" | "À surveiller" | "En pause";
  color: string;
  next: string;
};

type Dashboard = {
  active_projects: number;
  open_tasks: number;
  focus_hours: number;
  projects: Project[];
};
type SetupInfo = { configured: boolean; admin_url: string; root_ca_url: string | null };
type MrlutinMediaStatus = {
  configured: boolean;
  connected: boolean;
  phase: string;
  issuer: string;
  account: string | null;
  user_code: string | null;
  verification_uri: string | null;
  verification_uri_complete: string | null;
  qr_svg: string | null;
  expires_at: number | null;
  error: string | null;
};

type AdminSection = "overview" | "connections" | "wakeworlds";

const number = new Intl.NumberFormat("fr-CA");
const navItems: { id: AdminSection; label: string; icon: string }[] = [
  { id: "overview", label: "Vue d’ensemble", icon: "⌂" },
  { id: "connections", label: "Connexions IA", icon: "✦" },
  { id: "wakeworlds", label: "WakeWorlds", icon: "◈" },
];

function App() {
  const route = window.location.pathname.replace(/\/+$/, "") || "/";
  const kiosk = route !== "/admin";
  const [dashboard, setDashboard] = useState<Dashboard | null>(null);
  const [apiOnline, setApiOnline] = useState(false);
  const [setupInfo, setSetupInfo] = useState<SetupInfo | null>(null);
  const [section, setSection] = useState<AdminSection>("overview");
  const [now, setNow] = useState(new Date());

  useEffect(() => {
    const stop = followReloads();
    const request = new AbortController();
    const get = async <T,>(path: string): Promise<T> => {
      const response = await fetch(path, {
        signal: request.signal,
        cache: "no-store",
      });
      if (!response.ok) throw new Error("API indisponible");
      return response.json() as Promise<T>;
    };

    void Promise.allSettled([
      get<Dashboard>("/api/dashboard"),
      get<SetupInfo>("/api/setup"),
    ]).then(([data, setup]) => {
      if (request.signal.aborted) return;
      if (data.status === "fulfilled") setDashboard(data.value);
      if (setup.status === "fulfilled") setSetupInfo(setup.value);
      setApiOnline(data.status === "fulfilled");
    });

    const tick = window.setInterval(() => setNow(new Date()), 30_000);
    return () => {
      stop();
      request.abort();
      window.clearInterval(tick);
    };
  }, []);

  return kiosk ? (
    <KioskScreen now={now} dashboard={dashboard} apiOnline={apiOnline} setupInfo={setupInfo} />
  ) : (
    <AdminScreen
      now={now}
      dashboard={dashboard}
      apiOnline={apiOnline}
      section={section}
      setSection={setSection}
      setupInfo={setupInfo}
    />
  );
}

function Rune() {
  return (
    <svg className="othala" aria-hidden="true" viewBox="0 0 48 64" fill="none" stroke="currentColor" strokeWidth="4" strokeLinejoin="round">
      <path d="M5 60 42 25 24 5 6 25 43 60" />
    </svg>
  );
}

function KioskScreen({ now, dashboard, apiOnline, setupInfo }: { now: Date; dashboard: Dashboard | null; apiOnline: boolean; setupInfo: SetupInfo | null }) {
  const time = new Intl.DateTimeFormat("fr-CA", { hour: "2-digit", minute: "2-digit" }).format(now);
  const date = new Intl.DateTimeFormat("fr-CA", { weekday: "long", month: "long", day: "numeric" }).format(now);
  const localCameraOrigin = ["localhost", "127.0.0.1", "[::1]"].includes(window.location.hostname);

  if (setupInfo && !setupInfo.configured) return <SetupKioskScreen now={now} info={setupInfo} />;
  return (
    <main className="kiosk-screen">
      <div className="kiosk-grain" />
      <header className="kiosk-header">
        <a className="kiosk-brand" href="/" aria-label="HubOne kiosk">
          <span className="brand-sigil">H</span><span>HUB<span className="gold">ONE</span></span>
        </a>
        <div className="kiosk-date"><span>{date}</span><strong>{time}</strong></div>
        <a className="admin-link" href="/admin" title="Ouvrir le panneau d’administration">⚙ <span>CONSEIL</span></a>
      </header>

      <div className="kiosk-layout">
        <aside className="kiosk-side left-side">
          <div className="side-heading"><span className="rune"><Rune /></span> CHRONIQUES</div>
          <div className="side-rule" />
          <div className="kiosk-stat"><span>PROJETS EN VEILLE</span><strong>{dashboard ? number.format(dashboard.active_projects) : "—"}</strong></div>
          <div className="side-rule" />
          <div className="kiosk-stat"><span>QUÊTES OUVERTES</span><strong>{dashboard ? number.format(dashboard.open_tasks) : "—"}</strong></div>
          <div className="project-list">
            {dashboard?.projects.slice(0, 3).map((project, index) => (
              <div className="quest-row" key={project.name}><span className="quest-index">0{index + 1}</span><div><strong>{project.name}</strong><small>{project.status}</small></div></div>
            ))}
          </div>
        </aside>

        <section className="presence" aria-label="Présence de Morwintar">
          <div className="presence-caption">VEILLE DE L’ARCHIMAGE</div>
          <div className="arcane-stage" data-motion={new URLSearchParams(location.search).get("motion")}>
            <div className="orbit orbit-one" /><div className="orbit orbit-two" /><div className="orbit orbit-three" />
            <div className="sigil-ring"><span className="sigil-mark"><Rune /></span><i className="sigil-dot dot-a" /><i className="sigil-dot dot-b" /><i className="sigil-dot dot-c" /></div>
            <div className="light-core" />
          </div>
          <div className="presence-title"><span>GARDIEN DU FOYER</span><h1>Morwintar</h1><p>Les chemins sont ouverts. Je veille sur tes mondes.</p></div>
          <div className={`presence-status ${apiOnline ? "online" : "offline"}`}><i />{apiOnline ? "LE SANCTUAIRE EST ÉVEILLÉ" : "SANCTUAIRE HORS LIGNE"}</div>
          <KioskVoice />
        </section>

        <aside className="kiosk-side right-side">
          <div className="side-heading"><span className="rune">☽</span> LE GRIMOIRE</div>
          <div className="side-rule" />
          <div className="world-card">
            <span className="world-mark">✧</span><div><span>MONDE ACTIF</span><strong>Le Refuge</strong><small>Un lieu encore à façonner</small></div>
          </div>
          <div className="side-rule" />
          <div className="kiosk-stat"><span>ALLIÉS RELIÉS</span><strong className="small-value">À CONFIGURER</strong></div>
          <div className="ambient-note"><span>✦</span><p>« Toute grande aventure commence par un seuil. »</p></div>
        </aside>
      </div>

      <CameraPreview enabled={localCameraOrigin} />
      <footer className="kiosk-footer"><span><i className={apiOnline ? "good-dot" : "bad-dot"} /> HUBONE · VEILLE LOCALE</span><span>UN FOYER POUR TES MONDES</span><a href="/admin">ACCÈS AU CONSEIL ↗</a></footer>
    </main>
  );
}

type CameraState = "starting" | "live" | "blocked" | "unavailable";

function CameraPreview({ enabled }: { enabled: boolean }) {
  const videoRef = useRef<HTMLVideoElement>(null);
  const [state, setState] = useState<CameraState>("starting");

  useEffect(() => {
    if (!enabled) return;

    let active = true;
    let stream: MediaStream | null = null;
    const startCamera = async () => {
      if (!navigator.mediaDevices?.getUserMedia) {
        setState("unavailable");
        return;
      }

      try {
        stream = await navigator.mediaDevices.getUserMedia({
          audio: false,
          video: {
            width: { ideal: 320 },
            height: { ideal: 180 },
            frameRate: { ideal: 8, max: 10 },
          },
        });
        if (!active) {
          stream.getTracks().forEach((track) => track.stop());
          return;
        }

        const video = videoRef.current;
        if (!video) {
          stream.getTracks().forEach((track) => track.stop());
          setState("unavailable");
          return;
        }
        video.srcObject = stream;
        await video.play();
        if (active) setState("live");
      } catch (error) {
        stream?.getTracks().forEach((track) => track.stop());
        if (videoRef.current) videoRef.current.srcObject = null;
        const name = error instanceof DOMException ? error.name : "";
        if (active) setState(name === "NotAllowedError" || name === "SecurityError" ? "blocked" : "unavailable");
      }
    };

    void startCamera();
    return () => {
      active = false;
      stream?.getTracks().forEach((track) => track.stop());
      if (videoRef.current) videoRef.current.srcObject = null;
    };
  }, [enabled]);

  if (!enabled) return null;

  const label = {
    starting: "ACTIVATION…",
    live: "CAMÉRA ACTIVE",
    blocked: "AUTORISATION REQUISE",
    unavailable: "CAMÉRA INDISPONIBLE",
  }[state];

  return (
    <section className="camera-card" aria-label="Aperçu de la caméra locale">
      <div className="camera-heading"><span>VEILLE VISUELLE</span><strong className={`camera-state ${state}`}><i />{label}</strong></div>
      <div className="camera-frame">
        <video className={state === "live" ? "visible" : "hidden"} ref={videoRef} autoPlay muted playsInline aria-label="Aperçu vidéo de la caméra locale" />
        {state !== "live" && (
          <div className="camera-placeholder"><span>◉</span><small>{state === "blocked" ? "Autorise la caméra dans Chromium" : state === "starting" ? "Connexion au regard…" : "Aucun flux vidéo détecté"}</small></div>
        )}
      </div>
      <small className="camera-footnote">APERÇU LOCAL · AUCUN ENREGISTREMENT</small>
    </section>
  );
}

function SetupKioskScreen({ now, info }: { now: Date; info: SetupInfo }) {
  const time = new Intl.DateTimeFormat("fr-CA", { hour: "2-digit", minute: "2-digit" }).format(now);
  return <main className="kiosk-screen setup-kiosk"><div className="kiosk-grain" /><header className="kiosk-header"><a className="kiosk-brand" href="/"><span className="brand-sigil">H</span><span>HUB<span className="gold">ONE</span></span></a><div className="kiosk-date"><span>LE SANCTUAIRE S’ÉVEILLE</span><strong>{time}</strong></div></header><section className="setup-kiosk-content"><div className="setup-kiosk-emblem"><div className="setup-kiosk-orbit"/><span><Rune /></span></div><div className="presence-caption">PREMIÈRE VEILLE</div><h1>Quelques réglages<br/>restent à accomplir.</h1><p>Ouvre le conseil depuis ton téléphone ou ton ordinateur pour préparer les connexions et les WakeWorlds de Morwintar.</p><a className="setup-url" href={info.admin_url}><span>CONSEIL D’ADMINISTRATION</span><strong>{info.admin_url}</strong><small>Ouvre cette adresse sur un appareil du même réseau</small></a><div className="setup-qr"><img src="/api/setup/qr.svg" alt={`Code QR pour ouvrir ${info.admin_url}`} /><span>SCANNER POUR OUVRIR LE CONSEIL</span></div>{info.root_ca_url && <a className="setup-certificate" href={info.root_ca_url} download>↓ Télécharger le certificat local pour approuver HTTPS</a>}<KioskVoice /><div className="setup-kiosk-foot"><i/> Morwintar attend au seuil.</div></section><footer className="kiosk-footer"><span><i className="good-dot"/> HUBONE · VEILLE LOCALE</span><span>CONFIGURATION INITIALE REQUISE</span><a href={info.admin_url}>OUVRIR LE CONSEIL ↗</a></footer></main>;
}

function AdminScreen({
  now,
  dashboard,
  apiOnline,
  section,
  setSection,
  setupInfo,
}: {
  now: Date;
  dashboard: Dashboard | null;
  apiOnline: boolean;
  section: AdminSection;
  setSection: (section: AdminSection) => void;
  setupInfo: SetupInfo | null;
}) {
  useEffect(() => {
    const onSection = (event: Event) => {
      const next = (event as CustomEvent<AdminSection>).detail;
      if (next === "connections" || next === "wakeworlds") setSection(next);
    };
    window.addEventListener("hubone-section", onSection);
    return () => window.removeEventListener("hubone-section", onSection);
  }, [setSection]);
  const today = new Intl.DateTimeFormat("fr-CA", { weekday: "long", month: "long", day: "numeric" }).format(now);
  return (
    <main className="admin-shell">
      <aside className="admin-rail">
        <a href="/admin" className="admin-mark">H</a>
        <div className="admin-nav">
          {navItems.map((item) => <button key={item.id} className={section === item.id ? "selected" : ""} onClick={() => setSection(item.id)} aria-label={item.label} title={item.label}>{item.icon}</button>)}
        </div>
        <div className="rail-bottom"><a href="/" title="Voir le kiosk">◉</a><div className="admin-avatar">M</div></div>
      </aside>
      <section className="admin-main">
        <header className="admin-topbar"><div className="admin-wordmark">HUB<span>ONE</span><small>CONSEIL</small></div><div className="admin-top-right"><span className={`api-indicator ${apiOnline ? "connected" : ""}`}><i />{apiOnline ? "SERVICE EN LIGNE" : "SERVICE HORS LIGNE"}</span><span className="admin-date">{today}</span></div></header>
        <div className="admin-body">
          {section === "overview" && <Overview dashboard={dashboard} setupInfo={setupInfo} />}
          {section === "connections" && <Connections />}
          {section === "wakeworlds" && <WakeWorlds />}
          <footer className="admin-footer"><span>HUBONE · ESPACE D’ADMINISTRATION</span><a href="/">Retour au kiosk ↗</a></footer>
        </div>
      </section>
    </main>
  );
}

function Overview({ dashboard, setupInfo }: { dashboard: Dashboard | null; setupInfo: SetupInfo | null }) {
  return <>
    <div className="admin-intro"><div><div className="admin-eyebrow">LE CONSEIL <span>/</span> VUE D’ENSEMBLE</div><h1>Bienvenue au conseil.</h1><p>Prépare le sanctuaire de Morwintar et rassemble tes mondes.</p></div><a className="gold-button" href="/">◉ <span>Voir le kiosk</span></a></div>
    <section className="setup-banner"><div className="setup-seal">!</div><div className="setup-copy"><span>{setupInfo?.configured ? "SANCTUAIRE PRÊT" : "PREMIÈRE VISITE"}</span><strong>{setupInfo?.configured ? "La configuration initiale est terminée." : "Les réglages du sanctuaire restent à finaliser."}</strong><p>{setupInfo?.configured ? "Tu peux continuer à gérer les connexions et les WakeWorlds ci-dessous." : `Ouvre le conseil sur un appareil du même réseau : ${setupInfo?.admin_url ?? "adresse en cours de détection"}`}</p></div><button disabled={!setupInfo || setupInfo.configured} onClick={() => void finishSetup()}>{setupInfo?.configured ? "Configuration terminée" : "Terminer la configuration"} <span>↗</span></button></section>
    <div className="admin-section-title"><div><div className="admin-eyebrow">TON SANCTUAIRE</div><h2>Les fondations</h2></div><span className="prototype-tag">APERÇU</span></div>
    <section className="admin-stats"><article><span>PROJETS</span><strong>{dashboard ? number.format(dashboard.active_projects) : "—"}</strong><small>Chroniques en cours</small></article><article><span>CONNEXIONS</span><strong>0</strong><small>Aucun allié configuré</small></article><article><span>WAKEWORLDS</span><strong>0</strong><small>Aucun monde éveillé</small></article></section>
    <section className="admin-cards" id="setup-steps"><button className="admin-card" onClick={() => window.dispatchEvent(new CustomEvent("hubone-section", { detail: "connections" }))}><span className="card-icon">✦</span><div><span>ÉTAPE 01</span><h3>Relier un assistant</h3><p>Prépare les connexions vers tes assistants et services.</p></div><b>↗</b></button><button className="admin-card" onClick={() => window.dispatchEvent(new CustomEvent("hubone-section", { detail: "wakeworlds" }))}><span className="card-icon">◈</span><div><span>ÉTAPE 02</span><h3>Créer un WakeWorld</h3><p>Choisis les informations et projets visibles dans ton kiosk.</p></div><b>↗</b></button></section>
    <div className="prototype-note"><span>i</span><p>La navigation et les écrans de gestion sont prêts pour le prototype. Les connexions, WakeWorlds et l’état de configuration attendent encore leur API de sauvegarde.</p></div>
  </>;
}

async function finishSetup() {
  await fetch("/api/setup/complete", { method: "POST" });
  window.location.reload();
}

function AccountDiagnostics({ session, connected }: { session: string; connected: boolean }) {
  const [data, setData] = useState<Record<string, unknown> | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const refresh = useCallback(async () => {
    setBusy(true);
    setError("");
    try {
      const response = await fetch("/api/integrations/mrlutin-media/diagnostics", {
        headers: { Authorization: `Bearer ${session}` }, cache: "no-store",
      });
      const value = await response.json();
      if (!response.ok) throw new Error(value.error ?? "Diagnostic indisponible.");
      setData(value);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Diagnostic indisponible.");
    } finally { setBusy(false); }
  }, [session]);
  useEffect(() => { setData(null); void refresh(); }, [refresh, connected]);
  const profile = connected && data?.userinfo && typeof data.userinfo === "object"
    ? data.userinfo as Record<string, unknown> : null;
  return <section className="account-diagnostics">
    {profile && <><h3>Compte connecté</h3><dl>{[
      ["Nom", "name"], ["Identifiant", "preferred_username"], ["Courriel", "email"],
      ["Courriel vérifié", "email_verified"], ["Rôle", "role"], ["ID du compte", "sub"],
    ].map(([label, key]) => profile[key] !== undefined && <div key={key}><dt>{label}</dt><dd>{String(profile[key])}</dd></div>)}</dl></>}
    {data?.userinfo_error ? <p role="status">Profil indisponible : {String(data.userinfo_error)}</p> : null}
    <details><summary>Diagnostic de l’issuer — données accessibles</summary>
      <p>Métadonnées OIDC, clés publiques et tous les champs UserInfo autorisés. Les jetons et secrets sont masqués. Ces données de compte restent réservées à l’admin.</p>
      <button className="quiet-button" disabled={busy} onClick={() => void refresh()}>{busy ? "Lecture…" : "Actualiser le diagnostic"}</button>
      {data && <pre>{JSON.stringify(data, null, 2)}</pre>}
    </details>
    {error && <p role="alert">{error}</p>}
  </section>;
}

function Connections() {
  const [session, setSession] = useState<string | null>(() => window.sessionStorage.getItem("hubone-admin-session"));
  const [password, setPassword] = useState("");
  const [status, setStatus] = useState<MrlutinMediaStatus | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!session) {
      setStatus(null);
      return;
    }
    let active = true;
    const refresh = async () => {
      try {
        const response = await fetch("/api/integrations/mrlutin-media", {
          headers: { Authorization: `Bearer ${session}` },
          cache: "no-store",
        });
        if (response.status === 401) {
          window.sessionStorage.removeItem("hubone-admin-session");
          if (active) {
            setSession(null);
            setError("La session admin a expiré. Reconnecte-toi.");
          }
          return;
        }
        if (!response.ok) throw new Error("Impossible de charger l’état de la connexion.");
        const value = await response.json() as MrlutinMediaStatus;
        if (active) setStatus(value);
      } catch (reason) {
        if (active) setError(reason instanceof Error ? reason.message : "HubOne est injoignable.");
      }
    };
    void refresh();
    const timer = window.setInterval(() => void refresh(), 4000);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [session]);

  const expireSession = useCallback(() => {
    window.sessionStorage.removeItem("hubone-admin-session");
    setSession(null);
  }, []);

  const signIn = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    setBusy(true);
    setError("");
    try {
      const response = await fetch("/api/admin/login", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ password }),
      });
      const result = await response.json() as { token?: string; error?: string };
      if (!response.ok || !result.token) throw new Error(result.error ?? "Connexion admin refusée.");
      window.sessionStorage.setItem("hubone-admin-session", result.token);
      setPassword("");
      setSession(result.token);
      setError("");
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Connexion admin impossible.");
    } finally {
      setBusy(false);
    }
  };

  const beginDeviceFlow = async () => {
    if (!session) return;
    setBusy(true);
    setError("");
    try {
      const response = await fetch("/api/integrations/mrlutin-media/device", {
        method: "POST",
        headers: { Authorization: `Bearer ${session}` },
      });
      const result = await response.json() as MrlutinMediaStatus & { error?: string };
      if (response.status === 401) {
        window.sessionStorage.removeItem("hubone-admin-session");
        setSession(null);
        throw new Error("La session admin a expiré. Reconnecte-toi.");
      }
      if (!response.ok) throw new Error(result.error ?? "Impossible de commencer la connexion.");
      setStatus(result);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Impossible de commencer la connexion.");
    } finally {
      setBusy(false);
    }
  };

  const disconnect = async () => {
    if (!session) return;
    setBusy(true);
    try {
      const response = await fetch("/api/integrations/mrlutin-media/disconnect", {
        method: "POST",
        headers: { Authorization: `Bearer ${session}` },
      });
      if (!response.ok) throw new Error("Impossible de retirer la connexion.");
      setStatus(await response.json() as MrlutinMediaStatus);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : "Impossible de retirer la connexion.");
    } finally {
      setBusy(false);
    }
  };

  const signOut = async () => {
    if (session) {
      await fetch("/api/admin/logout", {
        method: "POST",
        headers: { Authorization: `Bearer ${session}` },
      }).catch(() => undefined);
    }
    window.sessionStorage.removeItem("hubone-admin-session");
    setSession(null);
    setStatus(null);
  };

  return <>
    <div className="admin-intro"><div><div className="admin-eyebrow">LE CONSEIL <span>/</span> CONNEXIONS</div><h1>Rassembler les alliés.</h1><p>Relie MrLutin Media à HubOne pour commencer.</p></div></div>
    <section className="integration-panel">
      <div className="integration-heading"><span className="provider-symbol">M</span><div><strong>MrLutin Media</strong><small>Connexion de compte avec OAuth Device Flow</small></div>{status?.connected && <span className="integration-connected">COMPTE RELIÉ</span>}</div>
      {!session ? <form className="admin-login" onSubmit={(event) => void signIn(event)}>
        <div><span className="admin-eyebrow">ACCÈS ADMIN</span><h2>Confirme ton accès.</h2><p>Le mot de passe local protège les opérations de connexion depuis le réseau.</p></div>
        <label>Mot de passe admin<input type="password" autoComplete="current-password" value={password} onChange={(event) => setPassword(event.target.value)} required /></label>
        <button className="gold-button" disabled={busy || !password}>{busy ? "Connexion…" : "Ouvrir les connexions"}</button>
      </form> : <>
        <div className="integration-meta"><span>ISSUER</span><code>{status?.issuer ?? "Chargement…"}</code>{status && <span className="prototype-tag">{status.issuer.includes("laravel.cloud") ? "PREVIEW" : "PRODUCTION"}</span>}</div>
        {status?.connected ? <div className="integration-result"><span className="integration-check">✓</span><div><strong>Compte relié</strong><p>{status.account ?? "Autorisation accordée"}</p><button className="quiet-button" onClick={() => void disconnect()} disabled={busy}>Déconnecter</button></div></div>
          : status?.phase === "pending" ? <div className="device-flow-card"><div><span className="admin-eyebrow">AUTORISATION EN ATTENTE</span><h2>Confirme la connexion</h2><p>Scanne le code QR ou ouvre le site MrLutin Media, puis saisis ce code.</p><strong className="device-user-code">{status.user_code}</strong>{status.verification_uri && <a className="gold-button" href={status.verification_uri_complete ?? status.verification_uri} target="_blank" rel="noreferrer">Ouvrir MrLutin Media ↗</a>}</div>{status.qr_svg && <img className="device-qr" src={`data:image/svg+xml,${encodeURIComponent(status.qr_svg)}`} alt="Code QR pour autoriser HubOne" />}</div>
          : <div className="integration-result"><span className="integration-check">✦</span><div><strong>{status?.phase === "needs_client_id" ? "Client OAuth à configurer" : status?.phase === "expired" ? "Autorisation expirée" : "Prêt à connecter"}</strong><p>{status?.phase === "needs_client_id" ? "Ajoute le client_id public HubOne dans /etc/hubone/hubone.env, puis redémarre hubone.service." : status?.error ?? "HubOne utilisera l’issuer associé à cette version."}</p><button className="gold-button" onClick={() => void beginDeviceFlow()} disabled={busy || !status?.configured}>{busy ? "Préparation…" : "Connecter le compte"}</button></div></div>}
        <AccountDiagnostics session={session} connected={status?.connected ?? false} />
        {status && <button className="quiet-button integration-logout" onClick={() => void signOut()}>Fermer la session admin</button>}
      </>}
      {error && <p className="integration-error" role="alert">{error}</p>}
    </section>
    <CodexConnection session={session} onExpired={expireSession} />
    <KioskManagement session={session} onExpired={expireSession} />
    <section className="connection-list"><div className="admin-section-title"><div><div className="admin-eyebrow">CONNECTEURS ENVISAGÉS</div><h2>Les portes à ouvrir</h2></div></div><div className="provider-row"><span className="provider-symbol">H</span><div><strong>Hermes</strong><small>Assistant personnel</small></div><span>À CONFIGURER</span></div><div className="provider-row"><span className="provider-symbol">O</span><div><strong>OpenClaw</strong><small>Agent et outils</small></div><span>À CONFIGURER</span></div><div className="provider-row"><span className="provider-symbol">✧</span><div><strong>Autres assistants</strong><small>GPT, Claude Code et connecteurs personnalisés</small></div><span>BIENTÔT</span></div></section>
  </>;
}

function WakeWorlds() {
  return <>
    <div className="admin-intro"><div><div className="admin-eyebrow">LE CONSEIL <span>/</span> WAKEWORLDS</div><h1>Éveiller tes mondes.</h1><p>Compose des espaces vivants à afficher sur le kiosk selon tes projets.</p></div><button className="gold-button" disabled>＋ <span>Nouveau WakeWorld</span></button></div>
    <div className="wakeworld-feature"><div className="world-art"><div className="world-orbit" /><span>◈</span></div><div><span className="admin-eyebrow">EXEMPLE DE MONDE</span><h2>Le Refuge</h2><p>Un espace central pour les projets, les nouvelles et la présence de Morwintar.</p><div className="world-chips"><span>Projets</span><span>Activité</span><span>Assistant</span></div></div><span className="prototype-tag">APERÇU</span></div>
    <div className="prototype-note"><span>i</span><p>Un WakeWorld déterminera les panneaux, les données et les assistants visibles sur l’écran d’accueil. La création et la sauvegarde ne sont pas encore reliées.</p></div>
  </>;
}

export default App;
