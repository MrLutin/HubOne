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

const number = new Intl.NumberFormat("fr-CA");

function App() {
  const [dashboard, setDashboard] = useState<Dashboard | null>(null);
  const [error, setError] = useState(false);

  useEffect(() => {
    fetch("/api/dashboard")
      .then((response) => {
        if (!response.ok) throw new Error("Dashboard indisponible");
        return response.json() as Promise<Dashboard>;
      })
      .then(setDashboard)
      .catch(() => setError(true));
  }, []);

  const today = new Intl.DateTimeFormat("fr-CA", {
    weekday: "long",
    month: "long",
    day: "numeric",
  }).format(new Date());

  return (
    <main className="shell">
      <aside className="rail" aria-label="Navigation">
        <div className="brand-mark">H</div>
        <button className="rail-button active" aria-label="Vue d’ensemble">◫</button>
        <button className="rail-button" aria-label="Projets">⌘</button>
        <button className="rail-button" aria-label="Assistants">✳</button>
        <div className="rail-spacer" />
        <button className="rail-button" aria-label="Réglages">⚙</button>
        <div className="avatar">M</div>
      </aside>

      <section className="content">
        <header className="topbar">
          <div className="wordmark">hub<span>one</span></div>
          <div className="topbar-right">
            <span className="demo-pill"><span className="pulse" /> PROTOTYPE</span>
            <span className="date">{today}</span>
          </div>
        </header>

        <div className="intro">
          <div>
            <div className="eyebrow">ESPACE PERSONNEL <span> / </span> TABLEAU DE BORD</div>
            <h1>Bonjour, M.</h1>
            <p className="subtitle">Un coup d’œil sur ce qui avance.</p>
          </div>
          <button className="quiet-button">＋ <span>Nouveau projet</span></button>
        </div>

        {error && <div className="notice">Le service HubOne ne répond pas encore.</div>}

        <section className="metrics" aria-label="Indicateurs">
          <article className="metric-card accent-card">
            <div className="metric-label">PROJETS ACTIFS</div>
            <div className="metric-value">{dashboard ? number.format(dashboard.active_projects) : "—"}<span className="metric-unit"> projets</span></div>
            <div className="metric-foot"><span className="tiny-dot mint" /> Tout est à jour</div>
          </article>
          <article className="metric-card">
            <div className="metric-label">TÂCHES OUVERTES</div>
            <div className="metric-value">{dashboard ? number.format(dashboard.open_tasks) : "—"}<span className="metric-unit"> tâches</span></div>
            <div className="metric-foot">À travers tes projets</div>
          </article>
          <article className="metric-card">
            <div className="metric-label">TEMPS CONCENTRÉ</div>
            <div className="metric-value">{dashboard ? dashboard.focus_hours.toFixed(1) : "—"}<span className="metric-unit"> h</span></div>
            <div className="metric-foot">Cette semaine</div>
          </article>
        </section>

        <div className="section-heading">
          <div>
            <div className="eyebrow">EN COURS</div>
            <h2>Tes projets</h2>
          </div>
          <button className="text-button">Voir tout <span>↗</span></button>
        </div>

        <section className="project-grid" aria-label="Projets">
          {dashboard?.projects.map((project) => (
            <article className="project-card" key={project.name}>
              <div className="project-top">
                <div className={`project-symbol ${project.color}`}>{project.name.slice(0, 1)}</div>
                <span className={`status status-${project.status === "En cours" ? "active" : project.status === "À surveiller" ? "watch" : "paused"}`}>
                  <span />{project.status}
                </span>
              </div>
              <h3>{project.name}</h3>
              <p className="project-description">{project.description}</p>
              <div className="progress-row"><span>Progression</span><span>{project.progress}%</span></div>
              <div className="progress-track"><div style={{ width: `${project.progress}%` }} /></div>
              <div className="next-line"><span>PROCHAINE ÉTAPE</span><strong>{project.next}</strong></div>
            </article>
          ))}
        </section>

        <section className="assistant-strip">
          <div className="assistant-orbit">✳</div>
          <div className="assistant-copy">
            <div className="eyebrow">ESPACE ASSISTANTS</div>
            <strong>Ton équipe IA, réunie au même endroit.</strong>
            <span>Les connexions aux assistants arriveront dans une prochaine version.</span>
          </div>
          <span className="coming-soon">BIENTÔT</span>
        </section>

        <footer>DONNÉES DE DÉMONSTRATION <span>•</span> HubOne 0.1.0</footer>
      </section>
    </main>
  );
}

export default App;
