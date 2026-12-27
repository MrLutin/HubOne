import { useEffect, useState } from "react";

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
type SetupInfo = { configured: boolean; admin_url: string };

type AdminSection = "overview" | "connections" | "wakeworlds";

const number = new Intl.NumberFormat("fr-CA");
const navItems: { id: AdminSection; label: string; icon: string }[] = [
  { id: "overview", label: "Vue d’ensemble", icon: "⌂" },
  { id: "connections", label: "Connexions IA", icon: "✦" },
  { id: "wakeworlds", label: "WakeWorlds", icon: "◈" },
];

function App() {
  const kiosk = window.location.pathname.replace(/\/$/, "") === "/kiosk";
  const [dashboard, setDashboard] = useState<Dashboard | null>(null);
  const [apiOnline, setApiOnline] = useState(false);
  const [setupInfo, setSetupInfo] = useState<SetupInfo | null>(null);
  const [section, setSection] = useState<AdminSection>("overview");
  const [now, setNow] = useState(new Date());

  useEffect(() => {
    let pending: AbortController | undefined;
    const refresh = async () => {
      pending?.abort();
      const request = new AbortController();
      pending = request;
      const get = async <T,>(path: string): Promise<T> => {
        const response = await fetch(path, {
          signal: request.signal,
          cache: "no-store",
        });
        if (!response.ok) throw new Error("API indisponible");
        return response.json() as Promise<T>;
      };

      // Keep the last frame on screen until the next snapshot is ready.
      const [data, setup] = await Promise.allSettled([
        get<Dashboard>("/api/dashboard"),
        get<SetupInfo>("/api/setup"),
      ]);
      if (request.signal.aborted) return;
      if (data.status === "fulfilled") setDashboard(data.value);
      if (setup.status === "fulfilled") setSetupInfo(setup.value);
      setApiOnline(data.status === "fulfilled");
      setNow(new Date());
    };

    const tick = window.setInterval(() => setNow(new Date()), 30_000);
    void refresh();
    const events = kiosk ? new EventSource("/api/kiosk/events") : null;
    let previous: string | undefined;
    if (events) {
      events.onmessage = ({ data }: MessageEvent<string>) => {
        const old = previous;
        previous = data;
        if (!old) return;
        if (old.split("/")[0] !== data.split("/")[0]) {
          // A new build needs its JS and CSS. Stay in the same browser session.
          events.close();
          window.location.reload();
          return;
        }
        void refresh();
      };
    }
    return () => {
      events?.close();
      pending?.abort();
      window.clearInterval(tick);
    };
  }, [kiosk]);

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

  if (setupInfo && !setupInfo.configured) return <SetupKioskScreen now={now} info={setupInfo} />;
  return (
    <main className="kiosk-screen">
      <div className="kiosk-grain" />
      <header className="kiosk-header">
        <a className="kiosk-brand" href="/kiosk" aria-label="HubOne kiosk">
          <span className="brand-sigil">H</span><span>HUB<span className="gold">ONE</span></span>
        </a>
        <div className="kiosk-date"><span>{date}</span><strong>{time}</strong></div>
        <a className="admin-link" href="/" title="Ouvrir le panneau d’administration">⚙ <span>CONSEIL</span></a>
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

      <footer className="kiosk-footer"><span><i className={apiOnline ? "good-dot" : "bad-dot"} /> HUBONE · VEILLE LOCALE</span><span>UN FOYER POUR TES MONDES</span><a href="/">ACCÈS AU CONSEIL ↗</a></footer>
    </main>
  );
}

