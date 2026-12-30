import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createServer } from "node:http";
import { mkdtemp, mkdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";
import { chromium } from "playwright-core";

test("approved kiosk uses its microphone, releases it, and plays its own response", { timeout: 45000 }, async (t) => {
  const data = await mkdtemp(join(tmpdir(), "hubone-browser-voice-"));
  const wav = Buffer.alloc(44 + 3200);
  wav.write("RIFF", 0); wav.writeUInt32LE(wav.length - 8, 4); wav.write("WAVEfmt ", 8);
  wav.writeUInt32LE(16, 16); wav.writeUInt16LE(1, 20); wav.writeUInt16LE(1, 22);
  wav.writeUInt32LE(16000, 24); wav.writeUInt32LE(32000, 28);
  wav.writeUInt16LE(2, 32); wav.writeUInt16LE(16, 34); wav.write("data", 36); wav.writeUInt32LE(3200, 40);
  const calls = [];
  const services = createServer(async (req, res) => {
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const body = Buffer.concat(chunks);
    calls.push(req.url);
    if (req.url === "/stt") {
      assert.ok(body.includes(Buffer.from('filename="voice.webm"')));
      assert.ok(body.length > 64);
      res.end(JSON.stringify({ text: "Combien font deux plus deux ?" }));
    } else if (req.url === "/llm") {
      res.end(JSON.stringify({ choices: [{ message: { content: "Quatre." } }] }));
    } else if (req.url === "/tts") {
      res.end(wav);
    } else { res.writeHead(404).end(); }
  });
  services.listen(0, "127.0.0.1");
  await once(services, "listening");
  const endpoint = `http://127.0.0.1:${services.address().port}`;
  // Ask the OS for a free server port, then release it for the real binary.
  const reservation = createServer();
  reservation.listen(0, "127.0.0.1");
  await once(reservation, "listening");
  const port = reservation.address().port;
  await new Promise((done) => reservation.close(done));
  const origin = `http://127.0.0.1:${port}`;
  const server = spawn(resolve("../backend/target/debug/hubone"), ["serve"], {
    env: { ...process.env, HUBONE_BIND: `127.0.0.1:${port}`, HUBONE_TLS_ENABLED: "false",
      HUBONE_MDNS_ENABLED: "false", HUBONE_PUBLIC_URL: "https://hubone.local", HUBONE_DATA_DIR: data, HUBONE_FRONTEND_DIR: resolve("dist"),
      HUBONE_ADMIN_PASSWORD: "voice-browser-test-only", HUBONE_VOICE_ENABLED: "true",
      HUBONE_VOICE_STT_URL: `${endpoint}/stt`, HUBONE_VOICE_LLM_URL: `${endpoint}/llm`,
      HUBONE_VOICE_LLM_MODEL: "test-model", HUBONE_VOICE_TTS_URL: `${endpoint}/tts` },
    stdio: ["ignore", "pipe", "inherit"],
  });
  let browser;
  t.after(async () => {
    await browser?.close();
    server.kill();
    await new Promise((done) => services.close(done));
    await rm(data, { recursive: true, force: true });
  });
  await once(server.stdout, "data");
  browser = await chromium.launch({ executablePath: process.env.CHROME_BIN,
    args: ["--use-fake-device-for-media-stream", "--autoplay-policy=no-user-gesture-required"] });
  const context = await browser.newContext({ permissions: ["microphone", "camera"] });
  await context.addInitScript(() => {
    window.microphoneTracks = [];
    // Use a renderer-generated stream: no OS microphone or captured room audio.
    // MediaRecorder and the upload/playback pipeline remain real browser APIs.
    navigator.mediaDevices.getUserMedia = async (constraints) => {
      if (!constraints.audio) return new MediaStream();
      const context = new AudioContext();
      const destination = context.createMediaStreamDestination();
      const oscillator = context.createOscillator();
      oscillator.connect(destination);
      oscillator.start();
      const stream = destination.stream;
      for (const track of stream.getAudioTracks()) {
        const stop = track.stop.bind(track);
        track.stop = () => { stop(); oscillator.stop(); void context.close(); };
      }
      window.microphoneTracks.push(...stream.getAudioTracks());
      return stream;
    };
  });
  const page = await context.newPage();
  await page.goto(origin);
  await page.getByRole("button", { name: "Relier ce kiosque" }).waitFor();
  assert.equal(await page.evaluate(() => window.microphoneTracks.length), 0);
  await page.getByLabel("Nom de cet appareil").fill("Tablette de test");
  await page.getByRole("button", { name: "Relier ce kiosque" }).click();
  await page.getByText("Approbation en attente").waitFor();
  assert.equal(await page.evaluate(() => window.microphoneTracks.length), 0);

  const council = await context.newPage();
  await council.goto(`${origin}/admin`);
  await council.getByRole("button", { name: "Connexions IA" }).click();
  await council.getByLabel("Mot de passe admin").fill("voice-browser-test-only");
  await council.getByRole("button", { name: "Ouvrir les connexions" }).click();
  await council.getByText("Tablette de test", { exact: true }).waitFor();
  const admin = await council.evaluate(() => sessionStorage.getItem("hubone-admin-session"));
  const headers = { Authorization: `Bearer ${admin}` };
  const devices = await page.request.get(`${origin}/api/admin/kiosks`, { headers }).then((r) => r.json());
  assert.equal(devices[0].name, "Tablette de test");
  await council.getByRole("button", { name: "Approuver", exact: true }).click();
  await page.getByRole("button", { name: "Parler à Morwintar" }).waitFor();
  const token = await page.evaluate(() => localStorage.getItem("hubone-kiosk-token"));

  async function speak() {
    await page.getByRole("button", { name: "Parler à Morwintar" }).click();
    try { await page.getByRole("button", { name: "Arrêter et envoyer" }).waitFor({ timeout: 5000 }); }
    catch (error) { console.error(await page.locator(".kiosk-voice").innerText()); throw error; }
    await page.waitForTimeout(700);
    await page.getByRole("button", { name: "Arrêter et envoyer" }).click();
    await page.getByText("Quatre.", { exact: false }).waitFor();
    assert.ok(await page.evaluate(() => window.microphoneTracks.every((track) => track.readyState === "ended")));
    assert.ok(await page.locator("audio").evaluate((audio) => audio.src.startsWith("blob:")));
  }
  await speak();
  assert.deepEqual(calls, ["/stt", "/llm", "/tts"]);

  // A tablet may block playback after the async request: leave a working player.
  await page.evaluate(() => { HTMLMediaElement.prototype.play = () => Promise.reject(new DOMException("Blocked", "NotAllowedError")); });
  await speak();
  await page.getByText("Appuie sur Lecture ci-dessous", { exact: false }).waitFor();
  assert.equal(await page.locator("audio").isVisible(), true);
  await page.setViewportSize({ width: 390, height: 844 });
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth > innerWidth), false);
  if (process.env.SCREENSHOT_DIR) {
    await mkdir(process.env.SCREENSHOT_DIR, { recursive: true });
    await page.screenshot({ path: join(process.env.SCREENSHOT_DIR, "kiosk-voice-mobile.png"), fullPage: true });
  }

  const blocked = await browser.newContext();
  await blocked.addInitScript(({ token }) => {
    localStorage.setItem("hubone-kiosk-token", token);
    navigator.mediaDevices.getUserMedia = () => Promise.reject(new DOMException("Denied", "NotAllowedError"));
  }, { token });
  const denied = await blocked.newPage();
  await denied.goto(origin);
  await denied.getByRole("button", { name: "Parler à Morwintar" }).click();
  await denied.getByText("Le micro est refusé.", { exact: false }).waitFor();
  assert.equal(calls.length, 6, "Permission refusal must not send audio");

  await page.getByRole("button", { name: "Parler à Morwintar" }).click();
  await page.getByRole("button", { name: "Arrêter et envoyer" }).waitFor();
  await page.evaluate(() => {
    Object.defineProperty(document, "hidden", { configurable: true, value: true });
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await page.getByText("Écoute annulée :", { exact: false }).waitFor();
  assert.ok(await page.evaluate(() => window.microphoneTracks.every((track) => track.readyState === "ended")));
  assert.equal(calls.length, 6, "Backgrounding the kiosk must discard the recording");
  await page.evaluate(() => Object.defineProperty(document, "hidden", { configurable: true, value: false }));

  await page.getByRole("button", { name: "Parler à Morwintar" }).click();
  await page.getByRole("button", { name: "Arrêter et envoyer" }).waitFor();
  await council.getByRole("button", { name: "Révoquer", exact: true }).click();
  await page.getByRole("button", { name: "Relier ce kiosque" }).waitFor();
  assert.equal(await page.evaluate(() => localStorage.getItem("hubone-kiosk-token")), null);
  assert.equal(calls.length, 6, "Revocation while recording must discard audio");
  assert.ok(await page.evaluate(() => window.microphoneTracks.every((track) => track.readyState === "ended")));
});
