import { useCallback, useEffect, useState } from "react";

type Status = {
  enabled: boolean; available: boolean; connected: boolean; has_api_key: boolean;
  account?: { email: string | null; plan: string | null };
  error?: string | null;
  login?: { user_code: string; verification_url: string; expires_at: number } | null;
};
export function CodexConnection({ session, onExpired }: { session: string | null; onExpired: () => void }) {
  const [status, setStatus] = useState<Status | null>(null);
  const [consent, setConsent] = useState(false);
  const [key, setKey] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [copied, setCopied] = useState(false);
  const request = useCallback(async (path: string, body?: unknown, signal?: AbortSignal) => {
    const response = await fetch(`/api/admin/codex${path}`, {
      method: body === undefined ? "GET" : "POST", signal, cache: "no-store",
      headers: { Authorization: `Bearer ${session}`, "Content-Type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    if (response.status === 401) onExpired();
    const value = await response.json();
    if (!response.ok) throw new Error(value.error?.message ?? "Codex est indisponible.");
    return value;
  }, [session, onExpired]);
  useEffect(() => {
    setKey(""); setStatus(null); setError("");
    if (!session) return;
    const controller = new AbortController();
    let pending = false;
    const refresh = async () => {
      if (pending) return;
      pending = true;
      try { const value = await request("", undefined, controller.signal); if (!controller.signal.aborted) setStatus(value); }
      catch (reason) { if (!controller.signal.aborted) setError(reason instanceof Error ? reason.message : "Lecture Codex impossible."); }
      finally { pending = false; }
    };
    void refresh();
    const timer = window.setInterval(() => void refresh(), 5000);
    return () => { controller.abort(); window.clearInterval(timer); };
  }, [session, request]);
  const act = async (path: string, body: unknown) => {
    setBusy(true); setError("");
    try {
      const result = await request(path, body);
      if (path === "/api-key") { setKey(result.api_key); setCopied(false); }
      setStatus(await request(""));
    } catch (reason) { setError(reason instanceof Error ? reason.message : "Opération Codex impossible."); }
    finally { setBusy(false); }
  };
  return <section className="integration-panel codex-connection">
    <div className="integration-heading"><span className="provider-symbol">C</span><div><strong>Codex · abonnement ChatGPT</strong><small>Discussions et images pour Open WebUI et HubOne</small></div>{status?.connected && <span className="integration-connected">COMPTE RELIÉ</span>}</div>
    {!session ? <p>Connecte-toi à l’administration pour relier ton abonnement GPT.</p> : <>
      <p>Les messages et demandes d’images envoyés à cette passerelle sont transmis à OpenAI et utilisent les limites de ton abonnement. Les identifiants restent sur le serveur HubOne.</p>
      {status && !status.available && <p role="status">{status.enabled ? "Le CLI Codex est indisponible. Il est inclus dans l’image Docker HubOne; pour une installation native, configure HUBONE_CODEX_BIN." : "Codex est désactivé par HUBONE_CODEX_ENABLED."}</p>}
      {status?.connected ? <div className="integration-result"><span className="integration-check">✓</span><div><strong>{status.account?.email ?? "Compte GPT connecté"}</strong><p>Abonnement : {status.account?.plan ?? "Non précisé"}</p><button className="quiet-button" disabled={busy} onClick={() => void act("/disconnect", {})}>Déconnecter GPT</button></div></div>
        : status?.login ? <div className="device-flow-card"><div><h3>Autoriser HubOne dans ton compte GPT</h3><strong className="device-user-code">{status.login.user_code}</strong><a className="gold-button" href={status.login.verification_url} target="_blank" rel="noreferrer">Ouvrir l’autorisation OpenAI ↗</a><p>Expire vers {new Date(status.login.expires_at * 1000).toLocaleTimeString()}. HubOne vérifie automatiquement la connexion.</p></div></div>
        : <><label className="codex-consent"><input type="checkbox" checked={consent} onChange={(event) => setConsent(event.target.checked)} />J’autorise l’utilisation de mon abonnement GPT et l’envoi de mes requêtes à OpenAI.</label><button className="gold-button" disabled={busy || !consent || !status?.available} onClick={() => void act("/device", { consent: true })}>{busy ? "Connexion…" : "Obtenir un Device Code"}</button></>}
      <div className="integration-meta"><span>API OPEN WEBUI</span><code>{window.location.origin}/api/v1</code></div>
      <p>Utilise une clé HubOne dédiée dans Open WebUI. La générer à nouveau révoque immédiatement la précédente.</p>
      <button className="quiet-button" disabled={busy} onClick={() => void act("/api-key", {})}>{status?.has_api_key ? "Remplacer la clé API" : "Générer une clé API"}</button>
      {key && <div className="codex-api-key"><label>Clé affichée une seule fois<input readOnly value={key} autoComplete="off" spellCheck={false} /></label><button className="quiet-button" onClick={() => { void navigator.clipboard.writeText(key).then(() => setCopied(true)).catch(() => setError("Copie manuellement la clé affichée.")); }}>{copied ? "Copiée" : "Copier"}</button><button className="quiet-button" onClick={() => setKey("")}>Masquer</button></div>}
      <p>Dans Open WebUI, utilise <strong>Function Calling : Legacy</strong> pour ce modèle et laisse les paramètres avancés comme la température à <strong>Default</strong>. Ajoute une connexion séparée dans <strong>Images &amp; Videos</strong>, puis active Image dans le menu + de la conversation. Garde ton modèle de discussion sélectionné.</p>
      <small>Modèle d’images : <code>codex-image</code>. Le catalogue ne garantit pas l’accès : les droits et quotas sont vérifiés par OpenAI lors des requêtes.</small>
    </>}
    {status?.error && <p className="integration-error" role="alert">{status.error}</p>}
    {error && <p className="integration-error" role="alert">{error}</p>}
  </section>;
}
