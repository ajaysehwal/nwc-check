import { api, type RequestOutput, type WalletInfo } from "../api";
import { field, h, json, page, realFunds, toggle } from "../dom";
import { log } from "../log";

const TEMPLATES: Record<string, unknown> = {
  get_info: {},
  get_balance: {},
  get_budget: {},
  make_invoice: { amount: 21000, description: "nwc-check" },
  lookup_invoice: { payment_hash: "" },
  list_transactions: { limit: 5 },
  pay_invoice: { invoice: "" },
  pay_keysend: { amount: 1000, pubkey: "" },
  multi_pay_invoice: { invoices: [{ invoice: "" }] },
  multi_pay_keysend: { keysends: [{ amount: 1000, pubkey: "" }] },
};

const ENCRYPTION: [string, string][] = [
  ["auto", "Automatic"],
  ["nip44_v2", "nip44_v2"],
  ["nip04", "nip04"],
  ["none", "No encryption tag"],
  ["unsupported", "Unsupported scheme (ENC-03)"],
];

const spends = (method: string) => method.includes("pay_");

export function requestsView(info: WalletInfo) {
  let method = "get_info";
  const params = h("textarea", { rows: 7, spellcheck: false, value: "{}" });
  const encryption = h("select", {}, ...ENCRYPTION.map(([value, label]) => h("option", { value }, label)));
  const expired = toggle("Expired", "expiration tag a minute ago (SAFE-01)");
  const stale = toggle("Stale", "signed an hour ago (SAFE-06)");
  const unknown = toggle("Unknown client", "signed with a new key (ERR-02)");
  const spend = toggle("Allow this payment", "moves funds");
  const mainnet = realFunds(info.network);
  const max = h("input", { type: "number", min: "1", value: "100" });
  const money = h("div", { className: "warning", hidden: true }, spend.row, field("Limit (sats)", max), mainnet.box);
  const send = h("button", { type: "submit", className: "primary" }, "Send get_info");
  const result = h(
    "div",
    { className: "card result" },
    h("p", { className: "hint" }, "Pick a method and send it. The decrypted reply shows here."),
  );

  const names = [...new Set([...Object.keys(TEMPLATES), ...info.methods])];
  const chips = names.map((name) =>
    h(
      "button",
      {
        type: "button",
        className: "chip",
        title: info.methods.includes(name) ? "Advertised by the wallet" : "Not advertised by the wallet",
        onclick: () => choose(name),
      },
      name,
    ),
  );
  function choose(name: string) {
    method = name;
    chips.forEach((chip) => chip.classList.toggle("active", chip.textContent === name));
    params.value = JSON.stringify(TEMPLATES[name] ?? {}, null, 2);
    money.hidden = !spends(name);
    spend.input.checked = mainnet.input.checked = false;
    send.textContent = `Send ${name}`;
  }
  names.forEach((name, i) => chips[i].classList.toggle("unlisted", !info.methods.includes(name)));
  choose(method);

  const show = (name: string, output: RequestOutput) => {
    const failed = !!output.error || !!output.body?.error;
    result.replaceChildren(
      h(
        "p",
        {},
        h("span", { className: `pill ${failed ? "fail" : "pass"}` }, failed ? "Error" : "Success"),
        ` ${name} in ${output.ms} ms`,
      ),
      output.error ? h("p", { className: "error" }, output.error) : "",
      output.body ? json(output.body) : "",
      h(
        "details",
        {},
        h("summary", {}, "Event details"),
        h("p", { className: "hint mono" }, `request ${output.request_id} (${output.request_encryption})`),
        h(
          "p",
          { className: "hint mono" },
          output.reply_id ? `reply ${output.reply_id} (${output.reply_encryption})` : "no reply",
        ),
      ),
    );
  };

  const submit = async (event: Event) => {
    event.preventDefault();
    const name = method;
    send.disabled = true;
    send.textContent = "Waiting for the wallet…";
    try {
      const output = await api.sendRequest({
        method: name,
        params: params.value,
        encryption: encryption.value,
        expired: expired.input.checked,
        stale: stale.input.checked,
        unknown_client: unknown.input.checked,
        allow_spend: spend.input.checked,
        allow_mainnet: mainnet.input.checked,
        max_sats: Number(max.value) || 0,
      });
      show(name, output);
      log(output.error ? "error" : output.body?.error ? "warn" : "ok", `${name} (${output.ms} ms)`, output);
    } catch (reason) {
      result.replaceChildren(h("p", { className: "error" }, String(reason)));
      log("error", `${name}: ${reason}`);
    } finally {
      send.disabled = false;
      send.textContent = `Send ${method}`;
      // Spending has to be chosen again for every request.
      spend.input.checked = mainnet.input.checked = false;
    }
  };

  return page(
    "Requests",
    "Send one NIP-47 request, including the odd cases.",
    h("div", { className: "chips" }, ...chips),
    h(
      "div",
      { className: "split" },
      h(
        "form",
        { className: "card", onsubmit: submit },
        field("Params (JSON)", params),
        money,
        h(
          "details",
          {},
          h("summary", {}, "Edge cases"),
          field("Encryption", encryption),
          expired.row,
          stale.row,
          unknown.row,
        ),
        send,
      ),
      result,
    ),
  );
}
