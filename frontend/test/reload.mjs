import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";
import { chromium } from "playwright-core";

test("one reload per document, including a client without SSE", { timeout: 35000 }, async (t) => {
  const data = await mkdtemp(join(tmpdir(), "hubone-reload-"));
  const address = "127.0.0.1:18952";
  const binary = resolve("../backend/target/debug/hubone");
  const server = spawn(binary, ["serve"], {
    env: {
      ...process.env,
      HUBONE_BIND: address,
      HUBONE_DATA_DIR: data,
      HUBONE_FRONTEND_DIR: resolve("dist"),
    },
    stdio: ["ignore", "pipe", "inherit"],
  });
  let browser;
  t.after(async () => {
    await browser?.close();
    server.kill();
    await rm(data, { recursive: true, force: true });
  });
  await once(server.stdout, "data");
  browser = await chromium.launch({ executablePath: process.env.CHROME_BIN });

  async function open(path, blockStream = false) {
    const page = await browser.newPage();
    if (blockStream) {
      await page.route("**/api/kiosk/events", (route) => route.abort());
    }
    const documents = [];
    page.on("request", (request) => {
      if (request.isNavigationRequest()) documents.push(request.url());
    });
    const ready = page.waitForResponse((r) =>
      r.url().endsWith(blockStream ? "/api/health" : "/api/kiosk/events") && r.ok()
    );
    await page.goto(`http://${address}${path}`);
    await ready;
    await page.getByText(path === "/" ? "Terminer la configuration" : "PREMIÈRE VEILLE").first().waitFor();
    return { page, documents };
  }

  const kiosk = await open("/kiosk?motion=off");
  const admin = await open("/");
  const offlineStream = await open("/kiosk/", true);
  await writeFile(join(data, "setup-complete"), "configured\n");
  const clients = [kiosk, admin, offlineStream];
  const reloaded = clients.map(async ({ page }, index) => {
    await page.waitForEvent("response", {
      predicate: (r) => r.request().isNavigationRequest() && r.ok(),
      timeout: index === 2 ? 16000 : 5000,
    });
    await page.getByText(index === 1 ? "SANCTUAIRE PRÊT" : "LE SANCTUAIRE EST ÉVEILLÉ").first().waitFor();
    assert.equal(await page.evaluate(() => performance.getEntriesByType("navigation")[0].type), "reload");
  });
  assert.ok(server.kill("SIGUSR1"));
  await Promise.all(reloaded);
  for (const { documents } of clients) {
    assert.deepEqual(documents, [documents[0], documents[0]]);
  }
});
