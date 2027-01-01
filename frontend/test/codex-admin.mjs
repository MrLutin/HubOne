import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:http";
import { mkdtemp, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";
import { chromium } from "playwright-core";

test("admin consents to GPT login, receives a device code and manages a dedicated key", { timeout: 45000 }, async (t) => {
  const data = await mkdtemp(join(tmpdir(), "hubone-codex-ui-"));
  const reservation = createServer();
  reservation.listen(0, "127.0.0.1"); await once(reservation, "listening");
  const port = reservation.address().port;
  await new Promise((done) => reservation.close(done));
  const origin = `http://127.0.0.1:${port}`;
  const server = spawn(resolve("../backend/target/debug/hubone"), ["serve"], {
    detached: true,
    env: { ...process.env, HUBONE_BIND: `127.0.0.1:${port}`, HUBONE_DATA_DIR: data,
      HUBONE_TLS_ENABLED: "false", HUBONE_MDNS_ENABLED: "false", HUBONE_FRONTEND_DIR: resolve("dist"),
      HUBONE_ADMIN_PASSWORD: "codex-browser-test-only", HUBONE_CODEX_ENABLED: "true",
      HUBONE_CODEX_BIN: resolve("../deploy/fixtures/fake_codex.py") },
    stdio: ["ignore", "pipe", "inherit"],
  });
  let browser;
  t.after(async () => {
    await browser?.close();
    try { process.kill(-server.pid, "SIGTERM"); } catch {}
    await rm(data, { recursive: true, force: true });
  });
  await once(server.stdout, "data");
  browser = await chromium.launch({ executablePath: process.env.CHROME_BIN });
  const page = await browser.newPage();
  await page.goto(`${origin}/admin`);
  await page.getByRole("button", { name: "Connexions IA" }).click();
  await page.getByLabel("Mot de passe admin").fill("codex-browser-test-only");
  await page.getByRole("button", { name: "Ouvrir les connexions" }).click();
  const panel = page.locator(".codex-connection");
  await panel.getByText("Les messages et demandes d’images", { exact: false }).waitFor();
  assert.equal(await panel.getByRole("button", { name: "Obtenir un Device Code" }).isEnabled(), false);
  await panel.getByRole("checkbox").check();
  await panel.getByRole("button", { name: "Obtenir un Device Code" }).click();
  await panel.getByText("TEST-ONLY", { exact: true }).waitFor();
  assert.equal(await panel.getByRole("link", { name: "Ouvrir l’autorisation OpenAI" }).getAttribute("href"), "https://auth.openai.com/codex/device");
  await panel.getByText("test@example.invalid", { exact: true }).waitFor();
  await panel.getByRole("button", { name: "Générer une clé API" }).click();
  const key = await panel.getByLabel("Clé affichée une seule fois").inputValue();
  assert.ok(key.startsWith("hubone_"));
  assert.equal(await page.evaluate(() => Object.values(sessionStorage).some((value) => value.startsWith("hubone_"))), false);
  await panel.getByRole("button", { name: "Masquer", exact: true }).click();
  assert.equal(await panel.getByLabel("Clé affichée une seule fois").count(), 0);
  await page.setViewportSize({ width: 390, height: 844 });
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth), false);
  await panel.getByRole("button", { name: "Déconnecter GPT" }).click();
  await panel.getByRole("button", { name: "Obtenir un Device Code" }).waitFor();
});
