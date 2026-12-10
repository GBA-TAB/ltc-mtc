// Click-through of the ltc-mtc page in headless Chromium: the read-only overview, the views,
// edit mode, save as, edit + Ctrl+S, start/stop, export/import cues, the load dialog, the
// settings (timecode source) and the buttons (press, add, edit). Run it against a demo with
// LTC running and buttons in the config (see scripts/ui-demo.sh): it saves a show
// "Demo Zürich".
//
// usage: PLAYWRIGHT_CORE=<path to node_modules/playwright-core> [CHROMIUM=<executable>] \
//        node scripts/ui-e2e.js OUT_DIR http://<pi>:8088/
const { chromium } = require(process.env.PLAYWRIGHT_CORE || "playwright-core");
const fs = require("fs");
const OUT = process.argv[2], URL = process.argv[3];
const exe = process.env.CHROMIUM || undefined;
const ok = (cond, msg) => { console.log((cond ? "PASS " : "FAIL ") + msg); if (!cond) process.exitCode = 1; };
(async () => {
  const browser = await chromium.launch({ executablePath: exe, args: ["--no-sandbox", "--no-proxy-server"] });
  const page = await browser.newPage({ viewport: { width: 1280, height: 900 }, acceptDownloads: true });
  const dialogs = [];
  page.on("dialog", (d) => { dialogs.push(d.message()); d.accept(); });
  page.on("pageerror", (e) => ok(false, "page error: " + e.message));
  const status = async () => (await page.request.get(URL + "api/status")).json();
  await page.goto(URL);
  await page.waitForFunction(() => document.querySelector("#tc").textContent.includes(":"));
  await page.waitForTimeout(800);
  ok((await page.textContent("#showname")) === "(not saved as a show)", "fresh device: no show");
  ok((await page.textContent("#arm")).includes("ACTIVE"), "cues active at start");

  // The overview: read only.
  ok(!(await page.isVisible("#add")) && !(await page.isVisible("#save")), "overview: no editing buttons");
  ok((await page.locator("#events input").count()) === 0 && (await page.locator(".ev.ro").count()) > 0, "overview: cues shown read only");
  await page.waitForTimeout(1500);
  await page.screenshot({ path: OUT + "/cues.png" });

  // Settings: locked outside edit mode.
  await page.click("nav a[data-tab=settings]");
  ok(await page.isVisible("#s-audio") && await page.isDisabled("#s-audio"), "settings: shown, locked");
  await page.screenshot({ path: OUT + "/settings.png" });

  // Buttons: pressing works without edit mode.
  await page.click("nav a[data-tab=buttons]");
  await page.waitForSelector("#grid .key");
  const s0 = await status();
  const keys = await page.locator("#grid .key").count();
  ok(!s0.deck || keys === s0.deck.cols * s0.deck.rows, `buttons: grid of ${keys}${s0.deck ? " like the " + s0.deck.model : ""}`);
  const tcKey = await page.locator("#grid .key", { hasText: /\d\d:\d\d:\d\d:\d\d/ }).count();
  ok(tcKey > 0, "a $(tc) label shows the timecode");
  const pressed = await page.locator("#grid .key[data-id]").first().getAttribute("data-id");
  const seq = s0.fired_seq;
  await page.locator("#grid .key[data-id]").first().click();
  await page.waitForFunction((n) => fetch("/api/status").then((r) => r.json()).then((s) => s.fired_seq > n), seq);
  ok((await status()).last_fired === pressed, "a click presses the button (it is logged)");
  await page.screenshot({ path: OUT + "/buttons.png" });

  // Edit mode
  await page.click("#edit");
  ok(await page.isVisible("#save") && (await page.textContent("#edit")).includes("Done"), "edit mode: Save shown");
  await page.click("nav a[data-tab=settings]");
  ok(!(await page.isDisabled("#s-audio")), "edit mode: settings unlocked");
  await page.click("label:has(#s-src-mtc)");
  ok(await page.isVisible("#s-mtcin") && !(await page.isVisible("#s-audio")), "MTC as the source shows the MIDI input");
  await page.screenshot({ path: OUT + "/settings-edit.png" });
  await page.click("#revert");
  await page.waitForTimeout(300);
  ok(await page.isVisible("#s-audio"), "Revert: back to LTC");

  // Save as
  await page.click("nav a[data-tab=cues]");
  await page.click("#saveas");
  await page.fill("dialog input.name", "Probe/1");
  ok(await page.isDisabled("dialog button.primary"), "a name with / is refused");
  await page.fill("dialog input.name", "Demo Zürich");
  await page.click("dialog button.primary");
  await page.waitForFunction(() => document.querySelector("#showname").textContent === "Demo Zürich");
  ok(true, "saved as 'Demo Zürich'");

  // Edit, then Save (Ctrl+S)
  const before = await page.locator(".ev").count();
  await page.click("#add");
  ok(await page.isVisible("#dirty"), "an edit shows 'unsaved changes'");
  await page.keyboard.press("Control+s");
  await page.waitForFunction(() => !document.querySelector("#dirty").classList.contains("on"));
  let cfg = await (await page.request.get(URL + "api/config")).json();
  ok(cfg.events.length === before + 1, `Ctrl+S applied the new cue (${cfg.events.length} cues)`);
  // The show file is written right after the config is applied.
  let shows;
  for (let i = 0; i < 20; i++) {
    shows = await (await page.request.get(URL + "api/shows")).json();
    if (shows.shows.find((s) => s.name === "Demo Zürich").events === before + 1) break;
    await page.waitForTimeout(100);
  }
  ok(shows.shows.find((s) => s.name === "Demo Zürich").events === before + 1, "and wrote it to the show file");
  await page.screenshot({ path: OUT + "/cues-edit.png" });

  // A new button: label, a command, a keyboard key.
  await page.click("nav a[data-tab=buttons]");
  await page.locator("#grid .key.empty").first().click();
  await page.fill("#bedit textarea", "New\n$(cues)");
  await page.click("#bedit .cmd-add button:has-text('+ PC')");
  await page.fill("#bedit .keyrow input", "f5");
  await page.locator("#bedit .keyrow input").blur();
  await page.waitForTimeout(200);
  await page.screenshot({ path: OUT + "/buttons-edit.png" });
  await page.keyboard.press("Control+s");
  await page.waitForFunction(() => !document.querySelector("#dirty").classList.contains("on"));
  cfg = await (await page.request.get(URL + "api/config")).json();
  const nb = cfg.buttons.find((b) => b.label === "New\n$(cues)");
  ok(nb && nb.key === "F5" && nb.commands[0].type === "pc", `button saved: key ${nb && nb.key}, ${nb && nb.commands.length} command`);

  // Leaving edit mode with unsaved changes asks first.
  await page.click("nav a[data-tab=cues]");
  await page.click("#add");
  dialogs.length = 0;
  await page.click("#edit");
  ok(dialogs.some((d) => d.includes("unsaved")), "Done with unsaved changes asks (accepted: discarded)");
  await page.waitForFunction(() => !document.body.classList.contains("editing"));
  ok(!(await page.isVisible("#save")) && (await page.locator("#events input").count()) === 0, "back to the overview");

  // Start / stop
  await page.click("#arm");
  await page.waitForFunction(() => document.querySelector("#arm").textContent.includes("STOPPED"));
  ok((await status()).armed === false, "STOP reaches the device");
  await page.waitForTimeout(400);
  await page.screenshot({ path: OUT + "/stopped.png" });
  await page.click("#arm");
  await page.waitForFunction(() => document.querySelector("#arm").textContent.includes("ACTIVE"));
  ok((await status()).armed === true, "START reaches the device");

  // Export cues
  await page.click("#edit");
  const [dl] = await Promise.all([page.waitForEvent("download"), page.click("#export")]);
  const set = JSON.parse(fs.readFileSync(await dl.path(), "utf8"));
  ok(set.format === "ltc-mtc cue set" && set.events.length === before + 1, `export: ${set.events.length} cues, file "${dl.suggestedFilename()}"`);
  ok(Array.isArray(set.osc_targets) && set.osc_targets.every((t) => set.events.some((e) => e.commands.some((c) => c.target === t.name))),
    `export carries only the OSC targets in use: ${set.osc_targets.map((t) => t.name).join(", ")}`);

  // Import a cue set that needs a new OSC target
  const imp = { format: "ltc-mtc cue set", version: 1,
    osc_targets: [{ name: "Lights", host: "10.0.0.9", port: 8000, protocol: "udp" }, { name: "QLab", host: "1.2.3.4", port: 1, protocol: "udp" }],
    events: [{ name: "imported", time: "01:02:03:04", commands: [{ type: "osc", target: "Lights", address: "/go", args: [] }] }] };
  fs.writeFileSync(OUT + "/set.json", JSON.stringify(imp));
  await page.setInputFiles("#importfile", OUT + "/set.json");
  await page.waitForTimeout(300);
  const targets = await page.$$eval(".target input:first-child", (els) => els.map((e) => e.value));
  ok(targets.includes("Lights"), `import added the missing target (targets: ${targets.join(", ")})`);
  const qlab = await page.evaluate(() => cfg.osc_targets.find((t) => t.name === "QLab"));
  ok(qlab && qlab.host === "127.0.0.1", "an existing target of the same name was kept");
  await page.click("#revert"); // throw the import away
  await page.waitForTimeout(300);
  await page.click("#edit");

  // Load dialog (works outside edit mode)
  await page.click("#load");
  await page.waitForSelector("dialog .dlg-row");
  await page.waitForTimeout(200);
  await page.screenshot({ path: OUT + "/load.png" });
  ok((await page.locator("dialog .dlg-row.cur").textContent()).includes("Demo Zürich"), "load dialog marks the current show");
  ok((await page.locator("dialog .dlg-row button.icon").count()) === 0, "no deleting outside edit mode");
  await page.click("dialog .dlg-foot button:last-child");

  // Phone width
  await page.setViewportSize({ width: 390, height: 844 });
  await page.waitForTimeout(300);
  await page.screenshot({ path: OUT + "/phone.png", fullPage: true });
  ok(await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth + 1), "phone width: no sideways scrolling");
  await browser.close();
})().catch((e) => { console.log("FAIL " + e.message); process.exit(1); });