function SetupKioskScreen({ now, info }: { now: Date; info: SetupInfo }) {
  const time = new Intl.DateTimeFormat("fr-CA", { hour: "2-digit", minute: "2-digit" }).format(now);
  return <main className="kiosk-screen setup-kiosk"><div className="kiosk-grain" /><header className="kiosk-header"><a className="kiosk-brand" href="/kiosk"><span className="brand-sigil">H</span><span>HUB<span className="gold">ONE</span></span></a><div className="kiosk-date"><span>LE SANCTUAIRE S’ÉVEILLE</span><strong>{time}</strong></div></header><section className="setup-kiosk-content"><div className="setup-kiosk-emblem"><div className="setup-kiosk-orbit"/><span><Rune /></span></div><div className="presence-caption">PREMIÈRE VEILLE</div><h1>Quelques réglages<br/>restent à accomplir.</h1><p>Ouvre le conseil depuis ton téléphone ou ton ordinateur pour préparer les connexions et les WakeWorlds de Morwintar.</p><a className="setup-url" href={info.admin_url}><span>CONSEIL D’ADMINISTRATION</span><strong>{info.admin_url}</strong><small>Ouvre cette adresse sur un appareil du même réseau</small></a><div className="setup-qr"><img src="/api/setup/qr.svg" alt={`Code QR pour ouvrir ${info.admin_url}`} /><span>SCANNER POUR OUVRIR LE CONSEIL</span></div><div className="setup-kiosk-foot"><i/> Morwintar attend au seuil.</div></section><footer className="kiosk-footer"><span><i className="good-dot"/> HUBONE · VEILLE LOCALE</span><span>CONFIGURATION INITIALE REQUISE</span><a href={info.admin_url}>OUVRIR LE CONSEIL ↗</a></footer></main>;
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
        <a href="/" className="admin-mark">H</a>
        <div className="admin-nav">
          {navItems.map((item) => <button key={item.id} className={section === item.id ? "selected" : ""} onClick={() => setSection(item.id)} aria-label={item.label} title={item.label}>{item.icon}</button>)}
        </div>
        <div className="rail-bottom"><a href="/kiosk" title="Voir le kiosk">◉</a><div className="admin-avatar">M</div></div>
      </aside>
      <section className="admin-main">
        <header className="admin-topbar"><div className="admin-wordmark">HUB<span>ONE</span><small>CONSEIL</small></div><div className="admin-top-right"><span className={`api-indicator ${apiOnline ? "connected" : ""}`}><i />{apiOnline ? "SERVICE EN LIGNE" : "SERVICE HORS LIGNE"}</span><span className="admin-date">{today}</span></div></header>
        <div className="admin-body">
          {section === "overview" && <Overview dashboard={dashboard} setupInfo={setupInfo} />}
          {section === "connections" && <Connections />}
          {section === "wakeworlds" && <WakeWorlds />}
          <footer className="admin-footer"><span>HUBONE · ESPACE D’ADMINISTRATION</span><a href="/kiosk">Retour au kiosk ↗</a></footer>
        </div>
      </section>
    </main>
  );
}

function Overview({ dashboard, setupInfo }: { dashboard: Dashboard | null; setupInfo: SetupInfo | null }) {
  return <>
    <div className="admin-intro"><div><div className="admin-eyebrow">LE CONSEIL <span>/</span> VUE D’ENSEMBLE</div><h1>Bienvenue au conseil.</h1><p>Prépare le sanctuaire de Morwintar et rassemble tes mondes.</p></div><a className="gold-button" href="/kiosk">◉ <span>Voir le kiosk</span></a></div>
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

function Connections() {
  return <>
    <div className="admin-intro"><div><div className="admin-eyebrow">LE CONSEIL <span>/</span> CONNEXIONS</div><h1>Rassembler les alliés.</h1><p>Configure ici les assistants qui pourront prendre part à tes mondes.</p></div><button className="gold-button" disabled>＋ <span>Nouvelle connexion</span></button></div>
    <div className="empty-panel"><div className="empty-emblem">✦</div><div className="admin-eyebrow">AUCUNE CONNEXION</div><h2>La salle des alliances est encore vide.</h2><p>Les connecteurs pour Hermes, OpenClaw, GPT et Claude seront gérés depuis cette page.</p><span className="prototype-tag">GESTION À RELIER À L’API</span></div>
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
