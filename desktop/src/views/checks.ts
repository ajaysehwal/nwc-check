import { api, type CatalogSection, type Outcome, type RunInput, type Status } from "../api";
import { field, h, page, realFunds, secretInput, toggle } from "../dom";
import { log } from "../log";

const LABEL: Record<Status, string> = { pass: "Pass", warn: "Warning", fail: "Fail", skip: "Skipped" };

export function checksView(
  catalog: CatalogSection[],
  network: string | null,
  setBusy: (busy: boolean) => void,
) {
  const boxes = new Map<string, HTMLInputElement>();
  const rows = new Map<string, HTMLElement>();
  const total = catalog.reduce((sum, group) => sum + group.checks.length, 0);
  let done = 0;
  const counts: Record<Status, number> = { pass: 0, fail: 0, warn: 0, skip: 0 };

  const run = h("button", { type: "button", className: "primary" });
  const save = h("button", { type: "button", disabled: true }, "Save report");
  const status = h("p", { className: "hint", role: "status" }, "Nothing is paid unless you turn on payment checks.");
  const bar = h("progress", { value: 0, max: 1, hidden: true });
  const tiles = (["pass", "fail", "warn", "skip"] as Status[]).map((key) => {
    const value = h("strong", { className: key }, "0");
    return { key, value, tile: h("div", { className: "card tile" }, h("span", { className: "hint" }, LABEL[key]), value) };
  });
  const summary = h("div", { className: "tiles", hidden: true }, ...tiles.map((t) => t.tile));

  const selected = () => [...boxes].filter(([, box]) => box.checked).map(([id]) => id);
  const count = () => {
    const n = selected().length;
    run.textContent = n === total ? `Run all ${n} checks` : `Run ${n} checks`;
    run.disabled = n === 0;
  };
  const select = (ids: Iterable<string>, on: boolean) => {
    for (const id of ids) boxes.get(id)!.checked = on;
    count();
  };

  const row = (check: CatalogSection["checks"][number]) => {
    const box = h("input", { type: "checkbox", checked: true, ariaLabel: `Run ${check.id}`, onchange: count });
    const element = h(
      "li",
      {},
      box,
      h(
        "details",
        {},
        h(
          "summary",
          {},
          h("span", { className: "mono id" }, check.id),
          h("span", {}, check.title),
          h("span", { className: "pill", hidden: true }),
        ),
        h("div", { className: "more" }, h("p", { className: "hint" }, check.why)),
      ),
    );
    boxes.set(check.id, box);
    rows.set(check.id, element);
    return element;
  };

  const groups = catalog.map(({ section, checks }) => {
    const ids = checks.map((check) => check.id);
    const all = h("button", { type: "button", className: "link" }, "Select / clear");
    all.addEventListener("click", () => select(ids, !ids.every((id) => boxes.get(id)!.checked)));
    return h("div", { className: "card group" }, h("h3", {}, section, all), h("ul", {}, ...checks.map(row)));
  });

  const problems = toggle("Show problems only");
  problems.input.addEventListener("change", () => {
    const only = problems.input.checked;
    rows.forEach((element) => {
      element.hidden = only && !element.matches("[data-status=fail], [data-status=warn]");
    });
    groups.forEach((group) => (group.hidden = only && !group.querySelector("li:not([hidden])")));
  });

  const pay = toggle("Run payment checks", "moves test funds through an LND node you control");
  const url = h("input", { placeholder: "https://127.0.0.1:8080", spellcheck: false });
  const macaroon = h("input", { placeholder: "/path/to/admin.macaroon", spellcheck: false });
  const cert = h("input", { placeholder: "/path/to/tls.cert", spellcheck: false });
  const amount = h("input", { type: "number", min: "1", value: "10" });
  const max = h("input", { type: "number", min: "1", value: "100" });
  const budget = h("input", { type: "number", min: "0", placeholder: "Optional" });
  const mainnet = realFunds(network);
  mainnet.box.append(
    h("p", { className: "hint" }, "Safety checks try to make the wallet pay twice or over budget. A wallet with that bug can lose more than the limit."),
  );
  const lnd = h(
    "div",
    { className: "grid" },
    field("LND REST URL", url),
    field("Macaroon file", macaroon),
    field("TLS certificate", cert),
    field("Sats per payment", amount),
    field("Sats limit per run", max),
    field("Connection budget (sats)", budget, "For wallets without get_budget."),
  );
  const payments = h("div", { hidden: true }, lnd, mainnet.box);
  pay.input.addEventListener("change", () => (payments.hidden = !pay.input.checked));

  const readonly = secretInput("Connection without pay_invoice");
  const added = h("span", { className: "hint" }, "Same wallet, no payment permission. Used by SAFE-05.");
  const add = h("button", { type: "button" }, "Add");
  add.addEventListener("click", async () => {
    const request = api.setReadonly(readonly.value);
    readonly.value = "";
    try {
      await request;
      added.textContent = "Read-only connection added.";
    } catch (reason) {
      added.textContent = String(reason);
    }
  });

  const flood = toggle("Rate limit check (SAFE-15)", "sends a burst of 60 requests");
  const strict = toggle("Strict report", "count warnings as failures");

  const record = (outcome: Outcome) => {
    const element = rows.get(outcome.id);
    if (!element) return;
    element.dataset.status = outcome.status;
    const pill = element.querySelector<HTMLElement>(".pill")!;
    pill.hidden = false;
    pill.className = `pill ${outcome.status}`;
    pill.textContent = LABEL[outcome.status];
    element.querySelector("details")!.open = outcome.status === "fail";
    element.querySelector(".more")!.replaceChildren(
      h("p", {}, outcome.detail),
      h("p", { className: "hint" }, `${outcome.severity} severity. ${outcome.why}`),
      ...outcome.evidence.map((e) =>
        h(
          "p",
          { className: "hint mono" },
          `${e.method} ${e.ms} ms · request ${e.request}` + (e.reply ? ` · reply ${e.reply}` : " · no reply"),
        ),
      ),
    );
    counts[outcome.status] += 1;
    tiles.forEach((t) => (t.value.textContent = String(counts[t.key])));
    bar.value = ++done;
    const level = { pass: "ok", warn: "warn", fail: "error", skip: "info" } as const;
    log(level[outcome.status], `${outcome.id} ${LABEL[outcome.status]}: ${outcome.detail}`, outcome);
  };

  void api.onProgress((progress) => progress.outcomes.forEach(record));

  run.addEventListener("click", async () => {
    const input: RunInput = {
      only: selected(),
      strict: strict.input.checked,
      flood: flood.input.checked,
      payments: pay.input.checked
        ? {
            lnd_url: url.value.trim(),
            lnd_macaroon: macaroon.value.trim(),
            lnd_cert: cert.value.trim() || null,
            amount_sats: Number(amount.value) || 0,
            max_sats: Number(max.value) || 0,
            budget_sats: budget.value ? Number(budget.value) : null,
            allow_mainnet: mainnet.input.checked,
          }
        : null,
    };
    rows.forEach((element) => {
      delete element.dataset.status;
      element.querySelector<HTMLElement>(".pill")!.hidden = true;
    });
    done = 0;
    Object.assign(counts, { pass: 0, fail: 0, warn: 0, skip: 0 });
    tiles.forEach((t) => (t.value.textContent = "0"));
    bar.max = input.only.length;
    bar.value = 0;
    bar.hidden = summary.hidden = false;
    run.disabled = true;
    save.disabled = true;
    setBusy(true);
    status.textContent = "Running. Some checks wait for timeouts, so this can take a few minutes.";
    log("info", `Running ${input.only.length} checks`);
    try {
      const output = await api.runChecks(input);
      status.textContent = `Finished in ${(output.ms / 1000).toFixed(1)} s. ${output.payments}.`;
      log("info", status.textContent);
      save.disabled = false;
    } catch (reason) {
      status.textContent = String(reason);
      log("error", String(reason));
    } finally {
      bar.hidden = true;
      // Real funds have to be allowed again for every run.
      mainnet.input.checked = false;
      setBusy(false);
      count();
    }
  });

  save.addEventListener("click", async () => {
    try {
      status.textContent = `Saved ${await api.saveReport()}`;
    } catch (reason) {
      status.textContent = String(reason);
    }
  });
  count();

  return page(
    "Checks",
    "Spec and safety tests. Open a row to see why it matters and what happened.",
    h(
      "div",
      { className: "card toolbar" },
      h(
        "div",
        { className: "actions" },
        run,
        save,
        h("button", { type: "button", onclick: () => select(boxes.keys(), true) }, "Select all"),
        h("button", { type: "button", onclick: () => select(boxes.keys(), false) }, "Clear"),
      ),
      bar,
      status,
    ),
    h(
      "details",
      { className: "card" },
      h("summary", {}, "Options: payment checks, read-only connection, load test, report"),
      pay.row,
      payments,
      field("Read-only connection", h("div", { className: "actions" }, readonly, add)),
      added,
      flood.row,
      strict.row,
    ),
    summary,
    problems.row,
    ...groups,
  );
}
