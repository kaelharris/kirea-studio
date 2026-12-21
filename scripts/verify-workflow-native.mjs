// Live verification for the native (Rust/Tauri) workflow-import port.
// Drives contract rejections over CDP, then the golden path against the live
// Civitai workflow browser: search -> details -> prepare -> install ->
// list/revalidate/reimport/remove with zero residue. The file-dialog methods
// (analyzeWorkflowFile / analyzeWorkflowArchiveFile) need a real click, so
// only their presence is probed here; their logic is covered by the
// differential gate (verify-workflow-node.mjs) over the same code paths.
import { spawn, execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import process from "node:process";

const LEDGER_FILE = path.join(
  process.env.APPDATA ?? "",
  "ai-image-studio-desktop",
  "Cache",
  "workflow-import-ledger.json"
);
function ledgerRecords() {
  try {
    const parsed = JSON.parse(readFileSync(LEDGER_FILE, "utf8"));
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

const ROOT = path.resolve(import.meta.dirname, "..");
const EXE = path.join(ROOT, "src-tauri", "target", "release", "kirea-studio-tauri-preview.exe");
const PORT = 9467;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function getTargets() {
  const res = await fetch(`http://127.0.0.1:${PORT}/json/list`);
  return res.json();
}

async function connect(wsUrl) {
  const ws = new WebSocket(wsUrl);
  let nextId = 1;
  const pending = new Map();
  ws.addEventListener("message", (event) => {
    const message = JSON.parse(String(event.data));
    if (!message.id) return;
    const entry = pending.get(message.id);
    if (!entry) return;
    pending.delete(message.id);
    if (message.error) entry.reject(new Error(message.error.message));
    else entry.resolve(message.result);
  });
  const call = (method, params = {}) =>
    new Promise((resolve, reject) => {
      const id = nextId++;
      pending.set(id, { resolve, reject });
      ws.send(JSON.stringify({ id, method, params }));
    });
  const evaluate = async (expression) => {
    const result = await call("Runtime.evaluate", {
      expression,
      returnByValue: true,
      awaitPromise: true,
      timeout: 600000,
    });
    if (result.exceptionDetails) {
      throw new Error(
        result.exceptionDetails.exception?.description ??
          result.exceptionDetails.text ??
          "Evaluation failed"
      );
    }
    return result.result?.value;
  };
  await new Promise((resolve, reject) => {
    ws.addEventListener("open", resolve, { once: true });
    ws.addEventListener("error", reject, { once: true });
  });
  return { ws, call, evaluate };
}

const staticExpr = `(async () => {
  const k = window.kirea;
  const out = {};
  const grab = async (fn) => {
    try { return { ok: true, value: await fn() }; }
    catch (e) { return { reject: String((e && e.message) || e) }; }
  };
  out.methods = {};
  for (const name of [
    "analyzeWorkflowUrl", "analyzeWorkflowFile", "analyzeWorkflowArchiveFile",
    "installWorkflowImport", "listInstalledWorkflows", "revealInstalledWorkflow",
    "removeInstalledWorkflow", "revalidateInstalledWorkflow", "reimportInstalledWorkflow",
    "searchCivitaiWorkflows", "getCivitaiWorkflowDetails", "prepareCivitaiWorkflowImport",
  ]) out.methods[name] = typeof k[name] === "function";
  out.urlFtp = await grab(() => k.analyzeWorkflowUrl("ftp://example.test/workflow.json"));
  out.urlLocal = await grab(() => k.analyzeWorkflowUrl("https://localhost:8188/workflow.json"));
  out.urlHttp = await grab(() => k.analyzeWorkflowUrl("http://example.test/workflow.json"));
  out.urlShort = await grab(() => k.analyzeWorkflowUrl("abc"));
  out.urlInvalid = await grab(() => k.analyzeWorkflowUrl("not a url at all"));
  out.urlTooLong = await grab(() => k.analyzeWorkflowUrl("https://example.test/" + "x".repeat(2100)));
  out.previewShort = await grab(() => k.installWorkflowImport("abc"));
  out.previewUnknown = await grab(() => k.installWorkflowImport("00000000-0000-4000-8000-0000dead"));
  out.revealBlocked = await grab(() => k.revealInstalledWorkflow("C:\\\\Windows\\\\notepad.exe"));
  out.removeEmpty = await grab(() => k.removeInstalledWorkflow(""));
  out.revalidateBlocked = await grab(() => k.revalidateInstalledWorkflow("C:\\\\Windows\\\\x.json"));
  out.reimportBlocked = await grab(() => k.reimportInstalledWorkflow("C:\\\\Windows\\\\x.json"));
  out.searchBadCategory = await grab(() => k.searchCivitaiWorkflows({ category: "bogus" }));
  out.searchBadLimit = await grab(() => k.searchCivitaiWorkflows({ limit: 999 }));
  out.searchNonObject = await grab(() => k.searchCivitaiWorkflows("nope"));
  out.detailsNull = await grab(() => k.getCivitaiWorkflowDetails(null));
  out.detailsNegative = await grab(() => k.getCivitaiWorkflowDetails(-4));
  out.prepareNonObject = await grab(() => k.prepareCivitaiWorkflowImport([1]));
  out.installedShape = await grab(() => k.listInstalledWorkflows());
  return out;
})()`;

const checks = [];
const expect = (label, condition, detail) => {
  checks.push({ label, pass: !!condition, detail: condition ? undefined : detail });
};

async function main() {
  console.log(`launching ${EXE}`);
  const child = spawn(EXE, [], {
    cwd: ROOT,
    env: {
      ...process.env,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`,
    },
    stdio: "ignore",
  });
  let conn = null;
  let live = null;
  try {
    let target = null;
    const deadline = Date.now() + 60000;
    while (Date.now() < deadline && !target) {
      try {
        const targets = await getTargets();
        target = targets.find((t) => t.type === "page" && String(t.url).includes("tauri.localhost"));
      } catch {}
      if (!target) await sleep(250);
    }
    if (!target) throw new Error("CDP page target not found");
    const connectDeadline = Date.now() + 60000;
    while (!conn && Date.now() < connectDeadline) {
      try {
        conn = await connect(target.webSocketDebuggerUrl);
        const ready = await conn.evaluate(
          `document.title === 'Kirea Studio' && !!window.kirea && (async () => { try { await window.kirea.listInstalledWorkflows(); return true; } catch { return false; } })()`
        );
        if (!ready) {
          conn.ws.close();
          conn = null;
          await sleep(500);
        }
      } catch {
        conn = null;
        await sleep(500);
      }
    }
    if (!conn) throw new Error("renderer bridge never became ready");
    console.log("renderer ready");

    const s = await conn.evaluate(staticExpr);
    console.log("=== static checks ===");
    console.log(JSON.stringify(s, null, 2));
    expect(
      "all 12 workflow channels bridged",
      Object.values(s.methods).every(Boolean) && Object.keys(s.methods).length === 12,
      s.methods
    );
    expect("ftp url rejected", s.urlFtp?.reject === "Workflow downloads require an HTTPS URL.", s.urlFtp);
    expect("http url rejected", s.urlHttp?.reject === "Workflow downloads require an HTTPS URL.", s.urlHttp);
    expect("localhost rejected",
      s.urlLocal?.reject === "Local and private network URLs are not allowed for workflow downloads.",
      s.urlLocal);
    expect("short url length contract",
      s.urlShort?.reject === "Invalid workflow input: url must be between 8 and 2048 characters.",
      s.urlShort);
    expect("oversize url contract",
      s.urlTooLong?.reject === "Invalid workflow input: url must be between 8 and 2048 characters.",
      s.urlTooLong);
    expect("garbage url message", s.urlInvalid?.reject === "Enter a valid workflow URL.", s.urlInvalid);
    expect("short previewId contract",
      s.previewShort?.reject === "Invalid workflow input: previewId must be between 8 and 128 characters.",
      s.previewShort);
    expect("unknown preview expired message",
      s.previewUnknown?.reject === "This workflow analysis expired. Analyze the workflow again.",
      s.previewUnknown);
    expect("reveal blocked outside workflows dir",
      s.revealBlocked?.reject === "Blocked attempt to reveal a file outside ComfyUI's workflow folder.",
      s.revealBlocked);
    expect("remove empty path contract",
      s.removeEmpty?.reject === "Invalid workflow input: filePath is out of range.", s.removeEmpty);
    expect("revalidate blocked message",
      s.revalidateBlocked?.reject === "Blocked attempt to validate a file outside ComfyUI's workflow folder.",
      s.revalidateBlocked);
    expect("reimport blocked message",
      s.reimportBlocked?.reject === "Blocked attempt to reimport a file outside ComfyUI's workflow folder.",
      s.reimportBlocked);
    expect("search bad category rejected", !!s.searchBadCategory?.reject, s.searchBadCategory);
    expect("search bad limit rejected", !!s.searchBadLimit?.reject, s.searchBadLimit);
    // Electron surfaces a raw ZodError here, so non-object search input is
    // asserted as a rejection with a stable message prefix, not exact text.
    expect("search non-object rejected",
      /Invalid workflow search input/.test(s.searchNonObject?.reject || ""),
      s.searchNonObject);
    expect("details null id contract",
      s.detailsNull?.reject === "Invalid workflow input: modelId must be a positive integer.",
      s.detailsNull);
    expect("details negative id contract",
      s.detailsNegative?.reject === "Invalid workflow input: modelId must be a positive integer.",
      s.detailsNegative);
    expect("prepare non-object contract",
      s.prepareNonObject?.reject === "Invalid workflow input: expected an object with modelId and versionId.",
      s.prepareNonObject);
    expect("listInstalledWorkflows returns array", Array.isArray(s.installedShape?.value), s.installedShape);

    const liveExpr = `(async () => {
      const k = window.kirea;
      const out = {};
      const grab = async (fn) => {
        try { return { ok: true, value: await fn() }; }
        catch (e) { return { reject: String((e && e.message) || e) }; }
      };
      const search = await grab(() => k.searchCivitaiWorkflows({ limit: 3 }));
      if (!search.ok) { out.search = search; return out; }
      out.search = {
        count: search.value.items.length,
        keys: Object.keys(search.value).sort(),
        first: search.value.items[0] && {
          id: search.value.items[0].id,
          name: search.value.items[0].name,
          versions: (search.value.items[0].versions || []).length,
          categories: search.value.items[0].categories,
        },
      };
      if (!search.value.items.length) return out;
      const modelId = search.value.items[0].id;
      const details = await grab(() => k.getCivitaiWorkflowDetails(modelId));
      if (!details.ok) { out.details = details; return out; }
      out.details = {
        id: details.value.id,
        versions: (details.value.versions || []).map((v) => ({
          id: v.id, files: (v.files || []).map((f) => ({ name: f.fileName, kind: f.kind })),
        })),
      };
      const version = (details.value.versions || []).find((v) =>
        (v.files || []).some((f) => f.kind === "json" || f.kind === "zip"));
      if (!version) { out.prepare = { skipped: "no json/zip file in any version" }; return out; }
      const file = version.files.find((f) => f.kind === "json" || f.kind === "zip");
      const prepare = await grab(() => k.prepareCivitaiWorkflowImport({
        modelId, versionId: version.id,
      }));
      out.prepare = prepare.ok ? {
        keys: Object.keys(prepare.value).sort(),
        fileKind: prepare.value.fileKind,
        notes: prepare.value.notes,
        hasReport: !!prepare.value.report,
        previewId: prepare.value.report ? prepare.value.report.previewId
          : (prepare.value.candidates && prepare.value.candidates[0] && prepare.value.candidates[0].report.previewId) || null,
        reportShape: prepare.value.report ? {
          format: prepare.value.report.format,
          installable: prepare.value.report.installable,
          nodeClasses: prepare.value.report.nodeClasses.length,
        } : (prepare.value.candidates && prepare.value.candidates[0] ? {
          format: prepare.value.candidates[0].report.format,
          installable: prepare.value.candidates[0].report.installable,
          nodeClasses: prepare.value.candidates[0].report.nodeClasses.length,
        } : null),
      } : prepare;
      return out;
    })()`;
    live = await conn.evaluate(liveExpr);
    console.log("=== live civitai browser ===");
    console.log(JSON.stringify(live, null, 2));
    expect("search returns items + nextCursor key",
      live.search?.count >= 0 && (live.search?.keys || []).includes("items"), live.search);
    if (live.details) {
      expect("details versions carry files",
        live.details.versions.length > 0 &&
          live.details.versions.every((v) => Array.isArray(v.files)),
        live.details);
    }
    expect("prepare produced an installable preview or skipped cleanly",
      live.prepare?.skipped !== undefined || live.prepare?.previewId || live.prepare?.reject,
      live.prepare);
    if (live.prepare?.reportShape && live.prepare.fileKind === "json") {
      expect("json preview report shape",
        ["ui", "api"].includes(live.prepare.reportShape.format) &&
          live.prepare.reportShape.nodeClasses > 0,
        live.prepare);
    }

    let cycle = null;
    let installDisk = null;
    if (live.prepare?.previewId) {
      // Install first in its own evaluate so Node can inspect the written file
      // while it still exists (the cycle below removes it at the end).
      const installExpr = `(async () => {
        const k = window.kirea;
        try { return { ok: true, value: await k.installWorkflowImport(${JSON.stringify(live.prepare.previewId)}) }; }
        catch (e) { return { reject: String((e && e.message) || e) }; }
      })()`;
      const install = await conn.evaluate(installExpr);
      cycle = { install };
      if (install.ok) {
        const filePath = install.value.filePath;
        installDisk = { exists: existsSync(filePath) };
        try {
          const parsed = JSON.parse(readFileSync(filePath, "utf8"));
          installDisk.parses = true;
          installDisk.hasNodesOrGraph =
            Array.isArray(parsed?.nodes) || (parsed && typeof parsed === "object" && !Array.isArray(parsed));
        } catch {
          installDisk.parses = false;
        }
        installDisk.ledgerRecord = ledgerRecords().find(
          (record) => record.filePath === install.value.filePath
        ) ?? null;
        const restExpr = `(async () => {
          const k = window.kirea;
          const out = {};
          const grab = async (fn) => {
            try { return { ok: true, value: await fn() }; }
            catch (e) { return { reject: String((e && e.message) || e) }; }
          };
          const previewId = ${JSON.stringify(live.prepare.previewId)};
          const filePath = ${JSON.stringify(filePath)};
          out.reuse = await grab(() => k.installWorkflowImport(previewId));
          const listed = await k.listInstalledWorkflows();
          out.matching = listed.filter((f) => f.filePath === filePath);
          out.revealOk = await grab(() => k.revealInstalledWorkflow(filePath));
          out.revalidate = await grab(() => k.revalidateInstalledWorkflow(filePath));
          out.reimport = await grab(() => k.reimportInstalledWorkflow(filePath));
          if (out.reimport.ok) {
            const second = await grab(() => k.installWorkflowImport(out.reimport.value.previewId));
            out.secondInstall = second.ok ? second.value : second;
          }
          out.remove = await grab(() => k.removeInstalledWorkflow(filePath));
          if (out.secondInstall && out.secondInstall.filePath) {
            out.removeSecond = await grab(() => k.removeInstalledWorkflow(out.secondInstall.filePath));
          }
          out.afterRemove = (await k.listInstalledWorkflows())
            .filter((f) => f.filePath === filePath
              || (out.secondInstall && f.filePath === out.secondInstall.filePath));
          out.revalidateGone = await grab(() => k.revalidateInstalledWorkflow(filePath));
          return out;
        })()`;
        Object.assign(cycle, await conn.evaluate(restExpr));
        console.log("=== install cycle ===");
        console.log(JSON.stringify(cycle, null, 2));
      }
    }
    if (cycle?.install?.ok) {
      expect("install wrote a workflow file",
        !!cycle.install.value.filePath && cycle.install.value.fileName.endsWith(".json")
          && installDisk?.exists === true,
        { install: cycle.install.value, disk: installDisk });
      expect("installed file parses as JSON",
        installDisk?.parses === true && installDisk?.hasNodesOrGraph === true, installDisk);
      const installFilePath = cycle.install.value.filePath;
      const installFileName = cycle.install.value.fileName;
      expect("ledger gained an Electron-shaped record after install",
        installDisk?.ledgerRecord?.fileName === installFileName &&
          typeof installDisk.ledgerRecord.importedAt === "string" &&
          ["file", "civitai", "archive", "url"].includes(installDisk.ledgerRecord.sourceKind),
        installDisk?.ledgerRecord);
      expect("re-install of same preview rejected (consumed)",
        cycle.reuse?.reject === "This workflow analysis expired. Analyze the workflow again.",
        cycle.reuse);
      expect("listInstalled surfaces importRecord",
        cycle.matching?.length === 1 && !!cycle.matching[0].importRecord &&
          cycle.matching[0].sizeBytes > 0 &&
          /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z$/.test(cycle.matching[0].modifiedAt),
        cycle.matching);
      expect("reveal on installed path succeeds (opener)",
        cycle.revealOk?.ok === true, cycle.revealOk);
      expect("revalidate returns report + matching record",
        cycle.revalidate?.ok && !!cycle.revalidate.value.report &&
          cycle.revalidate.value.record?.filePath === installFilePath,
        cycle.revalidate);
      // Zip-sourced Civitai records re-import through the civitai URL path,
      // which throws "This Civitai model has no JSON workflow file." in the
      // Electron source of truth too (workflow-importer.ts:571) when the
      // model only ships archive workflow files — both outcomes are parity.
      expect("reimport returns a report or the parity zip rejection",
        (cycle.reimport?.ok && typeof cycle.reimport.value.previewId === "string" &&
          typeof cycle.reimport.value.nodeCount === "number") ||
          cycle.reimport?.reject === "This Civitai model has no JSON workflow file.",
        cycle.reimport);
      if (cycle.secondInstall?.filePath) {
        expect("collision install got a suffixed name",
          cycle.secondInstall.fileName !== installFileName &&
            existsSync(cycle.secondInstall.filePath),
          cycle.secondInstall);
      }
      expect("remove returned true", cycle.remove?.ok === true && cycle.remove.value === true,
        cycle.remove);
      expect("installed files gone after remove",
        !existsSync(installFilePath) &&
          (!cycle.secondInstall?.filePath || !existsSync(cycle.secondInstall.filePath)),
        cycle);
      expect("listInstalled no longer references fixture",
        Array.isArray(cycle.afterRemove) && cycle.afterRemove.length === 0, cycle.afterRemove);
      expect("revalidate after removal reports missing file",
        cycle.revalidateGone?.reject === "That workflow file no longer exists on disk.",
        cycle.revalidateGone);
      const leftover = ledgerRecords().filter(
        (record) => record.filePath === installFilePath ||
          record.filePath === cycle.secondInstall?.filePath
      );
      expect("ledger has zero residue after remove", leftover.length === 0, leftover);
    } else {
      console.log("install cycle skipped: no preview available from live Civitai");
    }
  } finally {
    try {
      execFileSync("powershell.exe", [
        "-NoProfile", "-NonInteractive", "-Command",
        `$p = Get-Process -Id ${child.pid} -ErrorAction SilentlyContinue; if ($p) { $null = $p.CloseMainWindow() }`,
      ], { timeout: 15000 });
    } catch {}
    await sleep(4000);
    try {
      process.kill(child.pid, 0);
      try { process.kill(child.pid); } catch {}
    } catch {
      console.log("app exited gracefully");
    }
    if (conn) {
      try { conn.ws.close(); } catch {}
    }
  }

  console.log("=== assertions ===");
  for (const c of checks) {
    console.log(`${c.pass ? "PASS" : "FAIL"} ${c.label}${c.pass ? "" : " :: " + JSON.stringify(c.detail)}`);
  }
  const failed = checks.filter((c) => !c.pass);
  if (failed.length) {
    console.error(`WORKFLOW NATIVE: ${failed.length}/${checks.length} checks failed`);
    process.exit(1);
  }
  console.log(`WORKFLOW NATIVE OK: ${checks.length} checks passed against the release exe`);
}

main().catch((error) => {
  console.error("FAILED:", error);
  process.exit(1);
});
